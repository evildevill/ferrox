//! Video and audio for Quick Look, through FFmpeg's programs: `ffprobe` describes a file, `ffmpeg`
//! decodes pictures (to raw RGBA on a pipe) and sound levels, and `ffplay` plays the sound with no
//! window. Nothing here links FFmpeg; when the programs are missing, Quick Look shows a picture.
//!
//! Files are passed as `file:/absolute/path` with only the `file` protocol allowed, so neither a
//! name like `http:x.mp4` nor a playlist inside a file can make FFmpeg reach the network.

use std::ffi::OsString;
use std::io::{BufRead, BufReader, Read};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, bounded};
use image::RgbaImage;

/// Longest a description, cover or waveform may take.
const TIMEOUT: Duration = Duration::from_secs(12);
/// Waveforms are drawn only for sound shorter than this: decoding all of it takes a while.
const WAVEFORM_MAX_SECS: f64 = 30.0 * 60.0;
const WAVEFORM_RATE: u32 = 2000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tools {
    pub ffmpeg: bool,
    pub ffprobe: bool,
    pub ffplay: bool,
}

/// Which of FFmpeg's programs are installed (looked up once).
pub fn tools() -> Tools {
    static T: OnceLock<Tools> = OnceLock::new();
    *T.get_or_init(|| Tools { ffmpeg: crate::on_path("ffmpeg"), ffprobe: crate::on_path("ffprobe"), ffplay: crate::on_path("ffplay") })
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct VideoStream {
    /// As shown: a phone video filmed upright is taller than wide.
    pub width: u32,
    pub height: u32,
    pub fps: f64,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct MediaInfo {
    pub duration: f64,
    /// A moving picture; album art is `cover` instead.
    pub video: Option<VideoStream>,
    pub audio: bool,
    pub cover: bool,
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
}

/// `file:` and the absolute path, as FFmpeg's programs take it.
fn input(path: &Path) -> OsString {
    let abs = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let mut s = OsString::from("file:");
    s.push(abs.as_os_str());
    s
}

/// Options every FFmpeg program gets: quiet, and local files only.
fn base(program: &str) -> Command {
    let mut cmd = Command::new(program);
    cmd.args(["-hide_banner", "-loglevel", "error", "-protocol_whitelist", "file"]);
    cmd
}

pub fn probe(path: &Path) -> Option<MediaInfo> {
    if !tools().ffprobe {
        return None;
    }
    let mut cmd = base("ffprobe");
    cmd.args([
        "-show_entries",
        "format=duration:format_tags=title,artist,album:stream=codec_type,width,height,avg_frame_rate:stream_disposition=attached_pic:stream_side_data=rotation",
        "-of",
        "default",
    ])
    .arg(input(path));
    let out = capture(&mut cmd, 1 << 20)?;
    parse_probe(&String::from_utf8_lossy(&out))
}

fn parse_probe(text: &str) -> Option<MediaInfo> {
    let mut info = MediaInfo::default();
    // One [STREAM] block at a time.
    let (mut kind, mut w, mut h, mut fps, mut pic, mut rot) = (String::new(), 0u32, 0u32, 0.0f64, false, 0i32);
    let finish = |info: &mut MediaInfo, kind: &str, w: u32, h: u32, fps: f64, pic: bool, rot: i32| match kind {
        "video" if pic => info.cover = true,
        "video" if info.video.is_none() && w > 0 && h > 0 => {
            let (w, h) = if rot.rem_euclid(180) == 90 { (h, w) } else { (w, h) };
            info.video = Some(VideoStream { width: w, height: h, fps: if fps > 0.0 { fps.min(120.0) } else { 25.0 } })
        }
        "audio" => info.audio = true,
        _ => {}
    };
    let mut seen = false;
    for line in text.lines().map(str::trim) {
        match line {
            "[STREAM]" => {
                seen = true;
                (kind, w, h, fps, pic, rot) = (String::new(), 0, 0, 0.0, false, 0);
                continue;
            }
            "[/STREAM]" => {
                finish(&mut info, &kind, w, h, fps, pic, rot);
                continue;
            }
            _ => {}
        }
        let Some((k, v)) = line.split_once('=') else { continue };
        match k {
            "codec_type" => kind = v.to_string(),
            "width" => w = v.parse().unwrap_or(0),
            "height" => h = v.parse().unwrap_or(0),
            "avg_frame_rate" => fps = rate(v),
            "DISPOSITION:attached_pic" => pic = v == "1",
            "rotation" => rot = v.parse::<f64>().map(|r| r.round() as i32).unwrap_or(0),
            "duration" => info.duration = v.parse().unwrap_or(0.0),
            "TAG:title" if !v.is_empty() => info.title = Some(v.to_string()),
            "TAG:artist" if !v.is_empty() => info.artist = Some(v.to_string()),
            "TAG:album" if !v.is_empty() => info.album = Some(v.to_string()),
            _ => {}
        }
    }
    (seen && (info.video.is_some() || info.audio)).then_some(info)
}

/// `30000/1001` as a number.
fn rate(v: &str) -> f64 {
    match v.split_once('/') {
        Some((n, d)) => {
            let (n, d) = (n.parse::<f64>().unwrap_or(0.0), d.parse::<f64>().unwrap_or(0.0));
            if d > 0.0 { n / d } else { 0.0 }
        }
        None => v.parse().unwrap_or(0.0),
    }
}

/// The album art (or first picture) of a file, at most `max_side` pixels on a side.
pub fn cover(path: &Path, max_side: u32) -> Option<RgbaImage> {
    if !tools().ffmpeg {
        return None;
    }
    let mut cmd = base("ffmpeg");
    cmd.arg("-nostdin").arg("-i").arg(input(path)).args(["-map", "0:v:0", "-frames:v", "1", "-f", "image2pipe", "-c:v", "png", "pipe:1"]);
    let png = capture(&mut cmd, 64 << 20)?;
    crate::preview::decode_image(&png, max_side)
}

/// How loud the sound is across the file, as `bars` levels from 0 to 1; `None` for long files.
pub fn waveform(path: &Path, duration: f64, bars: usize) -> Option<Vec<f32>> {
    if !tools().ffmpeg || duration <= 0.0 || duration > WAVEFORM_MAX_SECS || bars == 0 {
        return None;
    }
    let mut cmd = base("ffmpeg");
    let rate = WAVEFORM_RATE.to_string();
    cmd.arg("-nostdin").arg("-i").arg(input(path)).args(["-map", "0:a:0", "-ac", "1", "-ar", &rate, "-f", "s16le", "pipe:1"]);
    let cap = (WAVEFORM_MAX_SECS as usize + 60) * WAVEFORM_RATE as usize * 2;
    let pcm = capture(&mut cmd, cap)?;
    let samples: Vec<f32> = pcm.as_chunks::<2>().0.iter().map(|b| i16::from_le_bytes(*b) as f32 / 32768.0).collect();
    Some(levels(&samples, bars))
}

/// Loudness (RMS) of `bars` equal slices, scaled so the loudest is 1 and quiet parts stay visible.
pub fn levels(samples: &[f32], bars: usize) -> Vec<f32> {
    if samples.is_empty() {
        return vec![0.0; bars];
    }
    let rms: Vec<f32> = (0..bars)
        .map(|i| {
            let (a, b) = (i * samples.len() / bars, ((i + 1) * samples.len() / bars).max(i * samples.len() / bars + 1));
            let s = &samples[a..b.min(samples.len())];
            (s.iter().map(|x| x * x).sum::<f32>() / s.len().max(1) as f32).sqrt()
        })
        .collect();
    let max = rms.iter().cloned().fold(0.0f32, f32::max);
    if max <= 0.0 {
        return vec![0.0; bars];
    }
    rms.iter().map(|r| (r / max).powf(0.7)).collect()
}

/// Runs a command, returning what it printed (at most `cap` bytes) if it succeeded within `limit`.
pub(crate) fn capture_for(cmd: &mut Command, cap: usize, limit: Duration) -> Option<Vec<u8>> {
    let mut child = cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let mut stdout = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = (&mut stdout).take(cap as u64).read_to_end(&mut buf);
        buf
    });
    let start = Instant::now();
    let ok = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.success(),
            Ok(None) if start.elapsed() < limit => std::thread::sleep(Duration::from_millis(10)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break false;
            }
        }
    };
    let out = reader.join().ok()?;
    (ok && !out.is_empty()).then_some(out)
}

