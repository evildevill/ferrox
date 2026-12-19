//! Video and audio in Quick Look.
//!
//! Pictures come from an `ffmpeg` decoding at the size they are shown (never larger than the file
//! is), on a thread of their own; sound comes from `ffplay` with no window. The picture follows the
//! sound's clock, so the two stay together. Pausing stops both programs, and nothing is decoded or
//! repainted that is not shown: a paused or finished player costs nothing.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use crossbeam_channel::Receiver;
use eframe::egui::{self, Color32, ColorImage, CornerRadius, Pos2, Rect, Sense, Stroke, TextureHandle, TextureOptions, pos2, vec2};
use ferrox_fs::media::{self, Decoder, MediaInfo, Sound};

use super::icons::{self, Glyph};
use super::theme::{self, Palette};

/// Bars in an audio file's waveform.
const BARS: usize = 120;
/// Decoded pictures are at most this wide; more costs time and memory and shows nothing more.
const MAX_DECODE_W: u32 = 1920;
/// Controls over a playing video hide after the pointer rests this long.
const CONTROLS_LINGER: Duration = Duration::from_millis(2200);
/// What J and L skip, in seconds.
pub const SEEK_STEP: f64 = 10.0;

pub struct Player {
    path: PathBuf,
    info: MediaInfo,
    cover: Option<TextureHandle>,
    waveform: Option<Vec<f32>>,
    waveform_rx: Option<Receiver<Option<Vec<f32>>>>,
    picture: Option<TextureHandle>,
    decoder: Option<Decoder<ColorImage>>,
    /// The decoder has made its last picture; the sound player has quit.
    sound_done: bool,
    decoded_all: bool,
    /// The next picture, decoded early, and its number.
    next: Option<(u64, ColorImage)>,
    sound: Option<Sound>,
    playing: bool,
    /// Since when we wait for the first sound or picture before the clock runs.
    starting: Option<Instant>,
    /// The clock: `base` seconds at `since`.
    base: f64,
    since: Instant,
    ended: bool,
    autoplay: bool,
    decode_size: (u32, u32),
    last_motion: Instant,
    /// Where the pointer drags the playhead, while it does.
    scrub: Option<f64>,
}

impl Player {
    pub fn new(ctx: &egui::Context, path: PathBuf, info: MediaInfo, cover: Option<ColorImage>) -> Self {
        let cover = cover.map(|c| ctx.load_texture("ql-cover", c, TextureOptions::LINEAR));
        // A waveform takes a moment to work out; it fades in when ready.
        let waveform_rx = (info.video.is_none() && info.audio).then(|| {
            let (p, d) = (path.clone(), info.duration);
            crate::worker::spawn(ctx, move || media::waveform(&p, d, BARS))
        });
        Player {
            path,
            info,
            cover,
            waveform: None,
            waveform_rx,
            picture: None,
            decoder: None,
            decoded_all: false,
            sound_done: false,
            next: None,
            sound: None,
            playing: false,
            starting: None,
            base: 0.0,
            since: Instant::now(),
            ended: false,
            autoplay: true,
            decode_size: (0, 0),
            last_motion: Instant::now(),
            scrub: None,
        }
    }

    pub fn info(&self) -> &MediaInfo {
        &self.info
    }

    fn duration(&self) -> f64 {
        self.info.duration.max(0.0)
    }

    /// Where playback is, in seconds.
    pub fn position(&self) -> f64 {
        let t = if self.playing && self.starting.is_none() { self.base + self.since.elapsed().as_secs_f64() } else { self.base };
        if self.duration() > 0.0 { t.min(self.duration()) } else { t }
    }

    pub fn toggle(&mut self, ctx: &egui::Context) {
        if self.playing { self.pause() } else { self.play(ctx) }
    }

    pub fn play(&mut self, ctx: &egui::Context) {
        self.autoplay = false;
        if self.ended || self.base >= self.duration() - 0.1 {
            self.base = 0.0;
        }
        self.ended = false;
        self.playing = true;
        self.start_streams(ctx);
    }

