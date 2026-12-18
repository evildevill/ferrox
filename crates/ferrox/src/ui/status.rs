//! The status bar: counts, selection size, and running jobs with progress and cancel.

use std::sync::atomic::Ordering;

use eframe::egui::{self, RichText};
use ferrox_core::format;

use crate::app::FerroxApp;

pub fn show(app: &mut FerroxApp, ui: &mut egui::Ui) {
    ui.horizontal(|ui| {
        ui.set_height(22.0);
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
            text.push_str(&format!(" · {} selected", sel.len()));
            if dirs < sel.len() {
                text.push_str(&format!(" ({})", format::size(bytes)));
            }
        }
        ui.label(RichText::new(text).small());

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if !app.settings.show_hidden {
                let hidden = pane.entries.iter().filter(|e| e.is_hidden()).count();
                if hidden > 0 && pane.search.is_none() {
                    ui.label(RichText::new(format!("{hidden} hidden")).small().weak()).on_hover_text("Ctrl+H shows hidden files");
                }
            }
            for job in app.jobs.running.iter().filter(|j| j.worth_showing()) {
                if super::icons::glyph_button(ui, super::icons::Glyph::Close, "Cancel", true).clicked() {
                    job.handle.cancel();
                }
                let p = &job.handle.progress;
                let detail = if p.scanning.load(Ordering::Relaxed) {
                    "counting…".to_string()
                } else {
                    let (db, tb) = (p.done_bytes.load(Ordering::Relaxed), p.total_bytes.load(Ordering::Relaxed));
                    if tb > 0 {
                        format!("{} of {}", format::size(db), format::size(tb))
                    } else {
                        format!("{} of {}", p.done_items.load(Ordering::Relaxed), p.total_items.load(Ordering::Relaxed))
                    }
                };
                ui.add(egui::ProgressBar::new(p.fraction()).desired_width(140.0).desired_height(10.0));
                ui.label(RichText::new(format!("{} — {detail}", job.handle.title)).small());
            }
        });
    });
}
