//! The preview card that appears when the pointer rests on a file: its picture, first page, frame
//! or opening lines, with its name and facts. It replaces the plain tooltip.
//!
//! Nothing is read until the pointer has rested for a moment, and only the one file under it, so
//! sweeping across a folder costs nothing. Once a card is up, moving to the next file swaps it
//! almost at once, as tooltips do. It fades and rises in, and fades out.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use eframe::egui::{self, Color32, CornerRadius, Rect, RichText, pos2, vec2};
use ferrox_core::{Entry, format};

use super::icons;
use super::preview::{Content, Preview};
use super::theme::{self, Palette};
use crate::app::FerroxApp;

/// How long the pointer rests before a card appears; and while one is up, before the next does.
const DWELL: Duration = Duration::from_millis(450);
const DWELL_WARM: Duration = Duration::from_millis(120);
/// A card that went away this recently counts as still up, for the shorter wait.
const WARM_FOR: Duration = Duration::from_millis(500);
const FADE: f32 = 0.16;
const WIDTH: f32 = 300.0;
const CODE_WIDTH: f32 = 420.0;

/// A slow preview (a video's first thumbnail) shows the card with the icon after this, and the
/// picture fades in when it comes.
const PATIENCE: Duration = Duration::from_millis(250);

#[derive(Default)]
pub struct Peek {
    /// The file under the pointer, since when.
    target: Option<(PathBuf, Instant)>,
    /// What the card shows (kept while it fades out), and where.
    card: Option<Card>,
    last_visible: Option<Instant>,
}

struct Card {
    entry: Entry,
    preview: Preview,
    at: egui::Pos2,
    started: Instant,
}

impl Peek {
    /// The file whose card is up now.
    pub fn showing(&self) -> Option<std::path::PathBuf> {
        let c = self.card.as_ref()?;
        let up = self.target.as_ref().is_some_and(|t| t.0 == c.entry.path)
            && self.last_visible.is_some_and(|t| t.elapsed() < Duration::from_millis(100));
        up.then(|| c.entry.path.clone())
    }
}

fn hover_id() -> egui::Id {
    egui::Id::unique("ferrox-peek-hover")
}

/// Called by a file's row or tile while the pointer is over it.
pub fn hover(ctx: &egui::Context, entry: &Entry, rect: Rect) {
    ctx.data_mut(|d| d.insert_temp(hover_id(), Some((entry.clone(), rect))));
}

pub fn show(app: &mut FerroxApp, ctx: &egui::Context) {
    let hovered: Option<(Entry, Rect)> = ctx.data_mut(|d| d.remove_temp::<Option<(Entry, Rect)>>(hover_id())).flatten();
    // No card while anything else is going on: a dialog, a menu, a drag, a click, scrolling.
    let busy = app.dialog.is_some()
        || !app.settings.hover_preview
        || egui::Popup::is_any_open(ctx)
        || ctx.dragged_id().is_some()
        || ctx.input(|i| {
            i.pointer.any_down()
                || i.smooth_scroll_delta != egui::Vec2::ZERO
                || i.events.iter().any(|e| matches!(e, egui::Event::MouseWheel { .. }))
        });
    let hovered = hovered.filter(|_| !busy);
    let pk = &mut app.peek;
    let now = Instant::now();

    match hovered {
        Some((entry, _)) if pk.target.as_ref().is_some_and(|(p, _)| *p == entry.path) => {
            let since = pk.target.as_ref().map_or(now, |t| t.1);
            let warm = pk.last_visible.is_some_and(|t| t.elapsed() < WARM_FOR);
            let wait = if warm { DWELL_WARM } else { DWELL };
            let started = pk.card.as_ref().is_some_and(|c| c.entry.path == entry.path);
            if !started && since.elapsed() >= wait {
                let preview = Preview::load(ctx, entry.path.clone(), 640);
                let at = ctx.pointer_hover_pos().unwrap_or_default();
                pk.card = Some(Card { entry, preview, at, started: now });
            } else if !started {
                ctx.request_repaint_after(wait - since.elapsed());
            }
        }
        Some((entry, _)) => {
            pk.target = Some((entry.path, now));
            ctx.request_repaint_after(DWELL_WARM);
        }
        None => pk.target = None,
    }
    if let Some(c) = &mut pk.card {
        c.preview.poll(ctx);
    }
    // Up once there is something to show, or the wait for it has been long enough to mind; no
    // spinner flashes up for a moment.
    let current = pk.card.as_ref().filter(|c| pk.target.as_ref().is_some_and(|t| t.0 == c.entry.path));
    let up = current.is_some_and(|c| !matches!(c.preview.content, Content::Loading(_)) || c.started.elapsed() >= PATIENCE);
    if let Some(c) = current
        && !up
    {
        ctx.request_repaint_after(PATIENCE.saturating_sub(c.started.elapsed()));
    }
    if up {
        pk.last_visible = Some(now);
    }
    let a = ctx.animate_bool_with_time(egui::Id::unique("ferrox-peek-fade"), up, FADE);
    if a <= 0.0 {
        // Gone: forget it, unless it is the file under the pointer, still loading.
        if current.is_none() {
            pk.card = None;
        }
        return;
    }
    if let Some(card) = &mut pk.card {
        paint(ctx, card, a);
    }
}

