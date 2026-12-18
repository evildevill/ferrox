//! Places, bookmarks and devices. Every row is a drop target.

use std::path::{Path, PathBuf};

use eframe::egui::{self, RichText, Sense, vec2};
use ferrox_core::Location;
use ferrox_fs::jobs::TransferMode;

use super::DragPaths;
use super::icons::{Glyph, paint_glyph};
use crate::app::{Cmd, FerroxApp};

pub fn show(app: &mut FerroxApp, ui: &mut egui::Ui) {
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        let current = app.pane().location.clone();
        let accent = super::theme::accent(&app.settings);
        let mut cmds = Vec::new();

        heading(ui, "Places");
        for f in &app.places.user {
            let icon = match f.name {
                "Home" => Glyph::Home,
                "Desktop" => Glyph::Desktop,
                "Documents" => Glyph::Documents,
                "Downloads" => Glyph::Downloads,
                "Music" => Glyph::Music,
                "Pictures" => Glyph::Pictures,
                "Videos" => Glyph::Videos,
                _ => Glyph::Folder,
            };
            row(ui, icon, f.name, Location::Dir(f.path.clone()), &current, accent, None, &mut cmds);
        }
        row(ui, Glyph::Trash, "Trash", Location::Trash, &current, accent, None, &mut cmds);

        if !app.settings.bookmarks.is_empty() {
            heading(ui, "Bookmarks");
            for b in app.settings.bookmarks.clone() {
                let name = b.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| b.display().to_string());
                let r = row(ui, Glyph::Star, &name, Location::Dir(b.clone()), &current, accent, None, &mut cmds);
                r.on_hover_text(b.display().to_string()).context_menu(|ui| {
                    if ui.button("Remove bookmark").clicked() {
                        cmds.push(Cmd::ToggleBookmark(b.clone()));
                        ui.close();
                    }
                    if ui.button("Open in new tab").clicked() {
                        cmds.push(Cmd::OpenInNewTab(b.clone()));
                        ui.close();
                    }
                });
            }
        }

        heading(ui, "Devices");
        for (m, space) in &app.places.mounts {
            let icon = if m.network {
                Glyph::Network
            } else if m.removable {
                Glyph::Removable
            } else {
                Glyph::Drive
            };
            let usage = space.filter(|s| s.total > 0).map(|s| 1.0 - s.free as f32 / s.total as f32);
            let r = row(ui, icon, &m.label, Location::Dir(m.mount_point.clone()), &current, accent, usage, &mut cmds);
            let tip = match space {
                Some(s) => format!(
                    "{}\n{} free of {}\n{} ({})",
                    m.mount_point.display(),
                    ferrox_core::format::size(s.free),
                    ferrox_core::format::size(s.total),
                    m.device,
                    m.fs_type
                ),
                None => format!("{}\n{} ({})", m.mount_point.display(), m.device, m.fs_type),
            };
            r.on_hover_text(tip);
        }
        app.queue.extend(cmds);
    });
}

fn heading(ui: &mut egui::Ui, text: &str) {
    ui.add_space(8.0);
    ui.label(RichText::new(text).small().strong().color(ui.visuals().weak_text_color()));
    ui.add_space(2.0);
}

#[allow(clippy::too_many_arguments)]
fn row(
    ui: &mut egui::Ui,
    icon: Glyph,
    name: &str,
    loc: Location,
    current: &Location,
    accent: egui::Color32,
    usage: Option<f32>,
    cmds: &mut Vec<Cmd>,
) -> egui::Response {
    let h = if usage.is_some() { 38.0 } else { 28.0 };
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::click());
    let selected = &loc == current;
    let hover_drop = resp.dnd_hover_payload::<DragPaths>().is_some() && loc.dir().is_some();
    let visuals = ui.visuals();
    if selected {
        ui.painter().rect_filled(rect, 6.0, visuals.selection.bg_fill);
    } else if resp.hovered() || hover_drop {
        ui.painter().rect_filled(rect, 6.0, visuals.faint_bg_color);
    }
    if hover_drop {
        ui.painter().rect_stroke(rect, 6.0, egui::Stroke::new(1.5, accent), egui::StrokeKind::Inside);
    }
    let text_y = rect.min.y + 14.0;
    let icon_rect = egui::Rect::from_center_size(egui::pos2(rect.min.x + 18.0, text_y), vec2(16.0, 16.0));
    paint_glyph(ui.painter(), icon_rect, icon, if selected { visuals.strong_text_color() } else { accent });
    ui.painter().text(
        egui::pos2(rect.min.x + 36.0, text_y),
        egui::Align2::LEFT_CENTER,
        name,
        egui::FontId::proportional(14.0),
        visuals.text_color(),
    );
    if let Some(u) = usage {
        let bar = egui::Rect::from_min_size(egui::pos2(rect.min.x + 36.0, rect.max.y - 10.0), vec2(rect.width() - 46.0, 4.0));
        ui.painter().rect_filled(bar, 2.0, visuals.faint_bg_color.gamma_multiply(1.6));
        let fill = if u > 0.9 { egui::Color32::from_rgb(0xD6, 0x45, 0x45) } else { accent };
        ui.painter().rect_filled(egui::Rect::from_min_size(bar.min, vec2(bar.width() * u.clamp(0.0, 1.0), 4.0)), 2.0, fill);
    }

    if resp.clicked() {
        cmds.push(Cmd::Go(loc.clone()));
    }
    if resp.middle_clicked()
        && let Some(d) = loc.dir()
    {
        cmds.push(Cmd::OpenInNewTab(d.clone()));
    }
    if let (Some(drop), Some(dir)) = (resp.dnd_release_payload::<DragPaths>(), loc.dir()) {
        cmds.push(drop_cmd(ui, &drop.0, dir));
    } else if let (Some(drop), Location::Trash) = (resp.dnd_release_payload::<DragPaths>(), &loc) {
        cmds.push(Cmd::Job(ferrox_fs::jobs::JobSpec::Trash(drop.0.clone())));
    }
    resp
}

fn drop_cmd(ui: &egui::Ui, sources: &[PathBuf], dir: &Path) -> Cmd {
    let mode = if ui.input(|i| i.modifiers.ctrl) { TransferMode::Copy } else { TransferMode::Move };
    Cmd::Transfer { sources: sources.to_vec(), dest: dir.to_path_buf(), mode }
}
