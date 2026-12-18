//! Building blocks for the settings and properties dialogs: titled groups drawn as cards, rows with
//! a label on the left and the control on the right, an on/off switch, a segmented choice and
//! small toggle chips.

use eframe::egui::{self, Align, Color32, CornerRadius, Layout, Rect, RichText, Sense, Stroke, StrokeKind, pos2, vec2};

use super::theme::{self, Palette};

const ROW_MIN_H: f32 = 40.0;
const PAD_X: f32 = 14.0;

/// A titled group: a small heading over a rounded card holding rows split by hairlines.
pub fn section<R>(ui: &mut egui::Ui, title: &str, add: impl FnOnce(&mut Rows<'_>) -> R) -> R {
    let p = Palette::of(ui.ctx());
    ui.add_space(4.0);
    ui.label(RichText::new(title).font(theme::strong(theme::SMALL)).color(p.text2));
    ui.add_space(2.0);
    group(ui, add)
}

/// Rows in a card, without a heading.
pub fn group<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut Rows<'_>) -> R) -> R {
    card(ui, |ui| {
        let mut rows = Rows { ui, first: true };
        add(&mut rows)
    })
}

/// A rounded, faintly raised card that fills the width.
pub fn card<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let p = Palette::of(ui.ctx());
    egui::Frame::new()
        .fill(card_fill(&p))
        .stroke(Stroke::new(1.0, p.border))
        .corner_radius(CornerRadius::same(theme::RADIUS))
        .inner_margin(egui::Margin::symmetric(0, 2))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 0.0;
            add(ui)
        })
        .inner
}

fn card_fill(p: &Palette) -> Color32 {
    if p.dark { Color32::from_white_alpha(10) } else { Color32::WHITE }
}

pub struct Rows<'a> {
    pub ui: &'a mut egui::Ui,
    first: bool,
}

impl Rows<'_> {
    /// A row: `label` (and a quieter `detail` under it) on the left, `control` on the right.
    /// The control is placed first and the text wraps in what is left, so a long detail never
    /// runs under the control.
    pub fn row<R>(&mut self, label: &str, detail: Option<&str>, control: impl FnOnce(&mut egui::Ui) -> R) -> R {
        self.divider();
        let p = Palette::of(self.ui.ctx());
        let width = self.ui.available_width();
        self.ui
            .allocate_ui_with_layout(vec2(width, ROW_MIN_H), Layout::right_to_left(Align::Center), |ui| {
                ui.set_min_height(ROW_MIN_H);
                ui.add_space(PAD_X);
                let out = control(ui);
                ui.add_space(16.0);
                ui.allocate_ui_with_layout(vec2(ui.available_width(), ROW_MIN_H), Layout::left_to_right(Align::Center), |ui| {
                    ui.add_space(PAD_X);
                    match detail {
                        // Alone, the label sits in the layout itself, centred on the row.
                        None => {
                            ui.add(egui::Label::new(RichText::new(label).color(p.text)).wrap());
                        }
                        Some(d) => {
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 2.0;
                                ui.add_space(8.0);
                                ui.add(egui::Label::new(RichText::new(label).color(p.text)).wrap());
                                ui.add(egui::Label::new(RichText::new(d).size(theme::SMALL).color(p.text3)).wrap());
                                ui.add_space(8.0);
                            });
                        }
                    }
                });
                out
            })
            .inner
    }

    /// A row holding anything, padded like the others.
    pub fn custom<R>(&mut self, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
        self.divider();
        egui::Frame::new().inner_margin(egui::Margin::symmetric(PAD_X as i8, 10)).show(self.ui, add).inner
    }

    fn divider(&mut self) {
        if !std::mem::take(&mut self.first) {
            let p = Palette::of(self.ui.ctx());
            let x = self.ui.max_rect().x_range();
            let y = self.ui.cursor().min.y;
            self.ui.painter().hline((x.min + PAD_X)..=(x.max - PAD_X), y, Stroke::new(1.0, p.divider));
        }
    }
}

