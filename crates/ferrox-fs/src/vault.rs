//! Locking: a file or folder sealed under a PIN into one `<name>.ferrox-lock` file.
//!
//! Nothing inside the item can be read without the PIN: its content and, for a folder, every
//! name, permission and date inside it travel as a tar stream inside the encryption, together
//! with the item's own name (which unlocking restores). The locked file is named after the item
//! so it can be found again; with [`lock`]'s `hide_name` it gets a random `Locked-xxxxxx` name
//! instead, and then nothing at all about the item shows without the PIN.
//!
//! # Cryptography
//! - **Key:** Argon2id (RFC 9106) from the PIN and a random 16-byte salt, 512 MiB and 2 passes,
//!   about a second per guess. The memory cost is what makes guessing on GPUs expensive; a
//!   PIN has few values, so this cost is the whole defence of a PIN-only lock.
//! - **Device key (optional):** 32 random bytes kept in `~/.local/share/ferrox/device.key`,
//!   fed to Argon2id as its secret input. A copy of the locked file is then useless without
//!   that key file, whatever the PIN; and lost with it.
//! - **Encryption:** XChaCha20-Poly1305 in the STREAM construction (Hoang, Reyhanitabar,
//!   Rogaway, Vizár 2015) over 64 KiB segments: each segment is authenticated, and segments
//!   that are changed, reordered, dropped or cut off are all detected. The header is bound to
//!   every segment as associated data, so its parameters can't be changed either.
//!
//! # File layout
//! `FERROXLK`, version (1), flags (bit 0: device key), Argon2 memory KiB / passes / lanes
//! (u32 LE each), salt (16), device key id (16, zero without), STREAM nonce (19), then the
//! segments (each up to 64 KiB of plaintext + a 16-byte tag; the last one marked as last).
//!
//! # Safety of the data
//! The original is deleted only after the new file has been written, flushed to disk and read
//! back in full with every tag checked. Unlocking unpacks into a private hidden folder and moves
//! the item into place only once the whole stream has been authenticated, so a wrong PIN or a
//! damaged file leaves nothing half-unpacked behind. Deleting the original can't promise the old
//! blocks are gone from the disk (SSDs and copy-on-write file systems keep old copies); full-disk
//! encryption is what protects those.

use std::fmt;
use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use aead_stream::{DecryptorBE32, EncryptorBE32, StreamBE32};
use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::aead::Payload;
use chacha20poly1305::{Key, KeyInit, XChaCha20Poly1305};
use ferrox_core::kind::LOCKED_EXT;
use ferrox_core::pin::Pin;
use zeroize::Zeroizing;

type Cipher = XChaCha20Poly1305;
type StreamNonce = aead_stream::Nonce<Cipher, StreamBE32<Cipher>>;

const MAGIC: &[u8; 8] = b"FERROXLK";
const VERSION: u8 = 1;
const FLAG_DEVICE: u8 = 1;
const SALT_LEN: usize = 16;
const KEY_ID_LEN: usize = 16;
const NONCE_LEN: usize = 19; // XChaCha20's 24 bytes less STREAM's 5 (32-bit counter + last flag)
const HEADER_LEN: usize = 8 + 1 + 1 + 4 * 3 + SALT_LEN + KEY_ID_LEN + NONCE_LEN;
const SEGMENT: usize = 64 * 1024;
const TAG: usize = 16;

/// Argon2id's costs. New locks use [`KdfParams::DEFAULT`]; a lock records its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KdfParams {
    pub memory_kib: u32,
    pub passes: u32,
    pub lanes: u32,
}

impl KdfParams {
    pub const DEFAULT: Self = KdfParams { memory_kib: 512 * 1024, passes: 2, lanes: 1 };

    /// What a header may ask for: a crafted file must not make us allocate terabytes.
    fn plausible(self) -> bool {
        (1..=16).contains(&self.lanes) && (8 * self.lanes..=4 * 1024 * 1024).contains(&self.memory_kib) && (1..=64).contains(&self.passes)
    }
}

#[derive(Debug)]
pub enum VaultError {
    WrongPin,
    Damaged,
    NotLocked,
    AlreadyLocked,
    NeedsDeviceKey,
    OtherDevice,
    Cancelled,
    Refused(&'static str),
    Io(io::Error),
}

impl fmt::Display for VaultError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            VaultError::WrongPin => f.write_str("Wrong PIN"),
            VaultError::Damaged => f.write_str("The locked file is damaged or was changed"),
            VaultError::NotLocked => f.write_str("Not a locked file, or locked by a newer Ferrox"),
            VaultError::AlreadyLocked => f.write_str("Already locked"),
            VaultError::NeedsDeviceKey => {
                f.write_str("Locked to a computer's key, and this computer has none (was ~/.local/share/ferrox/device.key lost?)")
            }
            VaultError::OtherDevice => f.write_str("Locked to another computer's key"),
            VaultError::Cancelled => f.write_str("Cancelled"),
            VaultError::Refused(why) => f.write_str(why),
            VaultError::Io(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for VaultError {}

impl From<io::Error> for VaultError {
    fn from(e: io::Error) -> Self {
        VaultError::Io(e)
    }
}

/// Where a job reports progress (bytes) and learns it was cancelled.
pub struct Ctl<'a> {
    pub cancel: &'a AtomicBool,
    pub progress: &'a AtomicU64,
}

impl Ctl<'_> {
    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }
}

/// Whether `path` names a locked item (by its extension; the header decides for real).
pub fn is_locked(path: &Path) -> bool {
    path.extension().is_some_and(|e| e == LOCKED_EXT)
}

// ── the device key ──────────────────────────────────────────────────────────────────────────

const DEVICE_MAGIC: &[u8; 4] = b"FXDK";

/// The secret that ties locks to this computer.
pub struct DeviceKey {
    id: [u8; KEY_ID_LEN],
    key: Zeroizing<[u8; 32]>,
}

impl DeviceKey {
    pub fn default_path() -> PathBuf {
        dirs::data_dir().unwrap_or_else(|| PathBuf::from("/nonexistent")).join("ferrox").join("device.key")
    }

    /// The key at `path`, if there is one.
    pub fn load(path: &Path) -> io::Result<Option<Self>> {
        let bytes = Zeroizing::new(match fs::read(path) {
            Ok(b) => b,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        });
        if bytes.len() != 4 + KEY_ID_LEN + 32 || &bytes[..4] != DEVICE_MAGIC {
            return Err(io::Error::new(io::ErrorKind::InvalidData, format!("{} is not a Ferrox device key", path.display())));
        }
        let mut id = [0; KEY_ID_LEN];
        id.copy_from_slice(&bytes[4..4 + KEY_ID_LEN]);
        let mut key = Zeroizing::new([0; 32]);
        key.copy_from_slice(&bytes[4 + KEY_ID_LEN..]);
        Ok(Some(DeviceKey { id, key }))
    }

