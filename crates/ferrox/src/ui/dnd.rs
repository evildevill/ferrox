//! Dragging files inside the window: what a drop would do, the card that follows the pointer,
//! places that light up when files are held over them, and folders (and tabs) that open when
//! the files are held there a moment, so they can go deeper than the view shows.
//!
//! What a drop does is decided the way other file managers decide it: onto the same disk the
//! files move, onto another disk they are copied; `Ctrl` copies and `Shift` moves either way. A
//! folder never goes into itself, and moving files to where they already are does nothing.

use std::cell::RefCell;
use std::collections::HashMap;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui::{self, Color32, CornerRadius, CursorIcon, Rect, Stroke, StrokeKind, pos2, vec2};
use ferrox_core::{Entry, format};
use ferrox_fs::jobs::{JobSpec, TransferMode};

use super::DragPaths;
use super::icons;
use super::theme::{self, Palette};
use crate::app::Cmd;

/// Holding dragged files over a folder this long opens it.
pub const SPRING: Duration = Duration::from_millis(1100);
/// Holding them over a tab this long switches to it.
pub const SPRING_TAB: Duration = Duration::from_millis(550);
/// How long the drag card takes to appear.
const APPEAR: f32 = 0.14;

/// What is being dragged, for the card: the first few items, how many in all, and the first one's
/// thumbnail if it has one.
#[derive(Clone)]
struct Look {
    entries: Vec<Entry>,
    count: usize,
    thumb: Option<egui::TextureHandle>,
    since: Instant,
}

/// What the place under the pointer would do with a drop, set by that place this frame.
#[derive(Clone)]
struct Hint {
    text: String,
    ok: bool,
    copy: bool,
    pass: u64,
}

/// The place files have been held over, and since when.
#[derive(Clone, Copy)]
struct Spring {
    id: egui::Id,
    since: Instant,
    pass: u64,
    fired: bool,
}

fn look_id() -> egui::Id {
    egui::Id::unique("ferrox-drag-look")
}
fn hint_id() -> egui::Id {
    egui::Id::unique("ferrox-drag-hint")
}
fn spring_id() -> egui::Id {
    egui::Id::unique("ferrox-drag-spring")
}

/// The files being dragged, if any.
pub fn payload(ctx: &egui::Context) -> Option<Arc<DragPaths>> {
    egui::DragAndDrop::payload::<DragPaths>(ctx)
}

/// A drag of these items starts (the first few are enough: the card shows three at most).
pub fn begin(ctx: &egui::Context, entries: Vec<Entry>, count: usize, thumb: Option<egui::TextureHandle>) {
    DISKS.with(|d| d.borrow_mut().clear());
    ctx.data_mut(|d| d.insert_temp(look_id(), Some(Look { entries, count, thumb, since: Instant::now() })));
}

thread_local! {
    /// Which disk each folder is on, for the drag under way (a `stat` per place, not per frame).
    static DISKS: RefCell<HashMap<PathBuf, Option<u64>>> = RefCell::new(HashMap::new());
}

fn disk(path: &Path) -> Option<u64> {
    DISKS.with(|d| *d.borrow_mut().entry(path.to_path_buf()).or_insert_with(|| std::fs::metadata(path).ok().map(|m| m.dev())))
}

/// What dropping `sources` on the folder `dest` would do, or why it would do nothing (an empty
/// reason: nothing worth saying, as for files dropped back where they are).
pub fn mode(ctx: &egui::Context, sources: &[PathBuf], dest: &Path) -> Result<TransferMode, &'static str> {
    let first = sources.first().ok_or("")?;
    if sources.iter().any(|s| s == dest) {
        return Err("Can't drop a folder onto itself");
    }
    if sources.iter().any(|s| dest.starts_with(s)) {
        return Err("Can't put a folder inside itself");
    }
    // Out of an archive, items are always copies (extracted); the archive stays as it is.
    if ferrox_fs::archive::split(first).is_some() {
        return Ok(TransferMode::Copy);
    }
    let (ctrl, shift) = ctx.input(|i| (i.modifiers.ctrl, i.modifiers.shift));
    let mode = if ctrl {
        TransferMode::Copy
    } else if shift {
        TransferMode::Move
    } else {
        let from = first.parent().and_then(disk);
        if from.is_some() && from == disk(dest) { TransferMode::Move } else { TransferMode::Copy }
    };
    if mode == TransferMode::Move && sources.iter().all(|s| s.parent() == Some(dest)) {
        return Err("");
    }
    Ok(mode)
}

