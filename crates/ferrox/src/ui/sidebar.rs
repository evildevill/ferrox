//! The sidebar: Home, your folders, bookmarks, connected devices (phones, cameras, USB drives…),
//! drives with their free space, and the Trash, with Settings at the bottom. Every row is a drop
//! target.

use std::path::PathBuf;

use eframe::egui::{self, Color32, Pos2, Rect, Sense, Stroke, pos2, vec2};
use ferrox_core::Location;
use ferrox_fs::devices::Device;
use ferrox_fs::places::Space;

use super::DragPaths;
use super::icons::{Glyph, paint_glyph};
use super::theme::{self, Palette};
use crate::actions::Action;
use crate::app::{Cmd, FerroxApp};

const ROW_H: f32 = 32.0;

pub fn show(app: &mut FerroxApp, ui: &mut egui::Ui) {
    let p = Palette::of(ui.ctx());
    let storage_open = app.tab().storage.is_some();
    // On the Storage page no folder is where you are.
    let current = if storage_open { Location::Dir(PathBuf::new()) } else { app.pane().location.clone() };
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
                    super::menus::frame(ui, 220.0);
                    super::menus::command(ui, Some(Glyph::NewTab), "Open in new tab", Cmd::OpenInNewTab(b.clone()), &mut cmds);
                    super::menus::command(ui, Some(Glyph::Delete), "Remove bookmark", Cmd::ToggleBookmark(b.clone()), &mut cmds);
                });
            }
        }

        if !app.places.devices.is_empty() {
            heading(ui, &p, "Devices");
            for (d, space) in &app.places.devices {
                let busy = app.places.busy.get(&d.key).copied();
                device_row(ui, &p, d, *space, busy, &current, &mut cmds);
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
            let r = row(ui, &p, icon, &m.label, Location::Dir(m.mount_point.clone()), &current, space.and_then(usage), &mut cmds);
            // The free-space line and bar: what fills this drive.
            if space.is_some_and(|s| s.total > 0) {
                let area = Rect::from_min_max(pos2(r.rect.min.x + 34.0, r.rect.min.y + ROW_H - 8.0), r.rect.max);
                let a = ui.interact(area, r.id.with("usage"), Sense::click());
                if a.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    ui.painter().rect_stroke(
                        area.shrink(1.0),
                        theme::RADIUS_SM,
                        Stroke::new(1.0, p.accent.gamma_multiply(0.6)),
                        egui::StrokeKind::Inside,
                    );
                }
                if a.on_hover_text("See what's using the space").clicked() {
                    cmds.push(Cmd::OpenStorage(Some(m.mount_point.clone())));
                }
            }
            let tip = match space {
                Some(s) => format!(
                    "{}\n{} free of {} · {}",
                    m.label,
                    ferrox_core::format::size(s.free),
                    ferrox_core::format::size(s.total),
                    m.fs_type
                ),
                None => format!("{}\n{}", m.label, m.fs_type),
            };
            r.on_hover_text(tip);
        }
        ui.add_space(8.0);
        row(ui, &p, Glyph::Trash, "Trash", Location::Trash, &current, None, &mut cmds);
        let r = detail_row(ui, &p, Glyph::Storage, "Storage", storage_open, None, 0.0);
        if r.on_hover_text("What fills your disk, what's new this week, and what can be cleaned up").clicked() {
            cmds.push(Cmd::OpenStorage(None));
        }
    });

    ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
        let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::click());
        paint_row(ui, &p, rect, Glyph::Settings, "Settings", false, resp.hovered(), 0.0);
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