    /// The key at `path`, made now (readable by the owner only) if there is none.
    pub fn load_or_create(path: &Path) -> io::Result<Self> {
        if let Some(k) = Self::load(path)? {
            return Ok(k);
        }
        if let Some(dir) = path.parent() {
            fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
        }
        let mut id = [0; KEY_ID_LEN];
        random(&mut id)?;
        let mut key = Zeroizing::new([0; 32]);
        random(&mut key[..])?;
        let mut bytes = Zeroizing::new(Vec::with_capacity(4 + KEY_ID_LEN + 32));
        bytes.extend_from_slice(DEVICE_MAGIC);
        bytes.extend_from_slice(&id);
        bytes.extend_from_slice(&key[..]);
        match fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(path) {
            Ok(mut f) => {
                f.write_all(&bytes)?;
                f.sync_all()?;
                Ok(DeviceKey { id, key })
            }
            // Another Ferrox made it a moment ago: use that one.
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Self::load(path)?.ok_or(e),
            Err(e) => Err(e),
        }
    }
}

// ── header and key ──────────────────────────────────────────────────────────────────────────

#[derive(Clone, Copy)]
struct Header {
    flags: u8,
    kdf: KdfParams,
    salt: [u8; SALT_LEN],
    key_id: [u8; KEY_ID_LEN],
    nonce: [u8; NONCE_LEN],
}

impl Header {
    fn new(kdf: KdfParams, device: Option<&DeviceKey>) -> io::Result<Self> {
        let mut h = Header {
            flags: if device.is_some() { FLAG_DEVICE } else { 0 },
            kdf,
            salt: [0; SALT_LEN],
            key_id: device.map_or([0; KEY_ID_LEN], |d| d.id),
            nonce: [0; NONCE_LEN],
        };
        random(&mut h.salt)?;
        random(&mut h.nonce)?;
        Ok(h)
    }

    fn encode(&self) -> [u8; HEADER_LEN] {
        let mut out = [0; HEADER_LEN];
        let mut at = 0;
        let mut put = |bytes: &[u8]| {
            out[at..at + bytes.len()].copy_from_slice(bytes);
            at += bytes.len();
        };
        put(MAGIC);
        put(&[VERSION, self.flags]);
        put(&self.kdf.memory_kib.to_le_bytes());
        put(&self.kdf.passes.to_le_bytes());
        put(&self.kdf.lanes.to_le_bytes());
        put(&self.salt);
        put(&self.key_id);
        put(&self.nonce);
        out
    }

    fn decode(b: &[u8; HEADER_LEN]) -> Result<Self, VaultError> {
        if &b[..8] != MAGIC || b[8] != VERSION || b[9] & !FLAG_DEVICE != 0 {
            return Err(VaultError::NotLocked);
        }
        let u32_at = |i: usize| u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
        let kdf = KdfParams { memory_kib: u32_at(10), passes: u32_at(14), lanes: u32_at(18) };
        if !kdf.plausible() {
            return Err(VaultError::NotLocked);
        }
        let mut h = Header { flags: b[9], kdf, salt: [0; SALT_LEN], key_id: [0; KEY_ID_LEN], nonce: [0; NONCE_LEN] };
        let rest = &b[22..];
        h.salt.copy_from_slice(&rest[..SALT_LEN]);
        h.key_id.copy_from_slice(&rest[SALT_LEN..SALT_LEN + KEY_ID_LEN]);
        h.nonce.copy_from_slice(&rest[SALT_LEN + KEY_ID_LEN..]);
        Ok(h)
    }

    fn stream_nonce(&self) -> &StreamNonce {
        <&StreamNonce>::try_from(&self.nonce[..]).expect("nonce length matches STREAM's")
    }
}

/// The 32-byte key: Argon2id over the PIN and salt, with the device key as Argon2's secret input.
fn derive(pin: &Pin, header: &Header, device: Option<&DeviceKey>) -> Result<Cipher, VaultError> {
    let k = header.kdf;
    let params = Params::new(k.memory_kib, k.passes, k.lanes, Some(32)).map_err(|_| VaultError::NotLocked)?;
    let argon = match device {
        Some(d) => Argon2::new_with_secret(&d.key[..], Algorithm::Argon2id, Version::V0x13, params).map_err(|_| VaultError::NotLocked)?,
        None => Argon2::new(Algorithm::Argon2id, Version::V0x13, params),
    };
    let mut key = Zeroizing::new([0u8; 32]);
    argon.hash_password_into(pin.as_bytes(), &header.salt, &mut key[..]).map_err(|e| VaultError::Io(io::Error::other(e.to_string())))?;
    Ok(Cipher::new(<&Key>::try_from(&key[..]).expect("32 bytes")))
}

/// The device key a header asks for, checked against the one this computer has.
fn device_for<'a>(header: &Header, device: Option<&'a DeviceKey>) -> Result<Option<&'a DeviceKey>, VaultError> {
    if header.flags & FLAG_DEVICE == 0 {
        return Ok(None);
    }
    match device {
        None => Err(VaultError::NeedsDeviceKey),
        Some(d) if d.id != header.key_id => Err(VaultError::OtherDevice),
        Some(d) => Ok(Some(d)),
    }
}

// ── the encrypted stream ────────────────────────────────────────────────────────────────────

/// Encrypts what is written to it, segment by segment.
struct Sealer<'a, W: Write> {
    out: W,
    enc: Option<EncryptorBE32<Cipher>>,
    plain: Zeroizing<Vec<u8>>,
    aad: [u8; HEADER_LEN],
    ctl: &'a Ctl<'a>,
    cancelled: bool,
}

impl<'a, W: Write> Sealer<'a, W> {
    fn new(out: W, cipher: Cipher, header: &Header, ctl: &'a Ctl<'a>) -> Self {
        let enc = EncryptorBE32::from_aead(cipher, header.stream_nonce());
        Sealer { out, enc: Some(enc), plain: Zeroizing::new(Vec::with_capacity(SEGMENT)), aad: header.encode(), ctl, cancelled: false }
    }

    fn seal_full_segment(&mut self) -> io::Result<()> {
        let enc = self.enc.as_mut().expect("not finished");
        let ct = enc.encrypt_next(Payload { msg: &self.plain, aad: &self.aad }).map_err(|_| io::Error::other("encryption failed"))?;
        self.out.write_all(&ct)?;
        self.plain.clear();
        Ok(())
    }