    pub fn pause(&mut self) {
        self.base = self.position();
        self.playing = false;
        self.starting = None;
        self.stop_streams();
    }

    pub fn seek(&mut self, ctx: &egui::Context, t: f64) {
        let t = t.clamp(0.0, (self.duration() - 0.05).max(0.0));
        self.base = t;
        self.ended = false;
        self.stop_streams();
        if self.playing {
            self.start_streams(ctx);
        } else if self.info.video.is_some() {
            // Paused: show the picture at the new place.
            self.decoder = self.spawn_decoder(ctx, Some(1));
        }
    }

    pub fn seek_by(&mut self, ctx: &egui::Context, d: f64) {
        let t = self.position() + d;
        self.seek(ctx, t);
    }

    pub fn toggle_mute(&mut self, ctx: &egui::Context) {
        let muted = !muted(ctx);
        ctx.data_mut(|d| d.insert_temp(mute_id(), muted));
        if self.playing {
            self.base = self.position();
            self.since = Instant::now();
            self.sound = None;
            if !muted && self.info.audio {
                self.sound = Sound::spawn(&self.path, self.base, 100);
                self.starting = self.sound.as_ref().map(|_| Instant::now());
            }
        }
    }

    fn start_streams(&mut self, ctx: &egui::Context) {
        self.stop_streams();
        if self.info.video.is_some() {
            self.decoder = self.spawn_decoder(ctx, None);
        }
        if self.info.audio && !muted(ctx) {
            self.sound = Sound::spawn(&self.path, self.base, 100);
        }
        self.starting = Some(Instant::now());
        self.since = Instant::now();
    }

    fn stop_streams(&mut self) {
        self.decoder = None;
        self.decoded_all = false;
        self.sound_done = false;
        self.sound = None;
        self.next = None;
    }

    fn spawn_decoder(&self, ctx: &egui::Context, limit: Option<u32>) -> Option<Decoder<ColorImage>> {
        let v = self.info.video.as_ref()?;
        let c = ctx.clone();
        Decoder::spawn(
            &self.path,
            self.base,
            self.decode_size,
            v.fps,
            limit,
            |rgba, w, h| ColorImage::from_rgba_premultiplied([w as usize, h as usize], &rgba),
            move || c.request_repaint(),
        )
    }

    /// Advances playback: takes the pictures that are due, follows the sound's clock, notices the
    /// end, and asks for the next repaint only when something will change.
    fn tick(&mut self, ctx: &egui::Context) {
        if let Some(rx) = &self.waveform_rx
            && let Ok(w) = rx.try_recv()
        {
            self.waveform = w;
            self.waveform_rx = None;
        }
        if !self.playing {
            // A paused seek's single picture.
            if let Some(d) = &self.decoder
                && let Ok((_, img)) = d.frames.try_recv()
            {
                self.show_picture(ctx, img);
                self.decoder = None;
            }
            return;
        }
        let now = Instant::now();
        // Follow the sound: it is the clock everything keeps to.
        if let Some(s) = &mut self.sound {
            if let Some(t) = s.position() {
                if self.starting.take().is_some() || (t - self.position()).abs() > 0.04 {
                    self.base = t;
                    self.since = now;
                }
            } else if s.finished() {
                // ffplay quits at the end of the sound: that is the end, unless pictures go on.
                self.sound = None;
                self.sound_done = true;
            }
        }
        let mut latest = None;
        let mut wait = None;
        if let Some(d) = &self.decoder {
            loop {
                let got = match self.next.take() {
                    Some(f) => Some(f),
                    None => match d.frames.try_recv() {
                        Ok(f) => Some(f),
                        Err(crossbeam_channel::TryRecvError::Disconnected) => {
                            self.decoded_all = true;
                            None
                        }
                        Err(_) => None,
                    },
                };
                let Some((n, img)) = got else { break };
                // Without sound, the clock starts with the first picture.
                if self.starting.is_some() && self.sound.is_none() {
                    self.starting = None;
                    self.base = d.time_of(n);
                    self.since = now;
                }
                let due = d.time_of(n) - self.position();
                if due <= 0.008 || self.starting.is_some() && latest.is_none() {
                    latest = Some(img);
                } else {
                    wait = Some(due);
                    self.next = Some((n, img));
                    break;
                }
            }
        }
        if let Some(img) = latest {
            self.show_picture(ctx, img);
        }
        // Nothing to wait for (no sound, or it failed to start): run the clock now.
        if let Some(since) = self.starting
            && (self.decoder.is_none() && self.sound.is_none() || since.elapsed() > Duration::from_millis(1500))
        {
            self.starting = None;
            self.since = now;
        }
        let pos = self.position();
        // The end: the clock reached the length, or what was playing ran out first (lengths in
        // file headers are not always right).
        let pictures_done = self.info.video.is_some() && self.decoded_all && self.next.is_none();
        let sound_done = self.sound_done && self.info.video.is_none();
        if self.duration() > 0.0 && pos >= self.duration() - 0.02 || pictures_done && self.sound.is_none() || sound_done {
            self.playing = false;
            self.ended = true;
            self.base = self.duration();
            self.stop_streams();
            ctx.request_repaint();
            return;
        }
        let frame = self.info.video.as_ref().map_or(1.0 / 30.0, |v| 1.0 / v.fps);
        let after = wait.unwrap_or(frame).clamp(0.002, frame.max(1.0 / 30.0));
        ctx.request_repaint_after(Duration::from_secs_f64(after));
    }