fn capture(cmd: &mut Command, cap: usize) -> Option<Vec<u8>> {
    capture_for(cmd, cap, TIMEOUT)
}

/// Kills and reaps a child, whatever state it is in.
fn stop(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}

// ── playing ─────────────────────────────────────────────────────────────────────────────────

/// Pictures of a video, decoded by `ffmpeg` at the size they are shown, from `start` seconds on.
/// Frame `n` is due at `start + n / fps`. Dropping it stops the decoding.
pub struct Decoder<T> {
    child: Child,
    pub frames: Receiver<(u64, T)>,
    pub start: f64,
    pub fps: f64,
}

impl<T: Send + 'static> Decoder<T> {
    /// `convert` turns each frame's RGBA bytes into what the caller draws, on the decoding
    /// thread; `wake` is called after each frame. At most `limit` frames are made (`None`: all).
    /// Start it from the UI thread: the decoder dies with the thread that started it.
    pub fn spawn(
        path: &Path,
        start: f64,
        (width, height): (u32, u32),
        fps: f64,
        limit: Option<u32>,
        convert: impl Fn(Vec<u8>, u32, u32) -> T + Send + 'static,
        wake: impl Fn() + Send + 'static,
    ) -> Option<Self> {
        if !tools().ffmpeg || width == 0 || height == 0 {
            return None;
        }
        let mut cmd = base("ffmpeg");
        cmd.arg("-nostdin");
        if start > 0.0 {
            cmd.args(["-ss", &format!("{start:.3}")]);
        }
        cmd.arg("-i").arg(input(path)).args(["-map", "0:v:0", "-an", "-sn"]);
        cmd.args(["-vf", &format!("scale={width}:{height}:flags=bilinear")]);
        cmd.args(["-r", &format!("{fps:.3}")]);
        if let Some(n) = limit {
            cmd.args(["-frames:v", &n.to_string()]);
        }
        cmd.args(["-f", "rawvideo", "-pix_fmt", "rgba", "pipe:1"]);
        crate::die_with_parent(&mut cmd);
        let mut child = cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
        let mut out = child.stdout.take()?;
        // A few frames ahead: enough to ride out a slow one, little enough to keep memory small.
        let (tx, rx) = bounded(3);
        let size = width as usize * height as usize * 4;
        std::thread::spawn(move || {
            for n in 0u64.. {
                let mut buf = vec![0u8; size];
                if out.read_exact(&mut buf).is_err() || tx.send((n, convert(buf, width, height))).is_err() {
                    break;
                }
                wake();
            }
            wake();
        });
        Some(Decoder { child, frames: rx, start, fps })
    }

    /// When frame `n` is due, in seconds from the start of the file.
    pub fn time_of(&self, n: u64) -> f64 {
        self.start + n as f64 / self.fps
    }
}