    /// Seals the last segment (possibly partial) and hands back the output.
    fn finish(mut self) -> io::Result<W> {
        let enc = self.enc.take().expect("finished once");
        let ct = enc.encrypt_last(Payload { msg: &self.plain, aad: &self.aad }).map_err(|_| io::Error::other("encryption failed"))?;
        self.out.write_all(&ct)?;
        self.out.flush()?;
        Ok(self.out)
    }
}

impl<W: Write> Write for Sealer<'_, W> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if self.ctl.cancelled() {
            self.cancelled = true;
            return Err(io::Error::other("cancelled"));
        }
        if data.is_empty() {
            return Ok(0);
        }
        // A full segment is sealed only once more data comes, so the last one is always marked last.
        if self.plain.len() == SEGMENT {
            self.seal_full_segment()?;
        }
        let take = (SEGMENT - self.plain.len()).min(data.len());
        self.plain.extend_from_slice(&data[..take]);
        self.ctl.progress.fetch_add(take as u64, Ordering::Relaxed);
        Ok(take)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// What went wrong inside a [`Opener`]: kept here because tar wraps the I/O errors it sees.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Fault {
    WrongPin,
    Damaged,
    Cancelled,
}

/// Decrypts and authenticates segment by segment; reads past the end only after the last
/// segment has been authenticated as the last.
struct Opener<'a, R: Read> {
    input: R,
    dec: Option<DecryptorBE32<Cipher>>,
    aad: [u8; HEADER_LEN],
    plain: Zeroizing<Vec<u8>>,
    at: usize,
    segments: u64,
    peeked: Option<u8>,
    finished: bool,
    fault: Option<Fault>,
    ctl: &'a Ctl<'a>,
}

impl<'a, R: Read> Opener<'a, R> {
    fn new(input: R, cipher: Cipher, header: &Header, ctl: &'a Ctl<'a>) -> Self {
        let dec = DecryptorBE32::from_aead(cipher, header.stream_nonce());
        Opener {
            input,
            dec: Some(dec),
            aad: header.encode(),
            plain: Zeroizing::new(Vec::new()),
            at: 0,
            segments: 0,
            peeked: None,
            finished: false,
            fault: None,
            ctl,
        }
    }

    fn fail(&mut self, fault: Fault) -> io::Error {
        self.fault = Some(fault);
        io::Error::other(format!("{fault:?}"))
    }

    fn next_segment(&mut self) -> io::Result<()> {
        if self.ctl.cancelled() {
            return Err(self.fail(Fault::Cancelled));
        }
        let mut ct = vec![0u8; SEGMENT + TAG];
        let mut n = 0;
        if let Some(b) = self.peeked.take() {
            ct[0] = b;
            n = 1;
        }
        n += read_full(&mut self.input, &mut ct[n..])?;
        let mut one = [0u8; 1];
        let last = read_full(&mut self.input, &mut one)? == 0;
        if !last {
            self.peeked = Some(one[0]);
        }
        self.ctl.progress.fetch_add(n as u64, Ordering::Relaxed);
        if n < TAG {
            return Err(self.fail(Fault::Damaged));
        }
        let payload = Payload { msg: &ct[..n], aad: &self.aad };
        let plain = if last {
            self.dec.take().ok_or(()).and_then(|d| d.decrypt_last(payload).map_err(|_| ()))
        } else {
            self.dec.as_mut().ok_or(()).and_then(|d| d.decrypt_next(payload).map_err(|_| ()))
        };
        match plain {
            Ok(p) => {
                self.plain = Zeroizing::new(p);
                self.at = 0;
                self.segments += 1;
                self.finished = last;
                Ok(())
            }
            // The first segment is where a wrong key shows; later, only changed data can fail.
            Err(()) => Err(self.fail(if self.segments == 0 { Fault::WrongPin } else { Fault::Damaged })),
        }
    }

    /// Reads (and so authenticates) everything that is left.
    fn drain(&mut self) -> io::Result<()> {
        io::copy(self, &mut io::sink()).map(|_| ())
    }
}

impl<R: Read> Read for Opener<'_, R> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        while self.at == self.plain.len() {
            if self.finished {
                return Ok(0);
            }
            self.next_segment()?;
        }
        let n = out.len().min(self.plain.len() - self.at);
        out[..n].copy_from_slice(&self.plain[self.at..self.at + n]);
        self.at += n;
        Ok(n)
    }
}

