//! Updates in the window: a quiet card in the corner when a newer Ferrox is out, and the same
//! status and buttons on the About page. Everything slow happens in `crate::updater`'s threads.

use std::sync::atomic::Ordering;

use eframe::egui::{self, Color32, CornerRadius, RichText, Stroke, vec2};
use ferrox_core::{Location, format};
use ferrox_fs::update::{Install, RELEASES_PAGE, Version};

use super::theme::{self, Palette};
use crate::app::{Cmd, FerroxApp};
use crate::updater::{Event, State};

/// What a button asks for.
#[derive(Clone, PartialEq)]
pub enum Action {
    Check,
    Download,
    Cancel,
    Install,
    Restart,
    ShowFile,
    Open(String),
    Later,
    Skip,
}

/// Moves the updater along and shows its card; call once a frame.
pub fn tick(app: &mut FerroxApp, ctx: &egui::Context) {
    if let Some(Event::Checked { newer, asked }) = app.updater.poll(ctx) {
        app.settings.update_checked_at = crate::updater::now();
        app.queue.push(Cmd::SettingsChanged);
        if asked && newer.is_none() && !matches!(app.updater.state, State::Failed { .. }) {
            app.toast(format!("Ferrox {} is the newest version", Version::current()));
        }
    }
    let settings_open = matches!(app.dialog, Some(super::dialogs::Dialog::Settings));
    let skipped = |v: Version| app.settings.update_skipped == v.to_string();
    let show = match &app.updater.state {
        State::Available(f) => !skipped(f.release.version),
        State::Downloading { .. } | State::Ready { .. } | State::Installing { .. } | State::Installed { .. } => true,
        State::Failed { found: Some(_), .. } => true,
        _ => false,
    };
    if !show || app.updater.dismissed || settings_open {
        return;
    }
    let p = Palette::of(ctx);
    let mut action = None;
    egui::Area::new(egui::Id::unique("ferrox-update-card"))
        .anchor(egui::Align2::RIGHT_BOTTOM, vec2(-20.0, -44.0))
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(theme::solid(p.popup, if p.dark { Color32::from_rgb(0x2A, 0x2A, 0x2D) } else { Color32::WHITE }))
                .stroke(Stroke::new(1.0, p.border))
                .corner_radius(CornerRadius::same(theme::RADIUS + 2))
                .shadow(egui::epaint::Shadow {
                    offset: [0, 8],
                    blur: 24,
                    spread: 0,
                    color: Color32::from_black_alpha(if p.dark { 130 } else { 45 }),
                })
                .inner_margin(egui::Margin::symmetric(16, 14))
                .show(ui, |ui| {
                    ui.set_width(320.0);
                    if let Some(f) = app.updater.found() {
                        ui.label(RichText::new(format!("Ferrox {} is out", f.release.version)).font(theme::strong(14.0)).color(p.text));
                        ui.label(RichText::new(format!("You have {}", Version::current())).size(theme::SMALL).color(p.text3));
                    }
                    ui.add_space(8.0);
                    action = status(ui, app, true);
                });
        });
    if let Some(a) = action {
        apply(app, ctx, a);
    }
}

