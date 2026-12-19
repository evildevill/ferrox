//! Ferrox's ZIP writer, derived from RustyFiles' rf-archive, MIT licensed, Copyright (c) 2026
//! Özer Güzel (gelenmedya); see THIRD-PARTY-NOTICES.md.
//!
//! Files are read,
//! checksummed and Deflate-compressed on a pool of threads while this thread writes the results
//! in order. The `zip` crate compresses one file after another.
//!
//! * Files up to [`IN_MEMORY`] are compressed whole in memory by the pool, at most [`BUDGET`]
//!   bytes of them in flight. Bigger ones are compressed here, on every core
//!   ([`ParDeflate`](super::pardeflate::ParDeflate)), and their local header patched afterwards.
//! * UTF-8 names (flag bit 11), DOS time and the Unix "UT" time, Unix permissions (made by Unix),
//!   Deflate or stored (whichever is smaller), ZIP64 wherever sizes, offsets or the count need it.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, BufWriter, Read, Seek, SeekFrom, Write};
use std::sync::atomic::Ordering;
use std::time::{Duration, SystemTime};

use flate2::Compression;
use flate2::write::DeflateEncoder;

use super::{Ctl, Error, Item};

const IN_MEMORY: u64 = if cfg!(test) { 64 << 10 } else { 32 << 20 };
const BUDGET: u64 = 512 << 20;
const STORED: u16 = 0;
const DEFLATE: u16 = 8;
const U32_MAX: u64 = 0xFFFF_FFFF;

struct Packed {
    method: u16,
    crc: u32,
    size: u64,
    data: Vec<u8>,
}

struct Written {
    name: Vec<u8>,
    method: u16,
    crc: u32,
    size: u64,
    packed: u64,
    offset: u64,
    dos: (u16, u16),
    unix: Option<u32>,
    mode: u32,
    is_dir: bool,
}

fn dos_time(t: Option<SystemTime>) -> (u16, u16) {
    use chrono::{Datelike, Timelike};
    let Some(t) = t else { return (0, (1 << 5) | 1) };
    let l: chrono::DateTime<chrono::Local> = t.into();
    if l.year() < 1980 {
        return (0, (1 << 5) | 1);
    }
    let y = (l.year() - 1980).min(127) as u16;
    (
        ((l.hour() as u16) << 11) | ((l.minute() as u16) << 5) | ((l.second() as u16) / 2),
        (y << 9) | ((l.month() as u16) << 5) | l.day() as u16,
    )
}

fn unix_secs(t: Option<SystemTime>) -> Option<u32> {
    t?.duration_since(SystemTime::UNIX_EPOCH).ok().and_then(|d| u32::try_from(d.as_secs()).ok())
}

fn pack(item: &Item, level: u32) -> Result<Packed, Error> {
    let raw = std::fs::read(&item.path).map_err(|e| Error::io(&item.path, e))?;
    let crc = crc32fast::hash(&raw);
    let size = raw.len() as u64;
    if level == 0 || raw.len() < 64 {
        return Ok(Packed { method: STORED, crc, size, data: raw });
    }
    let mut enc = DeflateEncoder::new(Vec::with_capacity(raw.len() / 2 + 64), Compression::new(level.min(9)));
    enc.write_all(&raw).map_err(|e| Error::io(&item.path, e))?;
    let data = enc.finish().map_err(|e| Error::io(&item.path, e))?;
    Ok(if data.len() as u64 >= size {
        Packed { method: STORED, crc, size, data: raw }
    } else {
        Packed { method: DEFLATE, crc, size, data }
    })
}

#[derive(Default)]
struct Le(Vec<u8>);

impl Le {
    fn u16(&mut self, v: u16) -> &mut Self {
        self.0.extend_from_slice(&v.to_le_bytes());
        self
    }
    fn u32(&mut self, v: u32) -> &mut Self {
        self.0.extend_from_slice(&v.to_le_bytes());
        self
    }
    fn u64(&mut self, v: u64) -> &mut Self {
        self.0.extend_from_slice(&v.to_le_bytes());
        self
    }
    fn bytes(&mut self, v: &[u8]) -> &mut Self {
        self.0.extend_from_slice(v);
        self
    }
}

fn ut_extra(unix: Option<u32>) -> Vec<u8> {
    let mut e = Le::default();
    if let Some(t) = unix {
        e.u16(0x5455).u16(5).bytes(&[1]).u32(t);
    }
    e.0
}

/// The local header; with `zip64` the sizes are in a ZIP64 extra field (so a streamed entry
/// can be patched to any size).
fn local_header(w: &Written, zip64: bool) -> Vec<u8> {
    let mut extra = ut_extra(w.unix);
    let (size, packed) = if zip64 {
        let mut z = Le::default();
        z.u16(1).u16(16).u64(w.size).u64(w.packed);
        extra.extend_from_slice(&z.0);
        (U32_MAX as u32, U32_MAX as u32)
    } else {
        (w.size as u32, w.packed as u32)
    };
    let mut h = Le::default();
    h.u32(0x0403_4b50)
        .u16(if zip64 { 45 } else { 20 })
        .u16(1 << 11)
        .u16(w.method)
        .u16(w.dos.0)
        .u16(w.dos.1)
        .u32(w.crc)
        .u32(packed)
        .u32(size)
        .u16(w.name.len() as u16)
        .u16(extra.len() as u16)
        .bytes(&w.name)
        .bytes(&extra);
    h.0
}