/// How a place shows that it takes the files.
#[derive(Clone, Copy, PartialEq)]
pub enum Glow {
    /// Tinted and outlined: a row, a tile, a tab.
    Fill,
    /// Outlined only: a whole view.
    Outline,
}

/// What a drop target found this frame.
#[derive(Default)]
pub struct Target {
    /// The files are over it, and it would take them.
    pub ready: bool,
    /// They were let go over it: what to do.
    pub drop: Option<Cmd>,
}

/// A folder that takes dragged files: lights up while they are over it, tells the card what a
/// drop would do, and on release says what to run. `name` is how the card names it.
pub fn target(ui: &egui::Ui, resp: &egui::Response, rect: Rect, radius: f32, glow: Glow, dest: &Path, name: &str) -> Target {
    let ctx = ui.ctx();
    let Some(paths) = resp.dnd_hover_payload::<DragPaths>() else { return Target::default() };
    let mode = mode(ctx, &paths.0, dest);
    let text = match mode {
        Ok(TransferMode::Copy) => format!("Copy to {name}"),
        Ok(TransferMode::Move) => format!("Move to {name}"),
        Err(why) => why.to_string(),
    };
    say(ctx, text, mode.is_ok(), mode == Ok(TransferMode::Copy));
    paint_glow(ui, rect, radius, glow, mode.is_ok());
    // Taken even when refused, so that what lies under this place does not act on it instead.
    let drop = resp.dnd_release_payload::<DragPaths>().and_then(|d| {
        let mode = mode.ok()?;
        Some(Cmd::Transfer { sources: d.0.clone(), dest: dest.to_path_buf(), mode })
    });
    Target { ready: mode.is_ok(), drop }
}

/// The Trash in the sidebar: what is dropped on it is moved to the Trash.
pub fn trash_target(ui: &egui::Ui, resp: &egui::Response, rect: Rect, radius: f32) -> Option<Cmd> {
    let ctx = ui.ctx();
    resp.dnd_hover_payload::<DragPaths>()?;
    say(ctx, "Move to Trash".into(), true, false);
    paint_glow(ui, rect, radius, Glow::Fill, true);
    resp.dnd_release_payload::<DragPaths>().map(|d| Cmd::Job(JobSpec::Trash(d.0.clone())))
}

/// Whether a place under the pointer has spoken for the files this frame (a folder row inside a
/// view, say, before the view itself).
pub fn claimed(ctx: &egui::Context) -> bool {
    let pass = ctx.cumulative_pass_nr();
    ctx.data(|d| d.get_temp::<Option<Hint>>(hint_id()).flatten()).is_some_and(|h| h.pass == pass)
}

fn say(ctx: &egui::Context, text: String, ok: bool, copy: bool) {
    if claimed(ctx) {
        return;
    }
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|d| d.insert_temp(hint_id(), Some(Hint { text, ok, copy, pass })));
}

fn paint_glow(ui: &egui::Ui, rect: Rect, radius: f32, glow: Glow, ok: bool) {
    let p = Palette::of(ui.ctx());
    if !ok {
        return;
    }
    if glow == Glow::Fill {
        ui.painter().rect_filled(rect, radius, p.accent.gamma_multiply(if p.dark { 0.22 } else { 0.14 }));
    }
    ui.painter().rect_stroke(rect, radius, Stroke::new(1.5, p.accent), StrokeKind::Inside);
}

/// Files held over the place `id`: how far along the wait to open it is (0 to 1), and whether
/// it has just run out (once per stay). Call it every frame the files are over the place.
pub fn spring(ctx: &egui::Context, id: egui::Id, wait: Duration) -> (f32, bool) {
    let pass = ctx.cumulative_pass_nr();
    let now = Instant::now();
    let mut s = ctx
        .data(|d| d.get_temp::<Option<Spring>>(spring_id()).flatten())
        .filter(|s| s.id == id && s.pass + 1 >= pass)
        .unwrap_or(Spring { id, since: now, pass, fired: false });
    s.pass = pass;
    let t = (now - s.since).as_secs_f32() / wait.as_secs_f32();
    let fire = !s.fired && t >= 1.0;
    if fire {
        s.fired = true;
    } else if !s.fired {
        ctx.request_repaint();
    }
    ctx.data_mut(|d| d.insert_temp(spring_id(), Some(s)));
    (if s.fired { 0.0 } else { t.min(1.0) }, fire)
}