    fn show_picture(&mut self, ctx: &egui::Context, img: ColorImage) {
        match &mut self.picture {
            // Same size: the texture is updated in place, not made anew.
            Some(t) if t.resolution() == img.resolution() => t.set(img, TextureOptions::LINEAR),
            _ => self.picture = Some(ctx.load_texture("ql-video", img, TextureOptions::LINEAR)),
        }
    }
}

fn mute_id() -> egui::Id {
    egui::Id::unique("ferrox-quick-look-muted")
}

/// Sound is off: chosen in this session, or always while the window is taken for screenshots.
pub fn muted(ctx: &egui::Context) -> bool {
    std::env::var_os("FERROX_SCREENSHOT").is_some() || ctx.data(|d| d.get_temp(mute_id())).unwrap_or(false)
}

/// `75` as `1:15`, `3725` as `1:02:05`.
pub fn clock(t: f64) -> String {
    let s = t.max(0.0) as u64;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

// ── drawing ─────────────────────────────────────────────────────────────────────────────────

pub fn show(ui: &mut egui::Ui, pl: &mut Player) {
    let ctx = ui.ctx().clone();
    pl.tick(&ctx);
    if pl.info.video.is_some() { video(ui, pl) } else { audio(ui, pl) }
}

fn video(ui: &mut egui::Ui, pl: &mut Player) {
    let ctx = ui.ctx().clone();
    let stage = ui.available_rect_before_wrap();
    let resp = ui.allocate_rect(stage, Sense::click());
    let painter = ui.painter_at(stage);
    painter.rect_filled(stage, theme::RADIUS, Color32::BLACK);

    let v = pl.info.video.clone().unwrap_or_default();
    let (w, h) = (v.width.max(1) as f32, v.height.max(1) as f32);
    let scale = (stage.width() / w).min(stage.height() / h);
    let pic = Rect::from_center_size(stage.center(), vec2(w, h) * scale);
    // Decode at the size shown, in pixels: never larger than the file, never past MAX_DECODE_W.
    let ppp = ctx.pixels_per_point();
    let dw = (pic.width() * ppp).min(w).min(MAX_DECODE_W as f32);
    let dh = dw * h / w;
    pl.decode_size = ((dw as u32 / 2 * 2).max(2), (dh as u32 / 2 * 2).max(2));
    if pl.autoplay {
        pl.play(&ctx);
    }
    if let Some(tex) = &pl.picture {
        painter.image(tex.id(), pic, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
    } else if pl.playing {
        ui.put(Rect::from_center_size(stage.center(), vec2(28.0, 28.0)), egui::Spinner::new().color(Color32::from_white_alpha(200)));
    }

    // Controls show while the pointer moves over the video or rests on them, and while paused.
    // The pointer's place is what counts, not which widget is hovered: over the bar's own
    // buttons the video itself is not "hovered", and the bar must not fade out under the pointer.
    let home =
        Rect::from_min_max(pos2(stage.left() + 16.0, stage.bottom() - 16.0 - 46.0), pos2(stage.right() - 16.0, stage.bottom() - 16.0));
    let pointer = ui.input(|i| i.pointer.hover_pos());
    let inside = pointer.is_some_and(|p| stage.contains(p));
    let on_bar = pointer.is_some_and(|p| home.expand(6.0).contains(p));
    if inside && ui.input(|i| i.pointer.delta() != egui::Vec2::ZERO || i.pointer.any_down()) {
        pl.last_motion = Instant::now();
    }
    let lingering = inside && pl.last_motion.elapsed() < CONTROLS_LINGER;
    let show = !pl.playing || lingering || on_bar || pl.scrub.is_some();
    if pl.playing && lingering && !on_bar {
        ctx.request_repaint_after(CONTROLS_LINGER.saturating_sub(pl.last_motion.elapsed()) + Duration::from_millis(20));
    }
    let a = ctx.animate_bool_with_time_and_easing(resp.id.with("controls"), show, 0.25, egui::emath::easing::cubic_out);
    // It rises a little as it fades in.
    let bar = home.translate(vec2(0.0, (1.0 - a) * 10.0));

    // A click on the video, away from the bar, plays or pauses.
    if resp.clicked() && !resp.interact_pointer_pos().is_some_and(|p| home.contains(p)) {
        pl.toggle(&ctx);
    }

    // The big play mark in the middle while paused.
    let paused = ctx.animate_bool_with_time(resp.id.with("paused"), !pl.playing, 0.2);
    if paused > 0.0 {
        let c = stage.center();
        let r = 34.0 * (0.85 + 0.15 * paused);
        painter.circle(
            c,
            r,
            Color32::from_black_alpha((140.0 * paused) as u8),
            Stroke::new(1.0, Color32::from_white_alpha((90.0 * paused) as u8)),
        );
        paint_play(&painter, c, r * 0.9, Color32::from_white_alpha((255.0 * paused) as u8));
    }
    if a <= 0.0 {
        return;
    }
    // Glass bar along the bottom: play, time, scrubber, length, sound.
    let shade = |alpha: f32| Color32::from_black_alpha((alpha * a) as u8);
    painter.rect_filled(bar, CornerRadius::same(12), shade(165.0));
    painter.rect_stroke(
        bar,
        CornerRadius::same(12),
        Stroke::new(1.0, Color32::from_white_alpha((28.0 * a) as u8)),
        egui::StrokeKind::Inside,
    );
    let white = Color32::from_white_alpha((235.0 * a) as u8);
    let dim = Color32::from_white_alpha((170.0 * a) as u8);

    let play_rect = Rect::from_center_size(pos2(bar.left() + 26.0, bar.center().y), vec2(34.0, 34.0));
    let play = ui.interact(play_rect, resp.id.with("play"), Sense::click());
    if play.hovered() {
        painter.circle_filled(play_rect.center(), 17.0, Color32::from_white_alpha((30.0 * a) as u8));
    }
    if pl.playing {
        paint_pause(&painter, play_rect.center(), 15.0, white)
    } else {
        paint_play(&painter, play_rect.center(), 15.0, white)
    }
    if play.clicked() {
        pl.toggle(&ctx);
    }

    let sound_rect = Rect::from_center_size(pos2(bar.right() - 26.0, bar.center().y), vec2(34.0, 34.0));
    sound_button(ui, &painter, pl, sound_rect, resp.id.with("mute"), white, a);

    // Times measured, so a long one (1:02:05) never runs into the scrubber.
    let font = theme::body(12.5);
    let now = painter.layout_no_wrap(clock(pl.scrub.unwrap_or(pl.position())), font.clone(), white);
    let total = painter.layout_no_wrap(clock(pl.duration()), font, dim);
    let now_pos = pos2(play_rect.right() + 8.0, bar.center().y - now.size().y / 2.0);
    let total_pos = pos2(
        if pl.info.audio { sound_rect.left() - 8.0 } else { bar.right() - 16.0 } - total.size().x,
        bar.center().y - total.size().y / 2.0,
    );
    let track = Rect::from_min_max(pos2(now_pos.x + now.size().x + 14.0, bar.top()), pos2(total_pos.x - 14.0, bar.bottom()));
    painter.galley(now_pos, now, white);
    painter.galley(total_pos, total, dim);
    scrubber(ui, &painter, pl, track, resp.id.with("scrub"), a);
}

fn audio(ui: &mut egui::Ui, pl: &mut Player) {
    let ctx = ui.ctx().clone();
    let p = Palette::of(&ctx);
    if pl.autoplay {
        pl.play(&ctx);
    }
    let area = ui.available_rect_before_wrap();
    ui.allocate_rect(area, Sense::hover());
    let painter = ui.painter_at(area);

    let art = 220.0f32.min(area.height() - 40.0).min(area.width() * 0.4).max(80.0);
    let width = (area.width() - 48.0).min(780.0);
    let block = Rect::from_center_size(area.center(), vec2(width, art));
    let cover = Rect::from_min_size(block.min, vec2(art, art));
    let shadow =
        egui::epaint::Shadow { offset: [0, 8], blur: 28, spread: 0, color: Color32::from_black_alpha(if p.dark { 120 } else { 50 }) };
    painter.add(shadow.as_shape(cover, CornerRadius::same(14)));
    match &pl.cover {
        Some(tex) => {
            painter.add(
                egui::epaint::RectShape::filled(cover, CornerRadius::same(14), Color32::WHITE)
                    .with_texture(tex.id(), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0))),
            );
        }
        None => {
            // No album art: the accent, deepening downwards (a small gradient texture, so the
            // corners round like the art's), with a note.
            let tex = placeholder(&ctx, p.accent);
            painter.add(
                egui::epaint::RectShape::filled(cover, CornerRadius::same(14), Color32::WHITE)
                    .with_texture(tex.id(), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0))),
            );
            icons::paint_glyph(
                &painter,
                Rect::from_center_size(cover.center(), vec2(art * 0.36, art * 0.36)),
                Glyph::Music,
                Color32::from_white_alpha(230),
            );
        }
    }

    let col = Rect::from_min_max(pos2(cover.right() + 32.0, block.top()), block.max);
    let name = pl.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let title = pl.info.title.clone().unwrap_or(name);
    let by: Vec<&str> = [pl.info.artist.as_deref(), pl.info.album.as_deref()].into_iter().flatten().collect();
    let mut text = ui.new_child(egui::UiBuilder::new().max_rect(col.shrink2(vec2(0.0, 4.0))));
    text.add(egui::Label::new(egui::RichText::new(title).font(theme::strong(22.0)).color(p.text)).truncate());
    if !by.is_empty() {
        text.add_space(2.0);
        text.add(egui::Label::new(egui::RichText::new(by.join("  ·  ")).size(14.0).color(p.text2)).truncate());
    }

    // The waveform, played part in the accent; or a plain track for long files.
    let wave = Rect::from_min_size(pos2(col.left(), col.center().y - 30.0), vec2(col.width(), 64.0));
    let fraction = if pl.duration() > 0.0 { (pl.scrub.unwrap_or(pl.position()) / pl.duration()) as f32 } else { 0.0 };
    match &pl.waveform {
        Some(levels) if !levels.is_empty() => {
            let fade = ctx.animate_bool_with_time(egui::Id::unique("ql-wave").with(&pl.path), true, 0.35);
            let step = wave.width() / levels.len() as f32;
            for (i, l) in levels.iter().enumerate() {
                let x = wave.left() + step * (i as f32 + 0.5);
                let hgt = (wave.height() * (0.08 + 0.92 * l)).max(3.0);
                let played = (i as f32 + 0.5) / levels.len() as f32 <= fraction;
                let c = if played { p.accent } else { p.text3.gamma_multiply(0.45) };
                let r = Rect::from_center_size(pos2(x, wave.center().y), vec2((step * 0.58).max(1.5), hgt));
                painter.rect_filled(r, CornerRadius::same(2), c.gamma_multiply(fade));
            }
        }
        _ => {
            let track = Rect::from_center_size(wave.center(), vec2(wave.width(), 4.0));
            painter.rect_filled(track, CornerRadius::same(2), p.text3.gamma_multiply(0.35));
            painter.rect_filled(Rect::from_min_size(track.min, vec2(track.width() * fraction, 4.0)), CornerRadius::same(2), p.accent);
        }
    }
    seek_area(ui, &painter, pl, wave, egui::Id::unique("ql-audio-seek"));

    let font = theme::body(12.5);
    painter.text(
        pos2(wave.left(), wave.bottom() + 8.0),
        egui::Align2::LEFT_TOP,
        clock(pl.scrub.unwrap_or(pl.position())),
        font.clone(),
        p.text2,
    );
    painter.text(pos2(wave.right(), wave.bottom() + 8.0), egui::Align2::RIGHT_TOP, clock(pl.duration()), font, p.text3);

    // Play (a filled accent circle) and sound.
    let play_rect = Rect::from_center_size(pos2(col.left() + 24.0, block.bottom() - 26.0), vec2(48.0, 48.0));
    let play = ui.interact(play_rect, egui::Id::unique("ql-audio-play"), Sense::click());
    let grow = ctx.animate_bool_with_time(play.id, play.hovered(), 0.12);
    painter.circle_filled(play_rect.center(), 23.0 + 2.0 * grow, p.accent);
    if pl.playing {
        paint_pause(&painter, play_rect.center(), 17.0, Color32::WHITE)
    } else {
        paint_play(&painter, play_rect.center(), 17.0, Color32::WHITE)
    }
    if play.on_hover_text("Play or pause (K)").clicked() {
        pl.toggle(&ctx);
    }
    let sound_rect = Rect::from_center_size(pos2(play_rect.right() + 30.0, play_rect.center().y), vec2(34.0, 34.0));
    sound_button(ui, &painter, pl, sound_rect, egui::Id::unique("ql-audio-mute"), p.text2, 1.0);
}