#[allow(clippy::too_many_arguments)]
fn paint_row(ui: &egui::Ui, p: &Palette, rect: Rect, icon: Glyph, name: &str, selected: bool, hovered: bool, trail: f32) {
    if selected {
        theme::paint_lens(ui.painter(), rect, p, theme::RADIUS_SM);
    } else if hovered {
        ui.painter().rect_filled(rect, theme::RADIUS_SM, p.hover);
    }
    let y = rect.min.y + ROW_H / 2.0;
    paint_glyph(ui.painter(), Rect::from_center_size(pos2(rect.min.x + 20.0, y), vec2(16.0, 16.0)), icon, p.accent);
    let galley = {
        let mut job = egui::text::LayoutJob::simple_singleline(name.to_string(), theme::body(theme::BODY), p.text);
        job.wrap = egui::text::TextWrapping::truncate_at_width((rect.width() - 48.0 - trail).max(1.0));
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
    detail: Option<Detail>,
    cmds: &mut Vec<Cmd>,
) -> egui::Response {
    let resp = detail_row(ui, p, icon, name, &loc == current, detail, 0.0);
    if resp.clicked() {
        cmds.push(Cmd::Go(loc.clone()));
    }
    if resp.middle_clicked()
        && let Some(d) = loc.dir()
    {
        cmds.push(Cmd::OpenInNewTab(d.clone()));
    }
    let drop = match &loc {
        Location::Trash => super::dnd::trash_target(ui, &resp, resp.rect, 4.0),
        _ => loc.dir().and_then(|dir| super::dnd::target(ui, &resp, resp.rect, 4.0, super::dnd::Glow::Fill, dir, name).drop),
    };
    cmds.extend(drop);
    resp
}

/// A row with an optional second line (and bar) under the name; `trail` keeps room on the right
/// of the name for a button.
fn detail_row(
    ui: &mut egui::Ui,
    p: &Palette,
    icon: Glyph,
    name: &str,
    selected: bool,
    detail: Option<Detail>,
    trail: f32,
) -> egui::Response {
    let h = match &detail {
        Some(Detail { used: Some(_), .. }) => ROW_H + 22.0,
        Some(_) => ROW_H + 12.0,
        None => ROW_H,
    };
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::click());
    let hover_drop = resp.dnd_hover_payload::<DragPaths>().is_some();
    paint_row(ui, p, rect, icon, name, selected, resp.hovered() || hover_drop, trail);
    if let Some(d) = detail {
        // Under the name: a line in words, then (for a drive) a bar as full as it is.
        let x = rect.min.x + 40.0;
        let width = (rect.width() - 52.0).max(1.0);
        let galley = {
            let mut job = egui::text::LayoutJob::simple_singleline(d.text, theme::body(theme::SMALL - 0.5), p.text3);
            job.wrap = egui::text::TextWrapping::truncate_at_width(width);
            ui.fonts_mut(|f| f.layout_job(job))
        };
        ui.painter().galley(pos2(x, rect.min.y + ROW_H - 6.0), galley, p.text3);
        if let Some(used) = d.used {
            let bar = Rect::from_min_size(pos2(x, rect.max.y - 10.0), vec2(width, 4.0));
            let track = if p.dark { Color32::from_white_alpha(22) } else { Color32::from_black_alpha(18) };
            ui.painter().rect_filled(bar, 2.0, track);
            let used = used.clamp(0.0, 1.0);
            let fill = if used > 0.9 { Color32::from_rgb(0xE0, 0x4F, 0x4F) } else { p.accent };
            ui.painter().rect_filled(Rect::from_min_size(bar.min, vec2((bar.width() * used).max(4.0), 4.0)), 2.0, fill);
        }
    }
    resp
}

