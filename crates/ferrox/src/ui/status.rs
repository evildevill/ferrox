//! The status bar: counts, selection size, and running jobs with progress and cancel.

use std::sync::atomic::Ordering;

use eframe::egui::{self, RichText};

use super::theme::Palette;
use ferrox_core::format;

use crate::app::FerroxApp;

pub fn show(app: &mut FerroxApp, ui: &mut egui::Ui) {
    let pal = Palette::of(ui.ctx());
    ui.horizontal_centered(|ui| {
        let pane = app.pane();
        let shown = pane.visible.len();
        let mut text = if pane.loading && pane.entries.is_empty() {
            "Loading…".to_string()
        } else if let Some(s) = &pane.search {
            if s.running {
                format!("Searching… {}", format::count(shown, "match", "matches"))
            } else {
                format!("{} in {} items searched", format::count(shown, "match", "matches"), s.scanned)
            }
        } else {
            format::count(shown, "item", "items")
        };
        let sel = pane.selection();
        if !sel.is_empty() {
            let bytes: u64 = sel.iter().map(|e| e.size).sum();
            let dirs = sel.iter().filter(|e| e.is_dir()).count();
            text.push_str(&format!("   ·   {} selected", sel.len()));
            if dirs < sel.len() {
                text.push_str(&format!(" ({})", format::size(bytes)));
            }
        }
        ui.label(RichText::new(text).small().color(pal.text2));

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if !app.settings.show_hidden {
                let hidden = pane.entries.iter().filter(|e| e.is_hidden()).count();
                if hidden > 0 && pane.search.is_none() {
                    ui.label(RichText::new(format!("{hidden} hidden")).small().color(pal.text3)).on_hover_text("Ctrl+H shows hidden files");
                }
            }
            for job in app.jobs.running.iter().filter(|j| j.worth_showing()) {
                if super::icons::icon_button(ui, super::icons::Glyph::Close, "Cancel", true).clicked() {
                    job.handle.cancel();
                }
                let prog = &job.handle.progress;
                let detail = if prog.scanning.load(Ordering::Relaxed) {
                    "counting…".to_string()
                } else {
                    let (db, tb) = (prog.done_bytes.load(Ordering::Relaxed), prog.total_bytes.load(Ordering::Relaxed));
                    if tb > 0 {
                        format!("{} of {}", format::size(db), format::size(tb))
                    } else {
                        format!("{} of {}", prog.done_items.load(Ordering::Relaxed), prog.total_items.load(Ordering::Relaxed))
                    }
                };
                ui.add(egui::ProgressBar::new(prog.fraction()).desired_width(140.0).desired_height(4.0).fill(pal.accent));
                ui.label(RichText::new(format!("{} — {detail}", job.handle.title)).small().color(pal.text2));
            }
        });
    });
}