/// The wait shown as a thin line filling along the bottom of the place.
pub fn paint_spring(ui: &egui::Ui, rect: Rect, t: f32) {
    if t <= 0.05 {
        return;
    }
    let p = Palette::of(ui.ctx());
    let track = Rect::from_min_max(pos2(rect.min.x + 8.0, rect.max.y - 4.0), pos2(rect.max.x - 8.0, rect.max.y - 2.0));
    let eased = egui::emath::easing::cubic_out(t);
    ui.painter().rect_filled(Rect::from_min_size(track.min, vec2(track.width() * eased, track.height())), 1.0, p.accent);
}

/// The card that follows the pointer while files are dragged. Call once a frame, after every
/// place that takes files has been drawn.
pub fn ghost(ctx: &egui::Context) {
    let pass = ctx.cumulative_pass_nr();
    let Some(paths) = payload(ctx) else {
        ctx.data_mut(|d| {
            d.remove_temp::<Option<Look>>(look_id());
            d.remove_temp::<Option<Hint>>(hint_id());
            d.remove_temp::<Option<Spring>>(spring_id());
        });
        return;
    };
    // Left the place it was held over.
    if ctx.data(|d| d.get_temp::<Option<Spring>>(spring_id()).flatten()).is_some_and(|s| s.pass != pass) {
        ctx.data_mut(|d| d.remove_temp::<Option<Spring>>(spring_id()));
    }
    let Some(pos) = ctx.input(|i| i.pointer.latest_pos()) else { return };
    let look = ctx.data(|d| d.get_temp::<Option<Look>>(look_id()).flatten());
    let hint = ctx.data(|d| d.get_temp::<Option<Hint>>(hint_id()).flatten()).filter(|h| h.pass == pass);
    ctx.set_cursor_icon(match &hint {
        Some(h) if !h.ok && !h.text.is_empty() => CursorIcon::NoDrop,
        Some(h) if h.copy => CursorIcon::Copy,
        _ => CursorIcon::Grabbing,
    });

    let p = Palette::of(ctx);
    let count = look.as_ref().map_or(paths.0.len(), |l| l.count);
    let title = match (&look, count) {
        (Some(l), 1) => l.entries.first().map(|e| e.display_name().to_string()).unwrap_or_default(),
        _ => format::count(count, "item", "items"),
    };
    let (line, line_color) = match &hint {
        Some(h) if !h.text.is_empty() => (Some(h.text.clone()), if h.ok { p.accent } else { p.text3 }),
        _ => (None, p.text3),
    };
    let since = look.as_ref().map_or(0.0, |l| l.since.elapsed().as_secs_f32());
    let a = egui::emath::easing::cubic_out((since / APPEAR).min(1.0));
    if a < 1.0 {
        ctx.request_repaint();
    }

    let title_g = ctx.fonts_mut(|f| {
        let mut job = egui::text::LayoutJob::simple_singleline(title, theme::strong(13.0), p.text);
        job.wrap = egui::text::TextWrapping::truncate_at_width(240.0);
        f.layout_job(job)
    });
    let line_g = line.map(|t| ctx.fonts_mut(|f| f.layout_no_wrap(t, theme::body(12.0), line_color)));
    let text_w = title_g.size().x.max(line_g.as_ref().map_or(0.0, |g| g.size().x));
    let size = vec2((text_w + 74.0).clamp(150.0, 340.0), if line_g.is_some() { 58.0 } else { 50.0 });
    let rise = (1.0 - a) * 6.0;
    let rect = Rect::from_min_size(pos + vec2(18.0, 14.0 + rise), size);

    egui::Area::new(egui::Id::unique("ferrox-drag-card")).order(egui::Order::Tooltip).fixed_pos(rect.min).interactable(false).show(
        ctx,
        |ui| {
            ui.set_opacity(a * 0.97);
            let painter = ui.painter();
            let radius = CornerRadius::same(12);
            let shadow = egui::epaint::Shadow {
                offset: [0, 8],
                blur: 24,
                spread: 0,
                color: Color32::from_black_alpha(if p.dark { 150 } else { 55 }),
            };
            painter.add(shadow.as_shape(rect, radius));
            painter.rect_filled(
                rect,
                radius,
                theme::solid(p.popup, if p.dark { Color32::from_rgb(0x2A, 0x2A, 0x2D) } else { Color32::WHITE }),
            );
            painter.rect_stroke(rect, radius, Stroke::new(1.0, p.border), StrokeKind::Inside);

            // The items, fanned: up to three, the first in front.
            let slot = Rect::from_center_size(pos2(rect.min.x + 30.0, rect.center().y), vec2(34.0, 34.0));
            if let Some(l) = &look {
                let shown = l.entries.len().min(3);
                for i in (0..shown).rev() {
                    let r = slot.translate(vec2(i as f32 * 4.0, -(i as f32) * 4.0));
                    ui.set_opacity(a * if i == 0 { 1.0 } else { 0.55 });
                    match (&l.thumb, i) {
                        (Some(t), 0) => {
                            let shown = icons::paint_thumbnail(ui.painter(), r, t);
                            ui.painter().rect_stroke(shown, 3.0, Stroke::new(1.0, p.border), StrokeKind::Outside);
                        }
                        _ => icons::paint_entry(ui.painter(), r, &l.entries[i], p.dark),
                    }
                }
                ui.set_opacity(a * 0.97);
            } else {
                icons::paint_glyph(ui.painter(), slot, icons::Glyph::File, p.text2);
            }
            let painter = ui.painter();
            if count > 1 {
                let n = if count > 99 { "99+".to_string() } else { count.to_string() };
                let g = ui.fonts_mut(|f| f.layout_no_wrap(n, theme::strong(10.5), Color32::WHITE));
                let w = (g.size().x + 10.0).max(18.0);
                let badge = Rect::from_center_size(slot.right_top() + vec2(4.0, 0.0), vec2(w, 18.0));
                painter.rect(badge, 9.0, p.accent, Stroke::new(2.0, theme::solid(p.popup, Color32::WHITE)), StrokeKind::Outside);
                painter.galley(badge.center() - g.size() / 2.0, g, Color32::WHITE);
            }
            let x = rect.min.x + 60.0;
            match line_g {
                Some(lg) => {
                    painter.galley(pos2(x, rect.min.y + 11.0), title_g, p.text);
                    painter.galley(pos2(x, rect.min.y + 31.0), lg, line_color);
                }
                None => painter.galley(pos2(x, rect.center().y - title_g.size().y / 2.0), title_g, p.text),
            }
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `mode` as a frame with these modifiers held would answer it.
    fn decide(mods: egui::Modifiers, sources: &[PathBuf], dest: &Path) -> Result<TransferMode, &'static str> {
        let ctx = egui::Context::default();
        let mut out = None;
        let input = egui::RawInput { events: vec![egui::Event::ModifiersChanged(mods)], ..Default::default() };
        ctx.run_ui(input, |ui| out = Some(mode(ui.ctx(), sources, dest))).textures_delta.clear();
        out.unwrap()
    }

    #[test]
    fn drops_move_on_one_disk_and_copy_across() {
        let root = std::env::temp_dir().join(format!("ferrox-dnd-{}", std::process::id()));
        let (a, b) = (root.join("a"), root.join("b"));
        std::fs::create_dir_all(a.join("inner")).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        let file = a.join("f.txt");
        std::fs::write(&file, "x").unwrap();
        let none = egui::Modifiers::NONE;

        assert_eq!(decide(none, std::slice::from_ref(&file), &b), Ok(TransferMode::Move));
        assert_eq!(decide(egui::Modifiers::CTRL, std::slice::from_ref(&file), &b), Ok(TransferMode::Copy));
        // Where it already is: nothing, and nothing said; but Ctrl makes a copy there.
        assert_eq!(decide(none, std::slice::from_ref(&file), &a), Err(""));
        assert_eq!(decide(egui::Modifiers::CTRL, std::slice::from_ref(&file), &a), Ok(TransferMode::Copy));
        // A folder onto itself, or into a folder inside it.
        assert!(decide(none, std::slice::from_ref(&a), &a).is_err_and(|w| !w.is_empty()));
        assert!(decide(egui::Modifiers::CTRL, std::slice::from_ref(&a), &a.join("inner")).is_err_and(|w| !w.is_empty()));
        // Another disk (shared memory is its own filesystem): copied, unless Shift moves it.
        let shm = Path::new("/dev/shm");
        if shm.is_dir() && disk(shm) != disk(&a) {
            assert_eq!(decide(none, std::slice::from_ref(&file), shm), Ok(TransferMode::Copy));
            assert_eq!(decide(egui::Modifiers::SHIFT, std::slice::from_ref(&file), shm), Ok(TransferMode::Move));
        }
        assert_eq!(decide(none, &[], &b), Err(""));
        std::fs::remove_dir_all(&root).unwrap();
    }
}
