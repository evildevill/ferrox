//! Text and code in the preview pane and Quick Look: highlighted, with line numbers that stay put
//! while the text scrolls sideways, and selectable for copying.
//!
//! The text is laid out once (and again only when the theme or size changes); each frame then
//! paints the laid-out text, whose rows egui skips when they are out of view, so a long file
//! scrolls as lightly as a short one.

use std::sync::Arc;
use std::time::Duration;

use eframe::egui::{self, Color32, FontId, Galley, Rect, Sense, pos2, text::LayoutJob, vec2};
use ferrox_core::highlight::{self, Highlighted, Token};

use super::theme::{self, Palette};

/// How long highlighting may take; the rest of a longer file stays plain.
const HIGHLIGHT_BUDGET: Duration = Duration::from_millis(150);
const PAD: f32 = 10.0;

pub struct CodeView {
    text: String,
    highlighted: Option<Highlighted>,
    lines: usize,
    laid_out: Option<Layout>,
    /// Where the view is scrolled to, from the last frame.
    offset: egui::Vec2,
    view: egui::Vec2,
}

struct Layout {
    key: (bool, u32, [u8; 4]),
    code: Arc<Galley>,
    numbers: Arc<Galley>,
    gutter: f32,
}

impl CodeView {
    /// Prepares `text` from a file called `name`; slow (highlighting), so it runs on a worker.
    pub fn new(name: &str, text: String) -> Self {
        // Tabs as four spaces and Windows line ends as Unix ones, before the highlighter counts bytes.
        let text = if text.contains('\t') || text.contains('\r') { text.replace("\r\n", "\n").replace('\t', "    ") } else { text };
        let highlighted = highlight::highlight(name, &text, HIGHLIGHT_BUDGET);
        let lines = text.lines().count().max(1);
        CodeView { text, highlighted, lines, laid_out: None, offset: egui::Vec2::ZERO, view: egui::Vec2::ZERO }
    }

    /// The language's name, when it was recognised.
    pub fn language(&self) -> Option<&str> {
        self.highlighted.as_ref().map(|h| h.language.as_str())
    }

    pub fn lines(&self) -> usize {
        self.lines
    }

    fn layout(&mut self, ui: &egui::Ui, size: f32) -> &Layout {
        let p = Palette::of(ui.ctx());
        let key = (p.dark, size.to_bits(), p.accent.to_array());
        if self.laid_out.as_ref().is_none_or(|l| l.key != key) {
            let font = FontId::monospace(size);
            let mut job = LayoutJob { text: self.text.clone(), ..Default::default() };
            let section = |range: std::ops::Range<usize>, token: Token, job: &mut LayoutJob| {
                if range.is_empty() {
                    return;
                }
                let mut format = egui::TextFormat::simple(font.clone(), theme::syntax(token, &p));
                format.italics = matches!(token, Token::Comment | Token::Emphasis);
                job.sections.push(egui::text::LayoutSection {
                    leading_space: 0.0,
                    wrap_indent: 0.0,
                    byte_range: egui::text::ByteIndex(range.start)..egui::text::ByteIndex(range.end),
                    format,
                });
            };
            let mut at = 0;
            for (range, token) in self.highlighted.iter().flat_map(|h| h.spans.iter()) {
                section(at..range.start, Token::Plain, &mut job);
                section(range.clone(), *token, &mut job);
                at = range.end;
            }
            section(at..self.text.len(), Token::Plain, &mut job);

            let digits = self.lines.to_string().len();
            let numbers: String = (1..=self.lines).map(|n| format!("{n:>digits$}\n")).collect();
            let numbers = ui.painter().layout_no_wrap(numbers, font, p.text3.gamma_multiply(0.8));
            let gutter = numbers.size().x + PAD * 2.0;
            self.laid_out = Some(Layout { key, code: ui.painter().layout_job(job), numbers, gutter });
        }
        self.laid_out.as_ref().expect("laid out above")
    }
}