fn read_full(r: &mut impl Read, buf: &mut [u8]) -> io::Result<usize> {
    let mut n = 0;
    while n < buf.len() {
        match r.read(&mut buf[n..]) {
            Ok(0) => break,
            Ok(k) => n += k,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(n)
}

// ── lock and unlock ─────────────────────────────────────────────────────────────────────────

/// Seals `path` (file, link or folder) under `pin`, deletes it, and returns the locked file:
/// `<name>.ferrox-lock` beside it, or with `hide_name` a random `Locked-xxxxxx.ferrox-lock`.
pub fn lock(path: &Path, pin: &Pin, device: Option<&DeviceKey>, hide_name: bool, ctl: &Ctl) -> Result<PathBuf, VaultError> {
    lock_with(path, pin, device, hide_name, KdfParams::DEFAULT, ctl)
}

/// The longest file name most Linux file systems take, in bytes.
const NAME_MAX: usize = 255;

/// The `n`th choice of name for the locked `name`: `name.ferrox-lock`, then `name (2).ferrox-lock`…
/// `None` when it would be too long to be a file name.
fn shown_name(name: &std::ffi::OsStr, n: u32) -> Option<std::ffi::OsString> {
    let mut out = name.to_os_string();
    if n > 1 {
        out.push(format!(" ({n})"));
    }
    out.push(format!(".{LOCKED_EXT}"));
    (out.len() <= NAME_MAX).then_some(out)
}

fn lock_with(
    path: &Path,
    pin: &Pin,
    device: Option<&DeviceKey>,
    hide_name: bool,
    kdf: KdfParams,
    ctl: &Ctl,
) -> Result<PathBuf, VaultError> {
    let meta = fs::symlink_metadata(path)?;
    check_lockable(path, &meta)?;
    let parent = path.parent().ok_or(VaultError::Refused("Can't lock this item"))?;
    let header = Header::new(kdf, device)?;
    let cipher = derive(pin, &header, device)?;
    let part = seal(path, parent, &header, &cipher, ctl)?;
    let name = path.file_name().ok_or(VaultError::Refused("Can't lock this item"))?;
    // Moved into place without replacing anything: a name that turns out taken (even by
    // something made a moment ago) moves on to the next.
    let mut n = 1;
    let dest = loop {
        let candidate = match (hide_name, shown_name(name, n)) {
            (false, Some(shown)) => parent.join(shown),
            _ => parent.join(format!("Locked-{}.{LOCKED_EXT}", random_hex(3)?)),
        };
        match crate::sys::rename_noreplace(&part, &candidate) {
            Ok(()) => break candidate,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists && n < 10_000 => n += 1,
            Err(e) => {
                let _ = fs::remove_file(&part);
                return Err(e.into());
            }
        }
    };
    sync_dir(parent);
    let files = if meta.is_dir() { files_in(path) } else { vec![path.to_path_buf()] };
    crate::jobs::remove_all(path)?;
    for f in files {
        crate::thumbs::forget(&f);
    }
    sync_dir(parent);
    Ok(dest)
}

/// Seals `source` under `header` and `cipher` into a new hidden `.part` file in `dir`, flushed to
/// disk and read back in full. The caller renames it into place (or removes it).
fn seal(source: &Path, dir: &Path, header: &Header, cipher: &Cipher, ctl: &Ctl) -> Result<PathBuf, VaultError> {
    let meta = fs::symlink_metadata(source)?;
    let name = source.file_name().ok_or(VaultError::Refused("Can't lock this item"))?;
    let part = dir.join(format!(".ferrox-lock-{}.part", random_hex(6)?));
    let result = (|| {
        let file = fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&part)?;
        let mut out = BufWriter::new(file);
        out.write_all(&header.encode())?;
        let mut sealer = Sealer::new(out, cipher.clone(), header, ctl);
        let packed = (|| {
            let mut tar = tar::Builder::new(&mut sealer);
            tar.follow_symlinks(false);
            tar.mode(tar::HeaderMode::Complete);
            if meta.is_dir() {
                tar.append_dir_all(name, source)?
            } else {
                tar.append_path_with_name(source, name)?
            }
            tar.finish()
        })();
        if sealer.cancelled {
            return Err(VaultError::Cancelled);
        }
        packed?;
        let file = sealer.finish()?.into_inner().map_err(io::IntoInnerError::into_error)?;
        file.sync_all()?;
        drop(file);
        // Read it all back before anything is deleted or replaced.
        verify(&part, header, cipher.clone(), ctl)?;
        Ok(())
    })();
    match result {
        Ok(()) => Ok(part),
        Err(e) => {
            let _ = fs::remove_file(&part);
            Err(e)
        }
    }
}

fn check_lockable(path: &Path, meta: &fs::Metadata) -> Result<(), VaultError> {
    if is_locked(path) {
        return Err(VaultError::AlreadyLocked);
    }
    let abs = std::path::absolute(path)?;
    if abs.parent().is_none() {
        return Err(VaultError::Refused("Can't lock the whole file system"));
    }
    if dirs::home_dir().is_some_and(|h| h.starts_with(&abs)) {
        return Err(VaultError::Refused("Can't lock your home folder or a folder that holds it"));
    }
    if DeviceKey::default_path().starts_with(&abs) {
        return Err(VaultError::Refused("Can't lock the folder that holds Ferrox's device key"));
    }
    if meta.is_dir() && abs.parent().and_then(|p| fs::metadata(p).ok()).is_some_and(|p| p.dev() != meta.dev()) {
        return Err(VaultError::Refused("Can't lock a whole drive"));
    }
    Ok(())
}

fn verify(part: &Path, header: &Header, cipher: Cipher, ctl: &Ctl) -> Result<(), VaultError> {
    // Verification is not progress the user waits for twice: count it separately.
    let quiet = AtomicU64::new(0);
    let inner = Ctl { cancel: ctl.cancel, progress: &quiet };
    let mut input = BufReader::new(File::open(part)?);
    let mut head = [0u8; HEADER_LEN];
    input.read_exact(&mut head)?;
    if head != header.encode() {
        return Err(VaultError::Damaged);
    }
    let mut opener = Opener::new(input, cipher, header, &inner);
    match opener.drain() {
        Ok(()) => Ok(()),
        Err(e) => Err(fault_error(opener.fault, e)),
    }
}

/// Unseals a locked file next to itself under its original name (or a free variant of it),
/// deletes the locked file, and returns the restored item.
pub fn unlock(locked: &Path, pin: &Pin, device: Option<&DeviceKey>, ctl: &Ctl) -> Result<PathBuf, VaultError> {
    let parent = locked.parent().ok_or(VaultError::NotLocked)?;
    let (_, _, mut opener) = open_stream(locked, pin, device, ctl)?;
    let staging = parent.join(format!(".ferrox-unlock-{}", random_hex(6)?));
    let result = unpack(&mut opener, &staging).and_then(|item| {
        let is_dir = fs::symlink_metadata(&item)?.is_dir();
        let wanted = parent.join(item.file_name().ok_or(VaultError::Damaged)?);
        let dest = if fs::symlink_metadata(&wanted).is_ok() { crate::jobs::free_name(&wanted, is_dir) } else { wanted };
        fs::rename(&item, &dest)?;
        Ok(dest)
    });
    let _ = crate::jobs::remove_all(&staging);
    let dest = result?;
    fs::remove_file(locked)?;
    sync_dir(parent);
    Ok(dest)
}

/// Opens a locked file and checks the PIN on its first segment, before anything is written.
fn open_stream<'a>(
    locked: &Path,
    pin: &Pin,
    device: Option<&DeviceKey>,
    ctl: &'a Ctl<'a>,
) -> Result<(Header, Cipher, Opener<'a, BufReader<File>>), VaultError> {
    let mut input = BufReader::new(File::open(locked)?);
    let mut head = [0u8; HEADER_LEN];
    input.read_exact(&mut head).map_err(|_| VaultError::NotLocked)?;
    let header = Header::decode(&head)?;
    let cipher = derive(pin, &header, device_for(&header, device)?)?;
    let mut opener = Opener::new(input, cipher.clone(), &header, ctl);
    if let Err(e) = opener.next_segment() {
        return Err(fault_error(opener.fault, e));
    }
    Ok((header, cipher, opener))
}

/// Unpacks the stream into `staging` (made here, mode 700), authenticates it to its last segment,
/// and returns the one item it held. On failure `staging` may hold a part: the caller removes it.
fn unpack<R: Read>(opener: &mut Opener<R>, staging: &Path) -> Result<PathBuf, VaultError> {
    fs::DirBuilder::new().mode(0o700).create(staging)?;
    let unpacked = {
        let mut archive = tar::Archive::new(&mut *opener);
        archive.set_preserve_permissions(true);
        archive.set_preserve_mtime(true);
        archive.set_overwrite(false);
        archive.set_unpack_xattrs(false);
        archive.unpack(staging)
    };
    // tar stops at its end marker: authenticate the rest, up to the segment marked last.
    if let Err(e) = unpacked.and_then(|()| opener.drain()) {
        return Err(fault_error(opener.fault, e));
    }
    only_item(staging)
}

