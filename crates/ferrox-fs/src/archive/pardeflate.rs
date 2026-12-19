//! Deflate on every core, the way pigz does it. Derived from RustyFiles' rf-archive, MIT licensed,
//! Copyright (c) 2026 Özer Güzel (gelenmedya); see THIRD-PARTY-NOTICES.md.
//!
//! How it works: the input is cut into [`BLOCK`]-byte blocks compressed in parallel, each primed with
//! the 32 KiB before it and ended with a sync flush, so the blocks joined in order are one raw
//! Deflate stream that any inflater reads. Compression is a little worse than one stream (a
//! match can't reach into the block before beyond the window it was primed with: it can't
//! anyway) and N times faster.

use std::collections::BTreeMap;
use std::io::{self, Write};
use std::sync::{Arc, Mutex, mpsc};
use std::thread::JoinHandle;

use flate2::{Compress, Compression, FlushCompress, Status};

const BLOCK: usize = if cfg!(test) { 64 << 10 } else { 1 << 20 };
/// Deflate's window: how far back a match reaches.
const WINDOW: usize = 32 << 10;

struct Job {
    seq: u64,
    dict: Vec<u8>,
    data: Vec<u8>,
    last: bool,
}

type Done = (u64, io::Result<Vec<u8>>);

pub fn threads() -> usize {
    std::thread::available_parallelism().map_or(4, |n| n.get()).clamp(1, 64)
}

/// A writer that deflates what it is given on a pool of threads and writes the raw Deflate
/// stream to `out`, in order. [`finish`](Self::finish) must be called; dropped without it, the
/// threads stop and the stream is left unfinished.
pub struct ParDeflate<W: Write> {
    /// `None` once finished.
    out: Option<W>,
    block: Vec<u8>,
    tail: Vec<u8>,
    jobs: Option<mpsc::SyncSender<Job>>,
    done: mpsc::Receiver<Done>,
    workers: Vec<JoinHandle<()>>,
    back: BTreeMap<u64, Vec<u8>>,
    sent: u64,
    written: u64,
    ahead: u64,
    crc: crc32fast::Hasher,
    size: u64,
}

impl<W: Write> ParDeflate<W> {
    /// `level` 1 to 9.
    pub fn new(out: W, level: u32) -> Self {
        let n = threads();
        let (jobs, inbox) = mpsc::sync_channel::<Job>(n);
        let inbox = Arc::new(Mutex::new(inbox));
        let (report, done) = mpsc::channel::<Done>();
        let workers = (0..n)
            .map(|_| {
                let (inbox, report) = (inbox.clone(), report.clone());
                std::thread::Builder::new()
                    .name("ferrox-deflate".into())
                    .spawn(move || work(&inbox, &report, level))
                    .expect("spawning a deflate thread")
            })
            .collect();
        ParDeflate {
            out: Some(out),
            block: Vec::with_capacity(BLOCK),
            tail: Vec::new(),
            jobs: Some(jobs),
            done,
            workers,
            back: BTreeMap::new(),
            sent: 0,
            written: 0,
            ahead: (n as u64) * 2,
            crc: crc32fast::Hasher::new(),
            size: 0,
        }
    }

    fn send(&mut self, last: bool) -> io::Result<()> {
        let data = std::mem::replace(&mut self.block, if last { Vec::new() } else { Vec::with_capacity(BLOCK) });
        let dict = std::mem::take(&mut self.tail);
        if !last {
            self.tail = data[data.len().saturating_sub(WINDOW)..].to_vec();
        }
        let job = Job { seq: self.sent, dict, data, last };
        self.jobs.as_ref().ok_or_else(stopped)?.send(job).map_err(|_| stopped())?;
        self.sent += 1;
        // Memory stays bounded: never more than `ahead` blocks out.
        while self.sent - self.written > self.ahead {
            self.collect(true)?;
        }
        self.collect(false)
    }