fn central_entry(w: &Written) -> Vec<u8> {
    let (big_size, big_packed, big_off) = (w.size >= U32_MAX, w.packed >= U32_MAX, w.offset >= U32_MAX);
    let mut z = Le::default();
    if big_size {
        z.u64(w.size);
    }
    if big_packed {
        z.u64(w.packed);
    }
    if big_off {
        z.u64(w.offset);
    }
    let mut extra = ut_extra(w.unix);
    let zip64 = !z.0.is_empty();
    if zip64 {
        let mut x = Le::default();
        x.u16(1).u16(z.0.len() as u16).bytes(&z.0);
        extra.extend_from_slice(&x.0);
    }
    let pick = |big: bool, v: u64| if big { U32_MAX as u32 } else { v as u32 };
    // A link carries its own type (0o120000); anything else is a folder or a file.
    let mode = match w.mode & 0o170000 {
        0 if w.is_dir => 0o040000 | (w.mode & 0o7777),
        0 => 0o100000 | (w.mode & 0o7777),
        _ => w.mode,
    };
    let external = (mode << 16) | if w.is_dir { 0x10 } else { 0 };
    let mut h = Le::default();
    h.u32(0x0201_4b50)
        .u16((3 << 8) | 45) // made by Unix, so the permissions are read
        .u16(if zip64 { 45 } else { 20 })
        .u16(1 << 11)
        .u16(w.method)
        .u16(w.dos.0)
        .u16(w.dos.1)
        .u32(w.crc)
        .u32(pick(big_packed, w.packed))
        .u32(pick(big_size, w.size))
        .u16(w.name.len() as u16)
        .u16(extra.len() as u16)
        .u16(0)
        .u16(0)
        .u16(0)
        .u32(external)
        .u32(pick(big_off, w.offset))
        .bytes(&w.name)
        .bytes(&extra);
    h.0
}

struct Out<W: Write + Seek> {
    w: W,
    pos: u64,
}

impl<W: Write + Seek> Out<W> {
    fn put(&mut self, b: &[u8]) -> io::Result<()> {
        self.w.write_all(b)?;
        self.pos += b.len() as u64;
        Ok(())
    }
}

/// Writes `items` (in this order) as a ZIP into `file`.
pub fn write(items: &[Item], file: File, level: u32, ctl: &Ctl) -> Result<(), Error> {
    let threads = super::pardeflate::threads();
    let small = |i: usize| !items[i].is_dir && items[i].link.is_none() && items[i].size <= IN_MEMORY;
    let (jobs, inbox) = crossbeam_channel::bounded::<usize>(threads * 4);
    let (report, results) = crossbeam_channel::unbounded::<(usize, Result<Packed, Error>)>();
    let mut out = Out { w: BufWriter::with_capacity(1 << 20, file), pos: 0 };
    let mut written: Vec<Written> = Vec::with_capacity(items.len());

    std::thread::scope(|s| -> Result<(), Error> {
        for _ in 0..threads {
            let (inbox, report) = (inbox.clone(), report.clone());
            s.spawn(move || {
                for i in inbox {
                    if ctl.cancelled() {
                        return;
                    }
                    if report.send((i, pack(&items[i], level))).is_err() {
                        return;
                    }
                }
            });
        }
        drop((inbox, report));
        // The workers end when `jobs` is dropped, however this ends.
        let jobs = jobs;
        let mut ready: BTreeMap<usize, Result<Packed, Error>> = BTreeMap::new();
        let (mut next_job, mut in_flight) = (0usize, 0u64);
        for (i, item) in items.iter().enumerate() {
            // Keep the pool busy ahead of the writer, within the memory budget.
            while next_job < items.len() && (next_job <= i || in_flight == 0 || in_flight + items[next_job].size <= BUDGET) {
                if small(next_job) {
                    if jobs.try_send(next_job).is_err() {
                        break;
                    }
                    in_flight += items[next_job].size.max(1);
                }
                next_job += 1;
            }
            if ctl.cancelled() {
                return Err(Error::Cancelled);
            }
            let mut w = Written {
                name: if item.is_dir { format!("{}/", item.name) } else { item.name.clone() }.into_bytes(),
                method: STORED,
                crc: 0,
                size: 0,
                packed: 0,
                offset: out.pos,
                dos: dos_time(item.mtime),
                unix: unix_secs(item.mtime),
                mode: item.mode,
                is_dir: item.is_dir,
            };
            if item.is_dir {
                out.put(&local_header(&w, false)).map_err(Error::write)?;
            } else if let Some(target) = &item.link {
                // A link is stored as its target, the way Info-ZIP does on Unix.
                let data = target.as_os_str().as_encoded_bytes().to_vec();
                w.mode = 0o120777;
                (w.crc, w.size, w.packed) = (crc32fast::hash(&data), data.len() as u64, data.len() as u64);
                out.put(&local_header(&w, false)).map_err(Error::write)?;
                out.put(&data).map_err(Error::write)?;
            } else if small(i) {
                let p = loop {
                    if let Some(r) = ready.remove(&i) {
                        break r?;
                    }
                    match results.recv_timeout(Duration::from_millis(50)) {
                        Ok((j, r)) => {
                            ready.insert(j, r);
                        }
                        Err(_) if ctl.cancelled() => return Err(Error::Cancelled),
                        Err(crossbeam_channel::RecvTimeoutError::Timeout) => {}
                        Err(_) => return Err(Error::Other("compression stopped".into())),
                    }
                };
                in_flight = in_flight.saturating_sub(item.size.max(1));
                (w.method, w.crc, w.size, w.packed) = (p.method, p.crc, p.size, p.data.len() as u64);
                out.put(&local_header(&w, w.size >= U32_MAX || w.packed >= U32_MAX)).map_err(Error::write)?;
                out.put(&p.data).map_err(Error::write)?;
                ctl.done.fetch_add(w.size, Ordering::Relaxed);
            } else {
                stream_big(&mut out, &mut w, item, level, ctl)?;
            }
            written.push(w);
        }
        Ok(())
    })?;
    central(&mut out, &written)?;
    let file = out.w.into_inner().map_err(|e| Error::write(e.into_error()))?;
    file.sync_all().map_err(Error::write)
}