/// The one entry of a folder (a session or staging folder holds exactly one item).
fn only_item(dir: &Path) -> Result<PathBuf, VaultError> {
    let mut items = fs::read_dir(dir)?.collect::<io::Result<Vec<_>>>()?;
    match (items.pop(), items.is_empty()) {
        (Some(item), true) => Ok(item.path()),
        _ => Err(VaultError::Damaged),
    }
}

// ── open for a while ────────────────────────────────────────────────────────────────────────

/// Where opened items live: `$XDG_RUNTIME_DIR/ferrox-unlocked`, a private folder in RAM (tmpfs),
/// so what is decrypted there never reaches a disk and is gone at logout at the latest.
pub fn sessions_root() -> Result<PathBuf, VaultError> {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).filter(|p| p.is_absolute());
    let Some(runtime) = runtime.filter(|p| crate::sys::is_ram_fs(p)) else {
        return Err(VaultError::Refused("There is no private folder in memory to open it in ($XDG_RUNTIME_DIR); use Unlock permanently"));
    };
    let root = runtime.join("ferrox-unlocked");
    fs::DirBuilder::new().mode(0o700).create(&root).or_else(|e| if e.kind() == io::ErrorKind::AlreadyExists { Ok(()) } else { Err(e) })?;
    Ok(root)
}

/// Whether `path` lies inside an opened item (so it must not be copied to the disk behind the
/// user's back: no thumbnails, no Trash).
pub fn is_session_path(path: &Path) -> bool {
    std::env::var_os("XDG_RUNTIME_DIR").is_some_and(|r| path.starts_with(Path::new(&r).join("ferrox-unlocked")))
}

/// A locked item opened for a while. Its contents are decrypted into a private folder in RAM; the
/// locked file stays as it was until [`Session::close`] seals the changes back into it and wipes
/// the folder. The key is kept (in memory that is wiped on drop) so closing needs no PIN.
pub struct Session {
    pub locked: PathBuf,
    root: PathBuf,
    header: Header,
    cipher: Cipher,
    /// What the item looked like when opened; `None` when the session was found left over from
    /// a Ferrox that ended without locking (changes unknown: it is sealed back in any case).
    baseline: Option<u64>,
    /// Opened by another Ferrox that is still running: that one locks it.
    borrowed: bool,
}

impl fmt::Debug for Session {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Session").field("locked", &self.locked).field("root", &self.root).finish_non_exhaustive()
    }
}

impl Session {
    /// Checks the PIN and decrypts the item into RAM. If an earlier Ferrox ended while it was
    /// open, its folder (with any changes made since) is picked up again instead.
    pub fn open(locked: &Path, pin: &Pin, device: Option<&DeviceKey>, ctl: &Ctl) -> Result<Self, VaultError> {
        let base = sessions_root()?;
        let (header, cipher, mut opener) = open_stream(locked, pin, device, ctl)?;
        let id: String = header.salt[..8].iter().map(|b| format!("{b:02x}")).collect();
        let root = base.join(&id);
        let owner = base.join(format!("{id}.pid"));
        let mut session = Session { locked: locked.to_path_buf(), root, header, cipher, baseline: None, borrowed: false };
        if session.root.exists() {
            only_item(&session.root)?;
            session.borrowed = fs::read_to_string(&owner)
                .ok()
                .and_then(|p| p.trim().parse::<u32>().ok())
                .is_some_and(|pid| pid != std::process::id() && Path::new(&format!("/proc/{pid}")).exists());
        } else {
            let staging = base.join(format!(".{id}-{}", random_hex(4)?));
            match unpack(&mut opener, &staging) {
                Ok(item) => session.baseline = Some(fingerprint(&item)),
                Err(e) => {
                    let _ = crate::jobs::remove_all(&staging);
                    return Err(e);
                }
            }
            fs::rename(&staging, &session.root)?;
        }
        if !session.borrowed {
            fs::write(&owner, std::process::id().to_string())?;
        }
        Ok(session)
    }

    /// The opened file or folder.
    pub fn item(&self) -> Option<PathBuf> {
        only_item(&self.root).ok()
    }

    /// The private folder that holds [`Session::item`].
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Seals the item back into the locked file if it changed, then wipes it from memory. On
    /// failure the session is handed back untouched, so nothing is lost.
    pub fn close(self, ctl: &Ctl) -> Result<(), Box<(Self, VaultError)>> {
        if self.borrowed {
            return Ok(());
        }
        let Some(item) = self.item() else {
            // Already closed (by another Ferrox) or emptied: the locked file stays as it was.
            self.wipe();
            return Ok(());
        };
        if self.baseline != Some(fingerprint(&item))
            && let Err(e) = self.write_back(&item, ctl)
        {
            return Err(Box::new((self, e)));
        }
        self.wipe();
        Ok(())
    }

    fn write_back(&self, item: &Path, ctl: &Ctl) -> Result<(), VaultError> {
        let parent = self.locked.parent().ok_or(VaultError::NotLocked)?;
        let mut header = Header { nonce: [0; NONCE_LEN], ..self.header };
        random(&mut header.nonce)?;
        let part = seal(item, parent, &header, &self.cipher, ctl)?;
        if let Err(e) = fs::rename(&part, &self.locked) {
            let _ = fs::remove_file(&part);
            return Err(e.into());
        }
        sync_dir(parent);
        Ok(())
    }

    fn wipe(&self) {
        let _ = crate::jobs::remove_all(&self.root);
        if let Some(base) = self.root.parent()
            && let Some(id) = self.root.file_name()
        {
            let _ = fs::remove_file(base.join(format!("{}.pid", id.to_string_lossy())));
        }
    }
}

/// A digest of a tree's names, sizes, times and modes, to tell whether it changed.
fn fingerprint(item: &Path) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut entries = Vec::new();
    let mut stack = vec![item.to_path_buf()];
    while let Some(p) = stack.pop() {
        let Ok(m) = fs::symlink_metadata(&p) else { continue };
        entries.push((p.strip_prefix(item).map(Path::to_path_buf).unwrap_or_default(), m.len(), m.mtime(), m.mtime_nsec(), m.mode()));
        if m.is_dir()
            && let Ok(rd) = fs::read_dir(&p)
        {
            stack.extend(rd.flatten().map(|e| e.path()));
        }
    }
    entries.sort();
    let mut h = std::collections::hash_map::DefaultHasher::new();
    entries.hash(&mut h);
    h.finish()
}