/// An on/off switch, the accent when on.
pub fn switch(ui: &mut egui::Ui, on: &mut bool) -> egui::Response {
    let size = vec2(38.0, 22.0);
    let (rect, mut resp) = ui.allocate_exact_size(size, Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let p = Palette::of(ui.ctx());
    let t = ui.ctx().animate_bool_with_time(resp.id, *on, 0.12);
    let enabled = ui.is_enabled();
    let off_track = if p.dark { Color32::from_white_alpha(46) } else { Color32::from_black_alpha(48) };
    let track = off_track.lerp_to_gamma(p.accent, t);
    let track = if enabled { track } else { track.gamma_multiply(0.5) };
    let radius = CornerRadius::same((size.y / 2.0) as u8);
    ui.painter().rect_filled(rect, radius, track);
    // Off, a hairline keeps its shape on light cards.
    if t < 0.5 {
        let edge = if p.dark { Color32::from_white_alpha(20) } else { Color32::from_black_alpha(22) };
        ui.painter().rect_stroke(rect, radius, Stroke::new(1.0, edge), StrokeKind::Inside);
    }
    if resp.hovered() && enabled {
        ui.painter().rect_stroke(rect, radius, Stroke::new(1.0, p.border), StrokeKind::Outside);
    }
    let knob_r = size.y / 2.0 - 3.0;
    let x = egui::lerp((rect.min.x + 3.0 + knob_r)..=(rect.max.x - 3.0 - knob_r), t);
    let knob = pos2(x, rect.center().y);
    ui.painter().circle_filled(knob + vec2(0.0, 0.5), knob_r + 0.5, Color32::from_black_alpha(30));
    ui.painter().circle_filled(knob, knob_r, Color32::WHITE);
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Switch, enabled, *on, ""));
    resp
}

/// A strip of choices where one is chosen: the chosen one is a raised pill.
pub fn segmented<T: PartialEq + Copy>(ui: &mut egui::Ui, value: &mut T, choices: &[(T, &str)]) -> egui::Response {
    let p = Palette::of(ui.ctx());
    let font = theme::body(theme::BODY);
    let widths: Vec<f32> =
        choices.iter().map(|(_, l)| ui.fonts_mut(|f| f.layout_no_wrap(l.to_string(), font.clone(), p.text).size().x) + 24.0).collect();
    let size = vec2(widths.iter().sum::<f32>() + 6.0, 30.0);
    let (rect, mut resp) = ui.allocate_exact_size(size, Sense::hover());
    let track = if p.dark { Color32::from_white_alpha(14) } else { Color32::from_black_alpha(12) };
    ui.painter().rect_filled(rect, CornerRadius::same(theme::RADIUS_SM + 1), track);
    let mut x = rect.min.x + 3.0;
    for ((choice, label), w) in choices.iter().zip(widths) {
        let r = Rect::from_min_size(pos2(x, rect.min.y + 3.0), vec2(w, size.y - 6.0));
        let id = resp.id.with(label);
        let item = ui.interact(r, id, Sense::click());
        let chosen = *value == *choice;
        if chosen {
            theme::paint_lens(ui.painter(), r, &p, theme::RADIUS_SM - 1);
        } else if item.hovered() {
            ui.painter().rect_filled(r, CornerRadius::same(theme::RADIUS_SM - 1), p.hover);
        }
        let color = if chosen { p.text } else { p.text2 };
        ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, *label, font.clone(), color);
        if item.clicked() && !chosen {
            *value = *choice;
            resp.mark_changed();
        }
        x += w;
    }
    resp
}