/// A connected device: opens (mounting first if needed) on click, ejects from its button, takes
/// dropped files as copies, and has a menu.
fn device_row(
    ui: &mut egui::Ui,
    p: &Palette,
    d: &Device,
    space: Option<Space>,
    busy: Option<&'static str>,
    current: &Location,
    cmds: &mut Vec<Cmd>,
) {
    let icon = super::icons::device_glyph(d.kind);
    let can_remove = d.mounted() && (d.can_unmount || d.can_eject) && busy.is_none();
    let detail = match (busy, space.and_then(usage)) {
        (Some(b), _) => Detail { text: b.to_string(), used: None },
        (None, Some(u)) => u,
        (None, None) if d.mounted() => Detail { text: d.kind.label().to_string(), used: None },
        (None, None) => Detail { text: "Not open · click to open".to_string(), used: None },
    };
    let selected = d.path.as_deref().is_some_and(|root| current.dir().is_some_and(|c| c.starts_with(root)));
    let resp = detail_row(ui, p, icon, &d.name, selected, Some(detail), if can_remove { 26.0 } else { 0.0 });

    // The eject button, on the name's line.
    let mut eject_clicked = false;
    if can_remove {
        let c = pos2(resp.rect.max.x - 16.0, resp.rect.min.y + ROW_H / 2.0);
        let hit = Rect::from_center_size(c, vec2(24.0, 24.0));
        let b = ui.interact(hit, resp.id.with("eject"), Sense::click());
        if b.hovered() {
            ui.painter().rect_filled(hit, theme::RADIUS_SM, p.pressed);
        }
        paint_eject(ui.painter(), c, if b.hovered() { p.text } else { p.text2 });
        let tip = if d.can_eject { "Eject: safe to unplug afterwards" } else { "Unmount" };
        eject_clicked = b.on_hover_text(tip).clicked();
        if eject_clicked {
            cmds.push(Cmd::UnmountDevice { device: d.clone(), eject: true });
        }
    }

    if resp.clicked() && !eject_clicked && busy.is_none() {
        cmds.push(Cmd::OpenDevice { device: d.clone(), new_tab: false });
    }
    if resp.middle_clicked() && busy.is_none() {
        cmds.push(Cmd::OpenDevice { device: d.clone(), new_tab: true });
    }
    // Onto a device, files are copied (Shift moves): it is a different disk, and a phone is no
    // place to lose the only copy of something.
    if let Some(dir) = &d.path {
        cmds.extend(super::dnd::target(ui, &resp, resp.rect, 4.0, super::dnd::Glow::Fill, dir, &d.name).drop);
    }

    let tip = match &d.path {
        Some(_) => format!("{}\n{}", d.name, d.kind.label()),
        None => format!("{}\nNot open yet: click to open it", d.kind.label()),
    };
    resp.on_hover_text(tip).context_menu(|ui| {
        super::menus::frame(ui, 230.0);
        let busy = busy.is_some();
        if !busy && (d.mounted() || d.can_mount) {
            super::menus::command(ui, Some(Glyph::FolderOpen), "Open", Cmd::OpenDevice { device: d.clone(), new_tab: false }, cmds);
            super::menus::command(ui, Some(Glyph::NewTab), "Open in new tab", Cmd::OpenDevice { device: d.clone(), new_tab: true }, cmds);
        }
        if let Some(path) = &d.path {
            super::menus::command(ui, Some(Glyph::Info), "Properties", Cmd::Properties(vec![path.clone()]), cmds);
        }
        if !busy && d.mounted() {
            super::menus::separator(ui);
            if d.can_eject {
                super::menus::command(ui, None, "Eject (safe to unplug)", Cmd::UnmountDevice { device: d.clone(), eject: true }, cmds);
            }
            if d.can_unmount {
                super::menus::command(ui, None, "Unmount", Cmd::UnmountDevice { device: d.clone(), eject: false }, cmds);
            }
        }
    });
}

/// The eject symbol: a triangle over a bar.
fn paint_eject(painter: &egui::Painter, c: Pos2, color: Color32) {
    let tri = vec![pos2(c.x, c.y - 5.5), pos2(c.x + 5.5, c.y + 1.0), pos2(c.x - 5.5, c.y + 1.0)];
    painter.add(egui::Shape::convex_polygon(tri, color, Stroke::NONE));
    painter.rect_filled(Rect::from_min_max(pos2(c.x - 5.5, c.y + 3.0), pos2(c.x + 5.5, c.y + 5.0)), 1.0, color);
}

/// "56 GB free of 500 GB" and how full, when the size is known.
fn usage(s: Space) -> Option<Detail> {
    (s.total > 0).then(|| Detail {
        used: Some(1.0 - s.free as f32 / s.total as f32),
        text: format!("{} free of {}", ferrox_core::format::size(s.free), ferrox_core::format::size(s.total)),
    })
}

/// A row's second line, and how full a bar under it is (if it has one).
struct Detail {
    text: String,
    used: Option<f32>,
}
