//! The sidebar: Home, your folders, bookmarks, drives with their free space, and the Trash, with
//! Settings at the bottom. Every row is a drop target.

use std::path::{Path, PathBuf};

use eframe::egui::{self, Color32, Rect, Sense, Stroke, StrokeKind, pos2, vec2};
use ferrox_core::Location;
use ferrox_fs::jobs::TransferMode;

use super::DragPaths;
use super::icons::{Glyph, paint_glyph};
use super::theme::{self, Palette};
use crate::actions::Action;
use crate::app::{Cmd, FerroxApp};

const ROW_H: f32 = 32.0;

pub fn show(app: &mut FerroxApp, ui: &mut egui::Ui) {
    let p = Palette::of(ui.ctx());
    let current = app.pane().location.clone();
    let mut cmds = Vec::new();
    let foot = ROW_H + 10.0;
    egui::ScrollArea::vertical().max_height(ui.available_height() - foot).auto_shrink([false, false]).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        let mut places = app.places.user.iter();
        if let Some(home) = places.next() {
            row(ui, &p, Glyph::Home, home.name, Location::Dir(home.path.clone()), &current, None, &mut cmds);
        }
        if places.len() > 0 {
            heading(ui, &p, "Places");
        }
        for f in places {
            let icon = match f.name {
                "Desktop" => Glyph::Desktop,
                "Documents" => Glyph::Documents,
                "Downloads" => Glyph::Downloads,
                "Music" => Glyph::Music,
                "Pictures" => Glyph::Pictures,
                "Videos" => Glyph::Videos,
                _ => Glyph::Folder,
            };
            row(ui, &p, icon, f.name, Location::Dir(f.path.clone()), &current, None, &mut cmds);
        }

        if !app.settings.bookmarks.is_empty() {
            heading(ui, &p, "Bookmarks");
            for b in app.settings.bookmarks.clone() {
                let name = b.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| b.display().to_string());
                let r = row(ui, &p, Glyph::Star, &name, Location::Dir(b.clone()), &current, None, &mut cmds);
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

        heading(ui, &p, "Drives");
        for (m, space) in &app.places.mounts {
            let icon = if m.network {
                Glyph::Network
            } else if m.removable {
                Glyph::Removable
            } else {
                Glyph::Drive
            };
            let usage = space.filter(|s| s.total > 0).map(|s| 1.0 - s.free as f32 / s.total as f32);
            let r = row(ui, &p, icon, &m.label, Location::Dir(m.mount_point.clone()), &current, usage, &mut cmds);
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
        ui.add_space(8.0);
        row(ui, &p, Glyph::Trash, "Trash", Location::Trash, &current, None, &mut cmds);
    });

    ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
        let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::click());
        paint_row(ui, &p, rect, Glyph::Settings, "Settings", false, resp.hovered());
        if resp.clicked() {
            cmds.push(Cmd::Run(Action::Settings));
        }
        ui.painter().hline(rect.x_range(), rect.min.y - 5.0, Stroke::new(1.0, p.divider));
    });
    app.queue.extend(cmds);
}

fn heading(ui: &mut egui::Ui, p: &Palette, text: &str) {
    ui.add_space(10.0);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 18.0), Sense::hover());
    ui.painter().text(pos2(rect.min.x + 10.0, rect.center().y), egui::Align2::LEFT_CENTER, text, theme::body(theme::SMALL), p.text3);
}

fn paint_row(ui: &egui::Ui, p: &Palette, rect: Rect, icon: Glyph, name: &str, selected: bool, hovered: bool) {
    if selected {
        theme::paint_selection(ui.painter(), rect, p, true);
    } else if hovered {
        ui.painter().rect_filled(rect, 4.0, p.hover);
    }
    let y = rect.min.y + ROW_H / 2.0;
    paint_glyph(
        ui.painter(),
        Rect::from_center_size(pos2(rect.min.x + 20.0, y), vec2(16.0, 16.0)),
        icon,
        if selected { p.accent } else { p.text2 },
    );
    let galley = {
        let mut job = egui::text::LayoutJob::simple_singleline(name.to_string(), theme::body(theme::BODY), p.text);
        job.wrap = egui::text::TextWrapping::truncate_at_width((rect.width() - 48.0).max(1.0));
        ui.fonts_mut(|f| f.layout_job(job))
    };
    ui.painter().galley(pos2(rect.min.x + 40.0, y - galley.size().y / 2.0), galley, p.text);
}

#[allow(clippy::too_many_arguments)]
fn row(
    ui: &mut egui::Ui,
    p: &Palette,
    icon: Glyph,
    name: &str,
    loc: Location,
    current: &Location,
    usage: Option<f32>,
    cmds: &mut Vec<Cmd>,
) -> egui::Response {
    let h = if usage.is_some() { ROW_H + 8.0 } else { ROW_H };
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::click());
    let hover_drop = resp.dnd_hover_payload::<DragPaths>().is_some();
    paint_row(ui, p, rect, icon, name, &loc == current, resp.hovered() || hover_drop);
    if hover_drop {
        ui.painter().rect_stroke(rect, 4.0, Stroke::new(1.5, p.accent), StrokeKind::Inside);
    }
    if let Some(u) = usage {
        // A thin bar under the name, as full as the drive.
        let bar = Rect::from_min_size(pos2(rect.min.x + 40.0, rect.max.y - 8.0), vec2(rect.width() - 52.0, 3.0));
        ui.painter().rect_filled(bar, 2.0, p.divider);
        let fill = if u > 0.9 { Color32::from_rgb(0xE0, 0x4F, 0x4F) } else { p.accent };
        ui.painter().rect_filled(Rect::from_min_size(bar.min, vec2(bar.width() * u.clamp(0.0, 1.0), 3.0)), 2.0, fill);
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
