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
        if !pane.selected.is_empty() {
            // Counted again only when the selection or the folder changes: in a big folder the
            // count walks every row, too much for every frame of a drag.
            let key = (pane.selected.revision(), pane.entries.len(), pane.visible.len());
            let id = egui::Id::unique(("selection-summary", pane.id));
            // While a box sweeps over rows the selection changes every frame: then only the count
            // (which is free), and the size once the button is let go.
            let sweeping = ui.input(|i| i.pointer.primary_down());
            let cached = ui.ctx().data(|d| d.get_temp::<((u64, usize, usize), (usize, u64, usize))>(id));
            let (count, bytes, dirs) = match cached {
                Some((k, summary)) if k == key => summary,
                _ if sweeping => (pane.selected.len(), 0, pane.selected.len()),
                _ => {
                    let sel = pane.selection();
                    let summary = (sel.len(), sel.iter().map(|e| e.size).sum(), sel.iter().filter(|e| e.is_dir()).count());
                    ui.ctx().data_mut(|d| d.insert_temp(id, (key, summary)));
                    summary
                }
            };
            text.push_str(&format!("   ·   {count} selected"));
            if dirs < count {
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