/// A vertical gradient from `accent` to a deep shade of it, made once per accent.
fn placeholder(ctx: &egui::Context, accent: Color32) -> TextureHandle {
    let id = egui::Id::unique("ql-cover-placeholder").with(accent.to_array());
    if let Some(t) = ctx.data(|d| d.get_temp::<TextureHandle>(id)) {
        return t;
    }
    let deep = |c: u8, k: f32| (c as f32 * k) as u8;
    let n = 64;
    let pixels = (0..n)
        .map(|y| {
            let t = y as f32 / (n - 1) as f32;
            let lerp = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t) as u8;
            let (r, g, b) = (accent.r(), accent.g(), accent.b());
            Color32::from_rgb(lerp(r, deep(r, 0.5)), lerp(g, deep(g, 0.42)), lerp(b, deep(b, 0.55)))
        })
        .collect();
    let tex = ctx.load_texture("ql-cover-placeholder", ColorImage::new([1, n], pixels), TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(id, tex.clone()));
    tex
}

/// The thin scrubber of the video bar.
fn scrubber(ui: &egui::Ui, painter: &egui::Painter, pl: &mut Player, track: Rect, id: egui::Id, a: f32) {
    let ctx = ui.ctx().clone();
    let p = Palette::of(&ctx);
    let line = Rect::from_center_size(track.center(), vec2(track.width(), 4.0));
    let fraction = if pl.duration() > 0.0 { (pl.scrub.unwrap_or(pl.position()) / pl.duration()) as f32 } else { 0.0 };
    let resp = seek_area(ui, painter, pl, track, id);
    let hot = ctx.animate_bool_with_time(id.with("hot"), resp.hovered() || pl.scrub.is_some(), 0.15);
    let line = line.expand2(vec2(0.0, hot));
    painter.rect_filled(line, CornerRadius::same(3), Color32::from_white_alpha((60.0 * a) as u8));
    let done = Rect::from_min_size(line.min, vec2(line.width() * fraction, line.height()));
    painter.rect_filled(done, CornerRadius::same(3), p.accent.gamma_multiply(a));
    painter.circle_filled(pos2(done.right(), line.center().y), 4.0 + 3.0 * hot, Color32::from_white_alpha((255.0 * a) as u8));
}