/// For each of `roots`, whether another program has a file inside it open, or was started with a
/// path inside it (an editor that keeps no file open still names it on its command line).
pub fn in_use(roots: &[PathBuf]) -> Vec<bool> {
    let mut used = vec![false; roots.len()];
    let me = std::process::id().to_string();
    let Ok(procs) = fs::read_dir("/proc") else { return used };
    for p in procs.flatten() {
        let name = p.file_name();
        let pid = name.to_string_lossy();
        if !pid.bytes().all(|b| b.is_ascii_digit()) || pid == me {
            continue;
        }
        let mut mark = |path: &Path| {
            for (i, r) in roots.iter().enumerate() {
                if path.starts_with(r) {
                    used[i] = true;
                }
            }
        };
        if let Ok(fds) = fs::read_dir(p.path().join("fd")) {
            for fd in fds.flatten() {
                if let Ok(target) = fs::read_link(fd.path()) {
                    mark(&target);
                }
            }
        }
        if let Ok(cmdline) = fs::read(p.path().join("cmdline")) {
            for arg in cmdline.split(|b| *b == 0).filter(|a| a.first() == Some(&b'/')) {
                use std::os::unix::ffi::OsStrExt;
                mark(Path::new(std::ffi::OsStr::from_bytes(arg)));
            }
        }
        if used.iter().all(|u| *u) {
            break;
        }
    }
    used
}

fn fault_error(fault: Option<Fault>, e: io::Error) -> VaultError {
    match fault {
        Some(Fault::WrongPin) => VaultError::WrongPin,
        Some(Fault::Damaged) => VaultError::Damaged,
        Some(Fault::Cancelled) => VaultError::Cancelled,
        None => VaultError::Io(e),
    }
}

// ── helpers ─────────────────────────────────────────────────────────────────────────────────

fn random(buf: &mut [u8]) -> io::Result<()> {
    getrandom::fill(buf).map_err(|e| io::Error::other(format!("no randomness from the system: {e}")))
}

fn random_hex(bytes: usize) -> io::Result<String> {
    let mut b = vec![0u8; bytes];
    random(&mut b)?;
    Ok(b.iter().map(|x| format!("{x:02x}")).collect())
}

/// The files and links inside `dir` (not following links), for clearing their thumbnails.
fn files_in(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            match e.file_type() {
                Ok(t) if t.is_dir() => stack.push(e.path()),
                Ok(_) => out.push(e.path()),
                Err(_) => {}
            }
        }
    }
    out
}