impl<T> Drop for Decoder<T> {
    fn drop(&mut self) {
        stop(&mut self.child);
    }
}

/// A file's sound, played by `ffplay` with no window from `start` seconds on. It reports where it
/// is, so pictures can follow the sound. Dropping it stops the sound.
pub struct Sound {
    child: Child,
    clock: Arc<Mutex<Option<(f64, Instant)>>>,
}

impl Sound {
    /// Start it from the UI thread: the player dies with the thread that started it.
    pub fn spawn(path: &Path, start: f64, volume: u8) -> Option<Self> {
        if !tools().ffplay {
            return None;
        }
        let mut cmd = base("ffplay");
        cmd.args(["-nodisp", "-autoexit", "-vn", "-sn", "-stats", "-volume", &volume.min(100).to_string()]);
        if start > 0.0 {
            cmd.args(["-ss", &format!("{start:.3}")]);
        }
        cmd.arg(input(path));
        crate::die_with_parent(&mut cmd);
        let mut child = cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped()).spawn().ok()?;
        let err = child.stderr.take()?;
        let clock = Arc::new(Mutex::new(None));
        let shared = clock.clone();
        // ffplay rewrites one status line (`  3.10 M-A: ...`) with `\r` as it plays.
        std::thread::spawn(move || {
            let mut r = BufReader::new(err);
            let mut line = Vec::new();
            while r.read_until(b'\r', &mut line).is_ok_and(|n| n > 0) {
                let text = String::from_utf8_lossy(&line);
                if let Some(t) = text.split_whitespace().next().and_then(|w| w.parse::<f64>().ok()).filter(|t| t.is_finite()) {
                    *shared.lock().unwrap_or_else(|e| e.into_inner()) = Some((t, Instant::now()));
                }
                line.clear();
            }
        });
        Some(Sound { child, clock })
    }

    /// Where the sound is now, once it has started.
    pub fn position(&self) -> Option<f64> {
        let (t, at) = (*self.clock.lock().unwrap_or_else(|e| e.into_inner()))?;
        // The line comes every few hundredths of a second; between lines, time runs on.
        let since = at.elapsed().as_secs_f64();
        (since < 0.5).then_some(t + since)
    }

    pub fn finished(&mut self) -> bool {
        !matches!(self.child.try_wait(), Ok(None))
    }
}