/// Click or drag across `rect` to move the playhead; hovering shows the time under the pointer.
fn seek_area(ui: &egui::Ui, painter: &egui::Painter, pl: &mut Player, rect: Rect, id: egui::Id) -> egui::Response {
    let ctx = ui.ctx().clone();
    let resp = ui.interact(rect, id, Sense::click_and_drag()).on_hover_cursor(egui::CursorIcon::PointingHand);
    let length = pl.duration();
    let at = |x: f32| ((x - rect.left()) / rect.width()).clamp(0.0, 1.0) as f64 * length;
    if let Some(p) = resp.interact_pointer_pos() {
        if resp.dragged() {
            pl.scrub = Some(at(p.x));
        }
        if resp.drag_stopped() || resp.clicked() {
            pl.scrub = None;
            pl.seek(&ctx, at(p.x));
        }
    }
    if let Some(p) = resp.hover_pos().or(resp.interact_pointer_pos()) {
        let label = painter.layout_no_wrap(clock(at(p.x)), theme::body(11.5), Color32::WHITE);
        let tip = Rect::from_center_size(
            pos2(p.x.clamp(rect.left() + 20.0, rect.right() - 20.0), rect.top() - 16.0),
            label.size() + vec2(12.0, 6.0),
        );
        painter.rect_filled(tip, CornerRadius::same(5), Color32::from_black_alpha(200));
        painter.galley(tip.center() - label.size() / 2.0, label, Color32::WHITE);
    }
    resp
}