fn paint(ctx: &egui::Context, card: &mut Card, a: f32) {
    let p = Palette::of(ctx);
    let code = matches!(card.preview.content, Content::Code(_));
    let width = if code { CODE_WIDTH } else { WIDTH };
    let media_h = match &card.preview.content {
        Content::Image(t) => {
            let s = t.resolution_vec2();
            (s.y * (width - 20.0) / s.x).min(260.0).min(s.y).max(60.0)
        }
        Content::Code(_) => 220.0,
        // Room for the picture that is coming, so the card does not jump when it does.
        Content::Loading(_) if card.entry.file_kind != ferrox_core::FileKind::Folder => 170.0,
        _ => 96.0,
    };
    let height = media_h + 20.0 + 62.0;
    // Below and right of the pointer, flipped where the window ends; it rises into place.
    let screen = ctx.content_rect().shrink(8.0);
    let mut x = card.at.x + 18.0;
    let mut y = card.at.y + 22.0;
    if x + width > screen.right() {
        x = card.at.x - 18.0 - width;
    }
    if y + height > screen.bottom() {
        y = (card.at.y - 14.0 - height).max(screen.top());
    }
    let rise = (1.0 - a) * 6.0;
    let rect = Rect::from_min_size(pos2(x.max(screen.left()), y + rise), vec2(width, height));

    egui::Area::new(egui::Id::unique("ferrox-peek")).order(egui::Order::Tooltip).fixed_pos(rect.min).interactable(false).show(ctx, |ui| {
        ui.set_opacity(a);
        let painter = ui.painter();
        let radius = CornerRadius::same(12);
        let shadow =
            egui::epaint::Shadow { offset: [0, 10], blur: 30, spread: 0, color: Color32::from_black_alpha(if p.dark { 140 } else { 60 }) };
        painter.add(shadow.as_shape(rect, radius));
        painter.rect_filled(rect, radius, theme::solid(p.popup, if p.dark { Color32::from_rgb(0x2A, 0x2A, 0x2D) } else { Color32::WHITE }));
        painter.rect_stroke(rect, radius, egui::Stroke::new(1.0, p.border), egui::StrokeKind::Inside);

        let media = Rect::from_min_size(rect.min + vec2(10.0, 10.0), vec2(width - 20.0, media_h));
        match &mut card.preview.content {
            Content::Image(tex) => {
                let fade = ui.ctx().animate_bool_with_time(egui::Id::unique("ferrox-peek-pic").with(&card.entry.path), true, 0.2);
                ui.set_opacity(a * fade);
                let shown = icons::paint_thumbnail(ui.painter(), media, tex);
                ui.set_opacity(a);
                let painter = ui.painter();
                if card.entry.file_kind == ferrox_core::FileKind::Video {
                    icons::paint_play_badge(painter, shown);
                }
            }
            Content::Code(v) => super::code_view::snippet(ui, v, media, 11.0),
            loading => {
                painter.rect_filled(media, theme::RADIUS_SM, p.control);
                icons::paint_entry(painter, Rect::from_center_size(media.center(), vec2(64.0, 64.0)), &card.entry, p.dark);
                if matches!(loading, Content::Loading(_)) {
                    ui.put(Rect::from_center_size(media.right_bottom() - vec2(18.0, 18.0), vec2(14.0, 14.0)), egui::Spinner::new());
                }
            }
        }

        // Name, then what it is: kind · size (or contents) · date.
        let mut facts: Vec<String> = Vec::new();
        facts.push(if card.entry.is_dir() { "Folder".into() } else { card.entry.file_kind.label().to_string() });
        if let Some(s) = card.preview.summary() {
            facts.push(s);
        }
        if !card.entry.is_dir() {
            facts.push(format::size(card.entry.size));
        }
        let text = Rect::from_min_max(pos2(rect.left() + 12.0, media.bottom() + 10.0), rect.max - vec2(12.0, 8.0));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(text));
        child.spacing_mut().item_spacing.y = 2.0;
        child.add(egui::Label::new(RichText::new(card.entry.display_name()).font(theme::strong(13.5)).color(p.text)).truncate());
        child.add(egui::Label::new(RichText::new(facts.join("  ·  ")).size(11.5).color(p.text2)).truncate());
        child.horizontal(|ui| {
            let modified = format!("Modified {}", format::date(card.entry.modified_ms));
            ui.label(RichText::new(modified).size(11.5).color(p.text3));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(RichText::new("Space  Quick Look").size(11.0).color(p.text3));
            });
        });
    });
}