    /// Writes the blocks that are back, in order; with `wait`, waits for at least the next one.
    fn collect(&mut self, wait: bool) -> io::Result<()> {
        if wait && !self.back.contains_key(&self.written) {
            loop {
                let (seq, r) = self.done.recv().map_err(|_| stopped())?;
                self.back.insert(seq, r?);
                if seq == self.written {
                    break;
                }
            }
        }
        while let Ok((seq, r)) = self.done.try_recv() {
            self.back.insert(seq, r?);
        }
        while let Some(b) = self.back.remove(&self.written) {
            self.out.as_mut().ok_or_else(stopped)?.write_all(&b)?;
            self.written += 1;
        }
        Ok(())
    }

    /// Ends the stream. Returns the output, the CRC-32 and the size of what went in.
    pub fn finish(mut self) -> io::Result<(W, u32, u64)> {
        self.send(true)?;
        while self.written < self.sent {
            self.collect(true)?;
        }
        self.jobs = None;
        for w in self.workers.drain(..) {
            let _ = w.join();
        }
        let crc = std::mem::take(&mut self.crc).finalize();
        let out = self.out.take().ok_or_else(stopped)?;
        Ok((out, crc, self.size))
    }
}

impl<W: Write> Write for ParDeflate<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let room = BLOCK - self.block.len();
        let n = buf.len().min(room);
        self.block.extend_from_slice(&buf[..n]);
        self.crc.update(&buf[..n]);
        self.size += n as u64;
        if self.block.len() == BLOCK {
            self.send(false)?;
        }
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl<W: Write> Drop for ParDeflate<W> {
    fn drop(&mut self) {
        self.jobs = None;
        for w in self.workers.drain(..) {
            let _ = w.join();
        }
    }
}

fn stopped() -> io::Error {
    io::Error::other("compression stopped")
}

fn work(inbox: &Mutex<mpsc::Receiver<Job>>, report: &mpsc::Sender<Done>, level: u32) {
    let mut c = Compress::new(Compression::new(level.clamp(1, 9)), false);
    loop {
        let job = inbox.lock().unwrap_or_else(|e| e.into_inner()).recv();
        let Ok(job) = job else { return };
        c.reset();
        let r = deflate_block(&mut c, &job);
        if report.send((job.seq, r)).is_err() {
            return;
        }
    }
}

fn deflate_block(c: &mut Compress, job: &Job) -> io::Result<Vec<u8>> {
    if !job.dict.is_empty() {
        c.set_dictionary(&job.dict).map_err(io::Error::other)?;
    }
    let flush = if job.last { FlushCompress::Finish } else { FlushCompress::Sync };
    let mut out = Vec::with_capacity(job.data.len() / 2 + 1024);
    let start = c.total_in();
    loop {
        if out.capacity() - out.len() < 1024 {
            out.reserve(out.capacity().max(64 << 10));
        }
        let fed = (c.total_in() - start) as usize;
        let status = c.compress_vec(&job.data[fed..], &mut out, flush).map_err(io::Error::other)?;
        let fed = (c.total_in() - start) as usize;
        let room_left = out.capacity() > out.len();
        match status {
            Status::StreamEnd => break,
            // A flush is complete once it stopped with room to spare.
            _ if !job.last && fed == job.data.len() && room_left => break,
            _ => {}
        }
    }
    Ok(out)
}

/// A gzip file around [`ParDeflate`].
pub struct ParGz<W: Write>(ParDeflate<W>);

impl<W: Write> ParGz<W> {
    pub fn new(mut out: W, level: u32) -> io::Result<Self> {
        // ID, CM=deflate, no flags, no time, XFL, OS=Unix.
        out.write_all(&[0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 3])?;
        Ok(ParGz(ParDeflate::new(out, level)))
    }

    pub fn finish(self) -> io::Result<W> {
        let (mut out, crc, size) = self.0.finish()?;
        out.write_all(&crc.to_le_bytes())?;
        out.write_all(&(size as u32).to_le_bytes())?;
        Ok(out)
    }
}

impl<W: Write> Write for ParGz<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