/// The speaker: sound on or off. Off for good when `ffplay` is missing.
fn sound_button(ui: &egui::Ui, painter: &egui::Painter, pl: &mut Player, rect: Rect, id: egui::Id, ink: Color32, a: f32) {
    let ctx = ui.ctx().clone();
    if !pl.info.audio {
        return;
    }
    let can = media::tools().ffplay;
    let resp = ui.interact(rect, id, if can { Sense::click() } else { Sense::hover() });
    if resp.hovered() && can {
        painter.circle_filled(rect.center(), 16.0, ink.gamma_multiply(0.14 * a));
    }
    let off = muted(&ctx) || !can;
    icons::paint_glyph(
        painter,
        Rect::from_center_size(rect.center(), vec2(18.0, 18.0)),
        if off { Glyph::Muted } else { Glyph::Volume },
        ink,
    );
    let tip = if can { if off { "Sound on (M)" } else { "Sound off (M)" } } else { "Install FFmpeg (ffplay) to hear sound" };
    if resp.on_hover_text(tip).clicked() {
        pl.toggle_mute(&ctx);
    }
}

/// A play triangle centred at `c`, about `size` tall, with softly rounded corners.
fn paint_play(painter: &egui::Painter, c: Pos2, size: f32, color: Color32) {
    let h = size * 0.5;
    let pts = vec![c + vec2(-h * 0.62, -h), c + vec2(h * 0.95, 0.0), c + vec2(-h * 0.62, h)];
    painter.add(egui::Shape::convex_polygon(pts.clone(), color, Stroke::NONE));
    painter.add(egui::Shape::closed_line(pts, Stroke::new(size * 0.09, color)));
}

/// Two rounded pause bars centred at `c`, `size` tall.
fn paint_pause(painter: &egui::Painter, c: Pos2, size: f32, color: Color32) {
    let (w, h) = (size * 0.26, size * 0.9);
    for dx in [-size * 0.22, size * 0.22] {
        painter.rect_filled(Rect::from_center_size(c + vec2(dx, 0.0), vec2(w, h)), CornerRadius::same((w * 0.4) as u8), color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_read_like_a_player() {
        assert_eq!(clock(0.0), "0:00");
        assert_eq!(clock(75.4), "1:15");
        assert_eq!(clock(3725.0), "1:02:05");
        assert_eq!(clock(-3.0), "0:00");
    }
}