fn sync_dir(dir: &Path) {
    if let Ok(d) = File::open(dir) {
        let _ = d.sync_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;
    use std::os::unix::fs::PermissionsExt;

    /// Cheap Argon2 costs: the tests are about the format, not the cost.
    const FAST: KdfParams = KdfParams { memory_kib: 64, passes: 1, lanes: 1 };

    struct Job {
        cancel: AtomicBool,
        progress: AtomicU64,
    }

    impl Job {
        fn new() -> Self {
            Job { cancel: AtomicBool::new(false), progress: AtomicU64::new(0) }
        }
        fn ctl(&self) -> Ctl<'_> {
            Ctl { cancel: &self.cancel, progress: &self.progress }
        }
    }

    fn pin(s: &str) -> Pin {
        Pin::new(s).unwrap()
    }

    fn lock_fast(path: &Path, p: &str, device: Option<&DeviceKey>) -> PathBuf {
        lock_with(path, &pin(p), device, true, FAST, &Job::new().ctl()).unwrap()
    }

    #[test]
    fn locked_file_keeps_the_name_unless_hidden() {
        let t = TempDir::new("vault-names");
        let name = |p: &Path| p.file_name().unwrap().to_string_lossy().into_owned();
        let ctl = Job::new();

        let f = t.path().join("report.pdf");
        fs::write(&f, b"one").unwrap();
        let first = lock_with(&f, &pin("482915"), None, false, FAST, &ctl.ctl()).unwrap();
        assert_eq!(name(&first), "report.pdf.ferrox-lock");

        // Another item of the same name doesn't replace the first.
        fs::write(&f, b"two").unwrap();
        let second = lock_with(&f, &pin("482915"), None, false, FAST, &ctl.ctl()).unwrap();
        assert_eq!(name(&second), "report.pdf (2).ferrox-lock");
        assert!(first.exists());

        // The real name comes back from inside the encryption, whatever the locked file is called.
        let back = unlock(&second, &pin("482915"), None, &ctl.ctl()).unwrap();
        assert_eq!((name(&back), fs::read(&back).unwrap()), ("report.pdf".to_string(), b"two".to_vec()));

        // A name with no room for the extension gets a random one, as does a hidden one.
        let long = t.path().join("x".repeat(250));
        fs::write(&long, b"long").unwrap();
        assert!(name(&lock_with(&long, &pin("482915"), None, false, FAST, &ctl.ctl()).unwrap()).starts_with("Locked-"));
        let d = t.path().join("Private");
        fs::create_dir(&d).unwrap();
        assert!(name(&lock_with(&d, &pin("482915"), None, true, FAST, &ctl.ctl()).unwrap()).starts_with("Locked-"));
    }

    fn only_entry(dir: &Path) -> PathBuf {
        let mut v: Vec<PathBuf> = fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).collect();
        assert_eq!(v.len(), 1, "{v:?}");
        v.pop().unwrap()
    }

    #[test]
    fn file_round_trip_hides_name_and_content() {
        let t = TempDir::new("vault-file");
        let f = t.path().join("tax return 2026.txt");
        // Larger than a segment, not a multiple of one.
        let content: Vec<u8> = (0..200_000u32).map(|i| (i % 251) as u8).chain(*b"SECRET-MARKER").collect();
        fs::write(&f, &content).unwrap();
        fs::set_permissions(&f, fs::Permissions::from_mode(0o640)).unwrap();

        let locked = lock_fast(&f, "482915", None);
        assert!(!f.exists());
        assert_eq!(only_entry(t.path()), locked);
        let name = locked.file_name().unwrap().to_string_lossy().into_owned();
        assert!(name.starts_with("Locked-") && name.ends_with(".ferrox-lock"), "{name}");
        let sealed = fs::read(&locked).unwrap();
        for needle in [&b"tax return"[..], b"SECRET-MARKER", b"ustar"] {
            assert!(!sealed.windows(needle.len()).any(|w| w == needle), "{:?} visible", String::from_utf8_lossy(needle));
        }

        let back = unlock(&locked, &pin("482915"), None, &Job::new().ctl()).unwrap();
        assert_eq!(back, f);
        assert_eq!(fs::read(&f).unwrap(), content);
        assert_eq!(fs::metadata(&f).unwrap().permissions().mode() & 0o777, 0o640);
        assert_eq!(only_entry(t.path()), f, "no staging folder or locked file left");
    }

    #[test]
    fn folder_round_trip_keeps_structure() {
        let t = TempDir::new("vault-dir");
        let d = t.path().join("Photos");
        fs::create_dir_all(d.join("2026/empty")).unwrap();
        fs::write(d.join("2026/a.jpg"), b"jpeg bytes").unwrap();
        fs::write(d.join("notes.md"), b"# notes").unwrap();
        std::os::unix::fs::symlink("notes.md", d.join("link")).unwrap();

        let locked = lock_fast(&d, "48291573", None);
        assert!(!d.exists());
        let back = unlock(&locked, &pin("48291573"), None, &Job::new().ctl()).unwrap();
        assert_eq!(back, d);
        assert_eq!(fs::read(d.join("2026/a.jpg")).unwrap(), b"jpeg bytes");
        assert!(d.join("2026/empty").is_dir());
        assert_eq!(fs::read_link(d.join("link")).unwrap(), Path::new("notes.md"));
    }

    #[test]
    fn wrong_pin_changes_nothing() {
        let t = TempDir::new("vault-wrong");
        let f = t.path().join("a.txt");
        fs::write(&f, b"hello").unwrap();
        let locked = lock_fast(&f, "482915", None);
        let before = fs::read(&locked).unwrap();
        let err = unlock(&locked, &pin("482916"), None, &Job::new().ctl()).unwrap_err();
        assert!(matches!(err, VaultError::WrongPin), "{err:?}");
        assert_eq!(fs::read(&locked).unwrap(), before);
        assert_eq!(only_entry(t.path()), locked);
    }

    #[test]
    fn changed_or_cut_files_are_refused() {
        let t = TempDir::new("vault-tamper");
        let f = t.path().join("big.bin");
        fs::write(&f, vec![7u8; 3 * SEGMENT]).unwrap();
        let locked = lock_fast(&f, "482915", None);
        let good = fs::read(&locked).unwrap();

        // One flipped bit in the second segment.
        let mut bad = good.clone();
        bad[HEADER_LEN + SEGMENT + TAG + 100] ^= 1;
        fs::write(&locked, &bad).unwrap();
        assert!(matches!(unlock(&locked, &pin("482915"), None, &Job::new().ctl()), Err(VaultError::Damaged)));

        // Cut at a segment boundary: the new last segment was not sealed as last.
        fs::write(&locked, &good[..HEADER_LEN + 2 * (SEGMENT + TAG)]).unwrap();
        assert!(matches!(unlock(&locked, &pin("482915"), None, &Job::new().ctl()), Err(VaultError::Damaged)));

        // A header asking for less work is caught too (it is bound to every segment).
        let mut weaker = good.clone();
        weaker[14] = 2; // passes
        fs::write(&locked, &weaker).unwrap();
        assert!(unlock(&locked, &pin("482915"), None, &Job::new().ctl()).is_err());

        // A header asking for absurd memory is refused before anything is allocated.
        let mut greedy = good.clone();
        greedy[10..14].copy_from_slice(&u32::MAX.to_le_bytes());
        fs::write(&locked, &greedy).unwrap();
        assert!(matches!(unlock(&locked, &pin("482915"), None, &Job::new().ctl()), Err(VaultError::NotLocked)));

        assert_eq!(only_entry(t.path()), locked, "nothing unpacked");
        fs::write(&locked, &good).unwrap();
        unlock(&locked, &pin("482915"), None, &Job::new().ctl()).unwrap();
        assert_eq!(fs::read(&f).unwrap(), vec![7u8; 3 * SEGMENT]);
    }

    #[test]
    fn device_key_is_needed_when_used() {
        let t = TempDir::new("vault-device");
        let mine = DeviceKey::load_or_create(&t.path().join("keys/mine.key")).unwrap();
        let theirs = DeviceKey::load_or_create(&t.path().join("keys/theirs.key")).unwrap();
        assert_eq!(fs::metadata(t.path().join("keys/mine.key")).unwrap().permissions().mode() & 0o777, 0o600);
        let again = DeviceKey::load_or_create(&t.path().join("keys/mine.key")).unwrap();
        assert_eq!(again.id, mine.id, "an existing key is kept");

        let f = t.path().join("a.txt");
        fs::write(&f, b"hello").unwrap();
        let locked = lock_fast(&f, "482915", Some(&mine));
        let ctl = Job::new();
        assert!(matches!(unlock(&locked, &pin("482915"), None, &ctl.ctl()), Err(VaultError::NeedsDeviceKey)));
        assert!(matches!(unlock(&locked, &pin("482915"), Some(&theirs), &ctl.ctl()), Err(VaultError::OtherDevice)));
        unlock(&locked, &pin("482915"), Some(&mine), &ctl.ctl()).unwrap();
        assert_eq!(fs::read(&f).unwrap(), b"hello");
    }

    #[test]
    fn cancel_keeps_the_original() {
        let t = TempDir::new("vault-cancel");
        let f = t.path().join("a.bin");
        fs::write(&f, vec![1u8; 2 * SEGMENT]).unwrap();
        let job = Job::new();
        job.cancel.store(true, Ordering::Relaxed);
        let err = lock_with(&f, &pin("482915"), None, true, FAST, &job.ctl()).unwrap_err();
        assert!(matches!(err, VaultError::Cancelled), "{err:?}");
        assert_eq!(only_entry(t.path()), f, "no partial file left");
    }

    #[test]
    fn unlock_never_replaces() {
        let t = TempDir::new("vault-free");
        let f = t.path().join("a.txt");
        fs::write(&f, b"old").unwrap();
        let locked = lock_fast(&f, "482915", None);
        fs::write(&f, b"new one").unwrap();
        let back = unlock(&locked, &pin("482915"), None, &Job::new().ctl()).unwrap();
        assert_ne!(back, f);
        assert_eq!(fs::read(&f).unwrap(), b"new one");
        assert_eq!(fs::read(&back).unwrap(), b"old");
    }

    #[test]
    fn refusals() {
        let t = TempDir::new("vault-refuse");
        let f = t.path().join("a.txt");
        fs::write(&f, b"x").unwrap();
        let locked = lock_fast(&f, "482915", None);
        assert!(matches!(lock_with(&locked, &pin("482915"), None, true, FAST, &Job::new().ctl()), Err(VaultError::AlreadyLocked)));
        if let Some(home) = dirs::home_dir() {
            assert!(matches!(lock_with(&home, &pin("482915"), None, true, FAST, &Job::new().ctl()), Err(VaultError::Refused(_))));
        }
        let junk = t.path().join("junk.ferrox-lock2");
        fs::write(&junk, vec![0u8; 200]).unwrap();
        assert!(matches!(unlock(&junk, &pin("482915"), None, &Job::new().ctl()), Err(VaultError::NotLocked)));
    }
}