/// A slider with its value as plain text on its right; for a right-to-left row. The value moves
/// while the button is held on it (the response's `is_pointer_button_down_on`), by `step`s, and with
/// the arrow keys when focused. `changed()` reports every move.
pub fn slider(ui: &mut egui::Ui, value: &mut f32, range: std::ops::RangeInclusive<f32>, step: f32, text: &str) -> egui::Response {
    let p = Palette::of(ui.ctx());
    let enabled = ui.is_enabled();
    ui.allocate_ui_with_layout(vec2(44.0, 20.0), Layout::right_to_left(Align::Center), |ui| {
        ui.label(RichText::new(text).color(if enabled { p.text2 } else { p.text3 }));
    });
    let (rect, mut resp) = ui.allocate_exact_size(vec2(150.0, 22.0), Sense::click_and_drag());
    const KNOB: f32 = 8.0;
    let (lo, hi) = (*range.start(), *range.end());
    let (x0, x1) = (rect.min.x + KNOB, rect.max.x - KNOB);
    let snap = |v: f32| (lo + ((v - lo) / step).round() * step).clamp(lo, hi);

    let mut target = None;
    if enabled
        && resp.is_pointer_button_down_on()
        && let Some(pos) = ui.input(|i| i.pointer.interact_pos())
    {
        target = Some(lo + ((pos.x - x0) / (x1 - x0)).clamp(0.0, 1.0) * (hi - lo));
    }
    if enabled && resp.has_focus() {
        let (left, right) = ui.input(|i| {
            (
                i.key_pressed(egui::Key::ArrowLeft) || i.key_pressed(egui::Key::ArrowDown),
                i.key_pressed(egui::Key::ArrowRight) || i.key_pressed(egui::Key::ArrowUp),
            )
        });
        if left || right {
            target = Some(*value + if right { step } else { -step });
        }
    }
    if let Some(t) = target {
        let v = snap(t);
        if (v - *value).abs() > f32::EPSILON {
            *value = v;
            resp.mark_changed();
        }
    }

    // Rail, the filled part up to the knob, the knob.
    let t = ((*value - lo) / (hi - lo)).clamp(0.0, 1.0);
    let cy = rect.center().y;
    let rail = Rect::from_min_max(pos2(x0, cy - 2.0), pos2(x1, cy + 2.0));
    let rail_fill = if p.dark { Color32::from_white_alpha(36) } else { Color32::from_black_alpha(26) };
    let accent = if enabled { p.accent } else { p.accent.gamma_multiply(0.4) };
    ui.painter().rect_filled(rail, 2.0, rail_fill);
    let kx = egui::lerp(x0..=x1, t);
    ui.painter().rect_filled(Rect::from_min_max(rail.min, pos2(kx, rail.max.y)), 2.0, accent);
    let knob = pos2(kx, cy);
    let active = resp.hovered() || resp.is_pointer_button_down_on() || resp.has_focus();
    ui.painter().circle_filled(knob + vec2(0.0, 1.0), KNOB + 0.5, Color32::from_black_alpha(if enabled { 40 } else { 15 }));
    ui.painter().circle(knob, KNOB, Color32::WHITE, Stroke::new(1.0, p.border.gamma_multiply(1.5)));
    let dot = if enabled && active { KNOB * 0.55 } else { KNOB * 0.42 };
    ui.painter().circle_filled(knob, dot, accent);
    if enabled {
        resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    }
    resp.widget_info(|| egui::WidgetInfo::slider(enabled, *value as f64, text));
    resp
}

/// A small toggle chip: filled with the accent when on.
pub fn chip(ui: &mut egui::Ui, label: &str, on: &mut bool) -> egui::Response {
    let p = Palette::of(ui.ctx());
    let size = vec2(70.0, 26.0);
    let (rect, mut resp) = ui.allocate_exact_size(size, Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let radius = CornerRadius::same(13);
    let (fill, stroke, ink) = if *on {
        let ink = if p.dark { Color32::from_black_alpha(230) } else { Color32::WHITE };
        (p.accent, Stroke::NONE, ink)
    } else {
        let fill = if resp.hovered() { p.hover } else { Color32::TRANSPARENT };
        (fill, Stroke::new(1.0, p.border.gamma_multiply(1.6)), p.text3)
    };
    let fill = if resp.hovered() && *on { fill.gamma_multiply(0.9) } else { fill };
    ui.painter().rect(rect, radius, fill, stroke, StrokeKind::Inside);
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, label, theme::body(theme::SMALL), ink);
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Switch, true, *on, label));
    resp
}

/// A quiet label/value pair for read-only details.
pub fn fact(rows: &mut Rows<'_>, label: &str, value: impl Into<String>) {
    let value = value.into();
    let p = Palette::of(rows.ui.ctx());
    rows.custom(|ui| {
        ui.horizontal_top(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(88.0, 18.0), Sense::hover());
            ui.painter().text(pos2(r.min.x, r.center().y), egui::Align2::LEFT_CENTER, label, theme::body(theme::BODY), p.text3);
            ui.add(egui::Label::new(RichText::new(value).color(p.text)).wrap().selectable(true));
        });
    });
}