/// The update's state in a line or two, and the buttons for what can be done next. `card`: the
/// corner card, which also offers Later and Skip.
pub fn status(ui: &mut egui::Ui, app: &FerroxApp, card: bool) -> Option<Action> {
    let p = Palette::of(ui.ctx());
    let mut action = None;
    let line = |ui: &mut egui::Ui, text: &str, color: Color32| {
        ui.add(egui::Label::new(RichText::new(text).size(theme::SMALL + 0.5).color(color)).wrap());
    };
    let mut buttons = |ui: &mut egui::Ui, list: &[(&str, Action, bool)]| {
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            for (text, a, main) in list {
                let b = if *main { super::dialogs::primary(ui, text) } else { egui::Button::new(*text).min_size(vec2(0.0, 30.0)) };
                if ui.add(b).clicked() {
                    action = Some(a.clone());
                }
            }
        });
    };
    let package = |install: &Install| install.label();
    match &app.updater.state {
        State::Idle | State::UpToDate => {
            if matches!(app.updater.state, State::UpToDate) {
                line(ui, "Ferrox is up to date", p.text2);
            }
            buttons(ui, &[("Check for updates", Action::Check, false)]);
        }
        State::Checking(_) => {
            ui.horizontal(|ui| {
                ui.add(egui::Spinner::new().size(14.0));
                line(ui, "Looking for a newer version…", p.text2);
            });
        }
        State::Available(f) => match &f.asset {
            Some(a) => {
                if !card {
                    line(ui, &format!("Ferrox {} is out", f.release.version), p.text);
                }
                line(ui, &format!("The {} for this computer · {}", package(&f.install), format::size(a.size)), p.text3);
                let mut list = vec![("Download", Action::Download, true), ("What's new", Action::Open(f.release.page.clone()), false)];
                if card {
                    list.push(("Later", Action::Later, false));
                }
                buttons(ui, &list);
                if card
                    && ui
                        .add(
                            egui::Label::new(RichText::new("Skip this version").size(theme::SMALL).color(p.text3))
                                .sense(egui::Sense::click()),
                        )
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                {
                    action = Some(Action::Skip);
                }
            }
            None => {
                line(ui, &format!("Ferrox {} is out, but not built for this computer", f.release.version), p.text2);
                buttons(ui, &[("Open the release page", Action::Open(f.release.page.clone()), true)]);
            }
        },
        State::Downloading { progress, .. } => {
            let (done, total) = (progress.done.load(Ordering::Relaxed), progress.total.load(Ordering::Relaxed));
            let t = if total > 0 { done as f32 / total as f32 } else { 0.0 };
            ui.add(egui::ProgressBar::new(t).desired_height(6.0).desired_width(ui.available_width().min(320.0)).fill(p.accent));
            line(ui, &format!("Downloading… {} of {}", format::size(done), format::size(total)), p.text3);
            buttons(ui, &[("Cancel", Action::Cancel, false)]);
        }
        State::Ready { found, .. } => match found.install {
            Install::Portable => {
                line(ui, "Downloaded and checked. Unpack it where you keep Ferrox.", p.text2);
                buttons(ui, &[("Show the file", Action::ShowFile, true)]);
            }
            Install::AppImage(_) => {
                line(ui, "Downloaded and checked", p.text2);
                buttons(ui, &[("Update and restart", Action::Install, true)]);
            }
            _ => {
                line(ui, "Downloaded and checked. Installing asks for your password.", p.text2);
                buttons(ui, &[("Install and restart", Action::Install, true)]);
            }
        },
        State::Installing { .. } => {
            ui.horizontal(|ui| {
                ui.add(egui::Spinner::new().size(14.0));
                line(ui, "Installing…", p.text2);
            });
        }
        State::Installed { restart, .. } => match restart {
            Some(_) => {
                line(ui, "Installed", p.text2);
                buttons(ui, &[("Restart now", Action::Restart, true)]);
            }
            None => buttons(ui, &[("Show the file", Action::ShowFile, true)]),
        },
        State::Failed { found, message } => {
            line(ui, message, Color32::from_rgb(0xD9, 0x4F, 0x4F));
            let page = found.as_ref().map_or(RELEASES_PAGE.to_string(), |f| f.release.page.clone());
            let retry = if found.as_ref().is_some_and(|f| f.asset.is_some()) { Action::Download } else { Action::Check };
            buttons(ui, &[("Try again", retry, true), ("Open the release page", Action::Open(page), false)]);
        }
    }
    action
}

pub fn apply(app: &mut FerroxApp, ctx: &egui::Context, action: Action) {
    match action {
        Action::Check => app.updater.check(ctx, true),
        Action::Download => app.updater.download(ctx),
        Action::Cancel => app.updater.cancel(),
        Action::Install => app.updater.install(ctx),
        Action::Later => app.updater.dismissed = true,
        Action::Skip => {
            if let Some(f) = app.updater.found() {
                app.settings.update_skipped = f.release.version.to_string();
                app.queue.push(Cmd::SettingsChanged);
            }
        }
        Action::Open(url) => {
            if let Err(e) = ferrox_fs::launch::open_url(&url) {
                app.toast(format!("Couldn't open {url}: {e}"));
            }
        }
        Action::ShowFile => {
            let file = match &app.updater.state {
                State::Ready { file, .. } | State::Installed { file, .. } => Some(file.clone()),
                _ => None,
            };
            if let Some(dir) = file.as_ref().and_then(|f| f.parent()) {
                app.dialog = None;
                app.queue.push(Cmd::Go(Location::Dir(dir.to_path_buf())));
                app.toast(format!(
                    "Saved as {}",
                    file.as_ref().and_then(|f| f.file_name()).map(|n| n.to_string_lossy()).unwrap_or_default()
                ));
            }
        }
        Action::Restart => {
            let State::Installed { restart: Some(program), .. } = &app.updater.state else { return };
            let dir = app.pane().dir().map(std::path::Path::to_path_buf);
            match crate::updater::relaunch(program, dir.as_deref()) {
                Ok(()) => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
                Err(e) => app.toast(format!("Couldn't start the new version: {e}. Start Ferrox again to use it.")),
            }
        }
    }
}