#[cfg(test)]
mod session_tests {
    use super::*;
    use crate::testutil::TempDir;

    const FAST: KdfParams = KdfParams { memory_kib: 64, passes: 1, lanes: 1 };

    fn ctl_parts() -> (AtomicBool, AtomicU64) {
        (AtomicBool::new(false), AtomicU64::new(0))
    }

    /// Sessions need a RAM folder; without one (some CI runners) there is nothing to test.
    fn ram() -> bool {
        let ok = sessions_root().is_ok();
        if !ok {
            eprintln!("no tmpfs $XDG_RUNTIME_DIR: session tests skipped");
        }
        ok
    }

    fn locked_folder(t: &TempDir) -> PathBuf {
        let d = t.path().join("Private");
        fs::create_dir(&d).unwrap();
        fs::write(d.join("diary.txt"), "day one").unwrap();
        let (c, p) = ctl_parts();
        lock_with(&d, &Pin::new("482915").unwrap(), None, true, FAST, &Ctl { cancel: &c, progress: &p }).unwrap()
    }

    #[test]
    fn changes_are_sealed_back_and_ram_is_wiped() {
        if !ram() {
            return;
        }
        let t = TempDir::new("session-edit");
        let locked = locked_folder(&t);
        let (c, p) = ctl_parts();
        let ctl = Ctl { cancel: &c, progress: &p };
        let s = Session::open(&locked, &Pin::new("482915").unwrap(), None, &ctl).unwrap();
        let item = s.item().unwrap();
        assert!(crate::sys::is_ram_fs(&item), "decrypted into RAM");
        assert!(is_session_path(&item));
        assert_eq!(item.file_name().unwrap(), "Private");
        assert!(locked.exists(), "the locked file stays while open");
        fs::write(item.join("diary.txt"), "day two").unwrap();
        fs::write(item.join("new.txt"), "added").unwrap();
        let root = s.root().to_path_buf();
        s.close(&ctl).unwrap();
        assert!(!root.exists(), "wiped from memory");

        let back = unlock(&locked, &Pin::new("482915").unwrap(), None, &ctl).unwrap();
        assert_eq!(fs::read_to_string(back.join("diary.txt")).unwrap(), "day two");
        assert_eq!(fs::read_to_string(back.join("new.txt")).unwrap(), "added");
    }

    #[test]
    fn unchanged_items_are_not_rewritten() {
        if !ram() {
            return;
        }
        let t = TempDir::new("session-same");
        let locked = locked_folder(&t);
        let before = fs::read(&locked).unwrap();
        let (c, p) = ctl_parts();
        let ctl = Ctl { cancel: &c, progress: &p };
        let s = Session::open(&locked, &Pin::new("482915").unwrap(), None, &ctl).unwrap();
        s.close(&ctl).unwrap();
        assert_eq!(fs::read(&locked).unwrap(), before);
    }

    #[test]
    fn wrong_pin_opens_nothing() {
        if !ram() {
            return;
        }
        let t = TempDir::new("session-wrong");
        let locked = locked_folder(&t);
        let (c, p) = ctl_parts();
        let ctl = Ctl { cancel: &c, progress: &p };
        let err = Session::open(&locked, &Pin::new("111112").unwrap(), None, &ctl).unwrap_err();
        assert!(matches!(err, VaultError::WrongPin));
    }

    #[test]
    fn a_session_left_open_is_picked_up_again() {
        if !ram() {
            return;
        }
        let t = TempDir::new("session-resume");
        let locked = locked_folder(&t);
        let (c, p) = ctl_parts();
        let ctl = Ctl { cancel: &c, progress: &p };
        let s = Session::open(&locked, &Pin::new("482915").unwrap(), None, &ctl).unwrap();
        fs::write(s.item().unwrap().join("diary.txt"), "written before a crash").unwrap();
        drop(s); // as if Ferrox had ended without locking

        // Opening again needs the PIN, and finds the changes.
        assert!(Session::open(&locked, &Pin::new("111112").unwrap(), None, &ctl).is_err());
        let s = Session::open(&locked, &Pin::new("482915").unwrap(), None, &ctl).unwrap();
        assert_eq!(fs::read_to_string(s.item().unwrap().join("diary.txt")).unwrap(), "written before a crash");
        s.close(&ctl).unwrap();
        let back = unlock(&locked, &Pin::new("482915").unwrap(), None, &ctl).unwrap();
        assert_eq!(fs::read_to_string(back.join("diary.txt")).unwrap(), "written before a crash");
    }

    #[test]
    fn files_open_in_other_programs_count_as_in_use() {
        if !ram() {
            return;
        }
        let t = TempDir::new("session-busy");
        let f = t.path().join("notes.txt");
        fs::write(&f, "x").unwrap();
        let (c, p) = ctl_parts();
        let ctl = Ctl { cancel: &c, progress: &p };
        let locked = lock_with(&f, &Pin::new("482915").unwrap(), None, true, FAST, &ctl).unwrap();
        let s = Session::open(&locked, &Pin::new("482915").unwrap(), None, &ctl).unwrap();
        let roots = [s.root().to_path_buf()];
        assert_eq!(in_use(&roots), [false]);
        let mut child = std::process::Command::new("tail").arg("-f").arg(s.item().unwrap()).spawn().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(200));
        assert_eq!(in_use(&roots), [true]);
        child.kill().unwrap();
        child.wait().unwrap();
        s.close(&ctl).unwrap();
    }
}

#[cfg(test)]
mod cost {
    /// `cargo test --release -p ferrox-fs kdf_cost -- --ignored --nocapture`: how long one guess takes.
    #[test]
    #[ignore]
    fn kdf_cost() {
        let header = super::Header::new(super::KdfParams::DEFAULT, None).unwrap();
        let pin = ferrox_core::pin::Pin::new("482915").unwrap();
        let start = std::time::Instant::now();
        super::derive(&pin, &header, None).unwrap();
        println!("one Argon2id guess: {:?}", start.elapsed());
    }
}