/// A big file, compressed on every core straight into the output; its header patched after.
fn stream_big<W: Write + Seek>(out: &mut Out<W>, w: &mut Written, item: &Item, level: u32, ctl: &Ctl) -> Result<(), Error> {
    let mut src = File::open(&item.path).map_err(|e| Error::io(&item.path, e))?;
    w.method = if level == 0 { STORED } else { DEFLATE };
    let header = local_header(w, true);
    out.put(&header).map_err(Error::write)?;
    let start = out.pos;
    let mut crc = crc32fast::Hasher::new();
    let mut size = 0u64;
    let mut buf = vec![0u8; 1 << 20];
    let mut feed = |sink: &mut dyn Write| -> Result<(), Error> {
        loop {
            if ctl.cancelled() {
                return Err(Error::Cancelled);
            }
            let k = src.read(&mut buf).map_err(|e| Error::io(&item.path, e))?;
            if k == 0 {
                return Ok(());
            }
            crc.update(&buf[..k]);
            sink.write_all(&buf[..k]).map_err(Error::write)?;
            size += k as u64;
            ctl.done.fetch_add(k as u64, Ordering::Relaxed);
        }
    };
    if level == 0 {
        feed(&mut out.w)?;
    } else {
        let mut enc = super::pardeflate::ParDeflate::new(&mut out.w, level);
        feed(&mut enc)?;
        enc.finish().map_err(Error::write)?;
    }
    out.w.flush().map_err(Error::write)?;
    let end = out.w.stream_position().map_err(Error::write)?;
    out.pos = end;
    (w.crc, w.size, w.packed) = (crc.finalize(), size, end - start);
    // Stored data that came out bigger can't be re-done in place: keep it (it still reads).
    let patched = local_header(w, true);
    out.w.seek(SeekFrom::Start(w.offset)).map_err(Error::write)?;
    out.w.write_all(&patched).map_err(Error::write)?;
    out.w.seek(SeekFrom::Start(end)).map_err(Error::write)?;
    Ok(())
}

fn central<W: Write + Seek>(out: &mut Out<W>, written: &[Written]) -> Result<(), Error> {
    let cd_start = out.pos;
    for w in written {
        out.put(&central_entry(w)).map_err(Error::write)?;
    }
    let cd_size = out.pos - cd_start;
    let n = written.len() as u64;
    let big = n >= 0xFFFF || cd_start >= U32_MAX || cd_size >= U32_MAX;
    if big {
        let at = out.pos;
        let mut e = Le::default();
        e.u32(0x0606_4b50).u64(44).u16(45).u16(45).u32(0).u32(0).u64(n).u64(n).u64(cd_size).u64(cd_start);
        e.u32(0x0706_4b50).u32(0).u64(at).u32(1);
        out.put(&e.0).map_err(Error::write)?;
    }
    let c16 = |v: u64| if big { 0xFFFF } else { v as u16 };
    let c32 = |v: u64| if big { U32_MAX as u32 } else { v as u32 };
    let mut e = Le::default();
    e.u32(0x0605_4b50).u16(0).u16(0).u16(c16(n)).u16(c16(n)).u32(c32(cd_size)).u32(c32(cd_start)).u16(0);
    out.put(&e.0).map_err(Error::write)?;
    out.w.flush().map_err(Error::write)
}