impl Drop for Sound {
    fn drop(&mut self) {
        stop(&mut self.child);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn probe_output_is_read() {
        let text = "[STREAM]\ncodec_type=video\nwidth=1920\nheight=1080\navg_frame_rate=30000/1001\nDISPOSITION:attached_pic=0\n[SIDE_DATA]\nrotation=-90\n[/SIDE_DATA]\n[/STREAM]\n\
                    [STREAM]\ncodec_type=audio\nwidth=N/A\navg_frame_rate=0/0\nDISPOSITION:attached_pic=0\n[/STREAM]\n\
                    [FORMAT]\nduration=12.500000\nTAG:title=Clip\n[/FORMAT]\n";
        let i = parse_probe(text).unwrap();
        assert_eq!(i.video, Some(VideoStream { width: 1080, height: 1920, fps: 30000.0 / 1001.0 }));
        assert!(i.audio && !i.cover);
        assert_eq!(i.duration, 12.5);
        assert_eq!(i.title.as_deref(), Some("Clip"));

        let song = "[STREAM]\ncodec_type=audio\n[/STREAM]\n[STREAM]\ncodec_type=video\nwidth=600\nheight=600\nDISPOSITION:attached_pic=1\n[/STREAM]\n[FORMAT]\nduration=200\nTAG:artist=A\n[/FORMAT]\n";
        let i = parse_probe(song).unwrap();
        assert!(i.audio && i.cover && i.video.is_none());
        assert_eq!(i.artist.as_deref(), Some("A"));
        assert!(parse_probe("").is_none());
    }

    #[test]
    fn levels_scale_to_the_loudest() {
        let mut s = vec![0.5f32; 100];
        s.extend(vec![0.1f32; 100]);
        let l = levels(&s, 2);
        assert_eq!(l[0], 1.0);
        assert!(l[1] > 0.2 && l[1] < 1.0);
        assert_eq!(levels(&[], 3), vec![0.0; 3]);
    }

    #[test]
    fn names_become_local_inputs() {
        let i = input(Path::new("/m/http:evil.mp4"));
        assert_eq!(i, OsString::from("file:/m/http:evil.mp4"));
    }
}