/// Draws `view` filling the space available, at font `size`; `salt` keeps its scrolling apart from
/// other views. Page Up/Down, Home and End scroll it.
pub fn show(ui: &mut egui::Ui, view: &mut CodeView, size: f32, salt: (&str, u64)) {
    let p = Palette::of(ui.ctx());
    let outer = ui.available_rect_before_wrap();
    // Opaque, so a translucent window never shows through behind the text.
    let bg = if p.dark { Color32::from_rgb(0x1E, 0x1F, 0x23) } else { Color32::from_rgb(0xF7, 0xF7, 0xF5) };
    ui.painter().rect_filled(outer, theme::RADIUS, bg);

    // Sideways: the wheel with Shift, or a touchpad's sideways swipe. Taken out before the
    // vertical glide reads the wheel.
    let hovered = ui.rect_contains_pointer(outer);
    let mut sideways = 0.0;
    if hovered {
        ui.input_mut(|i| {
            i.events.retain(|e| match e {
                egui::Event::MouseWheel { unit, delta, modifiers, .. } if modifiers.shift || (delta.x != 0.0 && delta.y == 0.0) => {
                    let d = if delta.x != 0.0 { delta.x } else { delta.y };
                    sideways -= d * if *unit == egui::MouseWheelUnit::Point { 1.0 } else { 60.0 };
                    false
                }
                _ => true,
            })
        });
    }
    let page = (view.view.y - 40.0).max(40.0);
    let jump = ui.input(|i| {
        if i.key_pressed(egui::Key::PageDown) {
            Some(view.offset.y + page)
        } else if i.key_pressed(egui::Key::PageUp) {
            Some(view.offset.y - page)
        } else if i.key_pressed(egui::Key::Home) {
            Some(0.0)
        } else if i.key_pressed(egui::Key::End) {
            Some(f32::MAX / 4.0)
        } else {
            None
        }
    });
    view.offset.x = (view.offset.x + sideways).max(0.0);

    let layout = view.layout(ui, size);
    let (code, numbers, gutter) = (layout.code.clone(), layout.numbers.clone(), layout.gutter);
    let content = vec2(gutter + code.size().x + PAD * 3.0, code.size().y + PAD * 2.0);

    let area = super::files::smooth_area(ui, salt, jump).hscroll(true).horizontal_scroll_offset(view.offset.x);
    let out = area.show_viewport(ui, |ui, viewport| {
        let (rect, _) = ui.allocate_exact_size(content.max(ui.available_size()), Sense::hover());
        let text_rect = Rect::from_min_size(rect.min + vec2(gutter + PAD, PAD), code.size());
        ui.put(text_rect, egui::Label::new(code).selectable(true).extend());
        // The line numbers stay at the left edge, over text scrolled under them.
        let clip = ui.clip_rect();
        let left = rect.min.x + viewport.min.x;
        let strip = Rect::from_min_max(pos2(left, clip.top()), pos2(left + gutter, clip.bottom()));
        ui.painter().rect_filled(strip, egui::CornerRadius { nw: theme::RADIUS, sw: theme::RADIUS, ne: 0, se: 0 }, bg);
        ui.painter().vline(strip.right() - 0.5, strip.y_range(), egui::Stroke::new(1.0, p.divider));
        ui.painter().galley(pos2(left + PAD, rect.min.y + PAD), numbers, p.text3);
    });
    super::files::remember_scroll(ui, salt, &out);
    view.offset = out.state.clamped_offset();
    view.view = out.inner_rect.size();
}

/// The first lines of `view` in `rect`, with their numbers, for a preview card. Nothing scrolls:
/// the text is clipped at the edges of `rect`.
pub fn snippet(ui: &egui::Ui, view: &mut CodeView, rect: Rect, size: f32) {
    let p = Palette::of(ui.ctx());
    let bg = if p.dark { Color32::from_rgb(0x1E, 0x1F, 0x23) } else { Color32::from_rgb(0xF7, 0xF7, 0xF5) };
    ui.painter().rect_filled(rect, theme::RADIUS_SM, bg);
    let layout = view.layout(ui, size);
    let painter = ui.painter_at(rect.shrink(1.0));
    let top = rect.top() + PAD * 0.8;
    painter.galley(pos2(rect.left() + layout.gutter + PAD * 0.6, top), layout.code.clone(), p.text);
    painter.galley(pos2(rect.left() + PAD * 0.8, top), layout.numbers.clone(), p.text3);
    painter.vline(rect.left() + layout.gutter, rect.y_range(), egui::Stroke::new(1.0, p.divider));
}
