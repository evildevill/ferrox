//! The tab bar. Middle-click closes; a drop on a tab moves (Ctrl: copies) into its folder.

use eframe::egui::{self, Sense, vec2};
use ferrox_fs::jobs::TransferMode;

use super::DragPaths;
use crate::actions::Action;
use crate::app::{Cmd, FerroxApp};

pub fn show(app: &mut FerroxApp, ui: &mut egui::Ui) {
    let accent = super::theme::accent(&app.settings);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let closable = app.tabs.len() > 1;
        for (i, tab) in app.tabs.iter().enumerate() {
            let active = i == app.active_tab;
            let title = tab.panes.iter().map(|p| p.title()).collect::<Vec<_>>().join("  |  ");
            let width = (ui.available_width() / (app.tabs.len() - i) as f32 - 4.0).clamp(80.0, 220.0);
            let (rect, resp) = ui.allocate_exact_size(vec2(width, 28.0), Sense::click());
            let visuals = ui.visuals();
            let fill = if active {
                visuals.panel_fill
            } else if resp.hovered() {
                visuals.faint_bg_color
            } else {
                egui::Color32::TRANSPARENT
            };
            ui.painter().rect_filled(rect, 7.0, fill);
            if active {
                let line = egui::Rect::from_min_size(rect.left_bottom() - vec2(-10.0, 2.0), vec2(rect.width() - 20.0, 2.0));
                ui.painter().rect_filled(line, 1.0, accent);
            }
            let close_rect = egui::Rect::from_center_size(rect.right_center() - vec2(14.0, 0.0), vec2(18.0, 18.0));
            let text_rect = egui::Rect::from_min_max(rect.min + vec2(10.0, 0.0), egui::pos2(close_rect.min.x - 2.0, rect.max.y));
            let color = if active { visuals.strong_text_color() } else { visuals.text_color() };
            let galley = ui.painter().layout(title.clone(), egui::FontId::proportional(13.5), color, text_rect.width());
            let galley = if galley.rows.len() > 1 {
                ui.painter().layout_no_wrap(truncate(&title, (text_rect.width() / 7.5) as usize), egui::FontId::proportional(13.5), color)
            } else {
                galley
            };
            ui.painter().galley(egui::pos2(text_rect.min.x, rect.center().y - galley.size().y / 2.0), galley, color);

            let close = closable && ui.interact(close_rect, ui.scope_id().with(("tab-close", i)), Sense::click()).clicked();
            if (resp.hovered() || active) && closable {
                super::icons::paint_glyph(ui.painter(), close_rect.shrink(4.0), super::icons::Glyph::Close, visuals.weak_text_color());
            }
            if close || resp.middle_clicked() {
                app.queue.push(Cmd::CloseTabAt(i));
            } else if resp.clicked() {
                app.queue.push(Cmd::ActivateTab(i));
            }
            let resp = resp.on_hover_text(tab.pane().dir().map(|d| d.display().to_string()).unwrap_or_else(|| tab.pane().title()));
            if let (Some(payload), Some(dir)) = (resp.dnd_release_payload::<DragPaths>(), tab.pane().dir()) {
                let mode = if ui.input(|i| i.modifiers.ctrl) { TransferMode::Copy } else { TransferMode::Move };
                app.queue.push(Cmd::Transfer { sources: payload.0.clone(), dest: dir.to_path_buf(), mode });
            } else if resp.dnd_hover_payload::<DragPaths>().is_some() {
                ui.painter().rect_stroke(rect, 7.0, egui::Stroke::new(1.5, accent), egui::StrokeKind::Inside);
            }
        }
        if super::icons::glyph_button(ui, super::icons::Glyph::Plus, "New tab (Ctrl+T)", true).clicked() {
            app.queue.push(Cmd::Run(Action::NewTab));
        }
    });
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max { s.to_string() } else { format!("{}…", s.chars().take(max.saturating_sub(1)).collect::<String>()) }
}
