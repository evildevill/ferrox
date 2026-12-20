//! The Settings window: a squarish two-pane sheet, categories on the left and one page of
//! grouped rows on the right, so no page needs scrolling and nothing is buried at the bottom.

use eframe::egui::{self, Align, Color32, CornerRadius, Layout, Rect, RichText, Sense, Stroke, UiBuilder, pos2, vec2};
use ferrox_core::{Settings, Theme, ViewMode};

use super::form;
use super::icons::{Glyph, paint_glyph};
use super::theme::{self, Palette};
use crate::app::{Cmd, FerroxApp};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
enum Page {
    #[default]
    Appearance,
    Window,
    Files,
    Locked,
    Advanced,
    About,
}

impl Page {
    const ALL: [Page; 6] = [Page::Appearance, Page::Window, Page::Files, Page::Locked, Page::Advanced, Page::About];

    fn title(self) -> &'static str {
        match self {
            Page::Appearance => "Appearance",
            Page::Window => "Window",
            Page::Files => "Files",
            Page::Locked => "Locked items",
            Page::Advanced => "Advanced",
            Page::About => "About",
        }
    }

    fn blurb(self) -> &'static str {
        match self {
            Page::Appearance => "Theme, colour and the size of everything.",
            Page::Window => "How the window itself looks.",
            Page::Files => "How folders are shown and items open.",
            Page::Locked => "Files and folders sealed with a PIN.",
            Page::Advanced => "The terminal and where settings live.",
            Page::About => "Version, updates and links.",
        }
    }

    fn glyph(self) -> Glyph {
        match self {
            Page::Appearance => Glyph::Palette,
            Page::Window => Glyph::AppWindow,
            Page::Files => Glyph::Folder,
            Page::Locked => Glyph::Lock,
            Page::Advanced => Glyph::Terminal,
            Page::About => Glyph::Info,
        }
    }
}

const SIDEBAR_W: f32 = 196.0;
const ACCENTS: [[u8; 3]; 6] =
    [[0xF0, 0x6A, 0x2A], [0xE0, 0x4F, 0x4F], [0xE0, 0x5A, 0x8C], [0xA0, 0x6C, 0xE4], [0x3D, 0x84, 0xE6], [0x2E, 0xA0, 0x57]];

/// Draws the window; false once it is closed.
pub fn show(app: &mut FerroxApp, ctx: &egui::Context) -> bool {
    let before = app.settings.clone();
    let page_id = egui::Id::unique("settings-page");
    let mut page = ctx.data(|d| d.get_temp::<Page>(page_id)).unwrap_or_default();
    let p = Palette::of(ctx);
    let screen = ctx.content_rect().size();
    // Roomy where there is room; on a small window (or at a large interface size) it shrinks with it
    // and the page scrolls.
    let size = vec2(720.0f32.min(screen.x - 32.0), 470.0f32.min(screen.y - 32.0)).max(vec2(1.0, 1.0));

    let frame = egui::Frame::popup(&ctx.global_style()).inner_margin(0).corner_radius(theme::RADIUS + 4);
    let backdrop = Color32::from_black_alpha(if p.dark { 120 } else { 60 });
    let mut done = false;
    let mut open_link = None;
    let resp = egui::Modal::new(egui::Id::unique("settings")).frame(frame).backdrop_color(backdrop).show(ctx, |ui| {
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        let side = Rect::from_min_size(rect.min, vec2(SIDEBAR_W, rect.height()));
        let body = Rect::from_min_max(pos2(side.max.x, rect.min.y), rect.max);

        // The sidebar: its own faint tint, out to the window's rounded left edge.
        let r = theme::RADIUS + 4;
        let tint = if p.dark { Color32::from_white_alpha(6) } else { Color32::from_black_alpha(9) };
        ui.painter().rect_filled(side, CornerRadius { nw: r, sw: r, ne: 0, se: 0 }, tint);
        ui.painter().vline(side.max.x, side.y_range(), Stroke::new(1.0, p.divider));
        ui.scope_builder(UiBuilder::new().max_rect(side.shrink2(vec2(12.0, 18.0))).layout(Layout::top_down(Align::Min)), |ui| {
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                ui.label(RichText::new("Settings").font(theme::strong(18.0)).color(p.text));
            });
            ui.add_space(14.0);
            ui.spacing_mut().item_spacing.y = 2.0;
            for pg in Page::ALL {
                if nav_row(ui, &p, pg.glyph(), pg.title(), pg == page).clicked() {
                    page = pg;
                }
            }
            ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                ui.horizontal(|ui| {
                    ui.add_space(8.0);
                    ui.label(RichText::new(format!("Ferrox {}", env!("CARGO_PKG_VERSION"))).size(theme::SMALL).color(p.text3));
                });
            });
        });

        // The page: title, a line on what it holds, its rows, and Done at the bottom right.
        let inner = body.shrink2(vec2(26.0, 22.0));
        ui.scope_builder(UiBuilder::new().max_rect(inner).layout(Layout::top_down(Align::Min)), |ui| {
            ui.label(RichText::new(page.title()).font(theme::strong(20.0)).color(p.text));
            ui.add_space(2.0);
            ui.label(RichText::new(page.blurb()).color(p.text3));
            ui.add_space(14.0);
            let footer_h = 44.0;
            let scroll_h = (ui.available_height() - footer_h).max(60.0);
            egui::ScrollArea::vertical().id_salt(page).max_height(scroll_h).auto_shrink([false, false]).show(ui, |ui| {
                let s = &mut app.settings;
                match page {
                    Page::Appearance => appearance(ui, &p, s),
                    Page::Window => window(ui, s),
                    Page::Files => files(ui, s, &mut app.queue),
                    Page::Locked => locked(ui, s),
                    Page::Advanced => advanced(ui, &p, s),
                    Page::About => {
                        let (link, action) = about(ui, &p, app);
                        open_link = link;
                        if let Some(a) = action {
                            super::update::apply(app, ui.ctx(), a);
                        }
                    }
                }
            });
            let foot = Rect::from_min_max(pos2(inner.min.x, inner.max.y - 32.0), inner.max);
            ui.scope_builder(UiBuilder::new().max_rect(foot).layout(Layout::right_to_left(Align::Center)), |ui| {
                done = ui.add(super::dialogs::primary(ui, "Done")).clicked();
            });
        });
    });
    ctx.data_mut(|d| d.insert_temp(page_id, page));
    if let Some(url) = open_link
        && let Err(e) = ferrox_fs::launch::open_url(url)
    {
        app.queue.push(Cmd::Toast(format!("Couldn't open {url}: {e}")));
    }
    if app.settings != before {
        app.queue.push(Cmd::SettingsChanged);
    }
    !(done || resp.should_close())
}

fn nav_row(ui: &mut egui::Ui, p: &Palette, glyph: Glyph, label: &str, selected: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::click());
    if selected {
        theme::paint_lens(ui.painter(), rect, p, theme::RADIUS_SM);
    } else if resp.hovered() {
        ui.painter().rect_filled(rect, theme::RADIUS_SM, p.hover);
    }
    let y = rect.center().y;
    let ink = if selected { p.accent } else { p.text2 };
    paint_glyph(ui.painter(), Rect::from_center_size(pos2(rect.min.x + 20.0, y), vec2(16.0, 16.0)), glyph, ink);
    let font = if selected { theme::strong(theme::BODY) } else { theme::body(theme::BODY) };
    ui.painter().text(pos2(rect.min.x + 40.0, y), egui::Align2::LEFT_CENTER, label, font, p.text);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

// ── pages ───────────────────────────────────────────────────────────────────────────────────

fn appearance(ui: &mut egui::Ui, p: &Palette, s: &mut Settings) {
    form::group(ui, |rows| {
        rows.row("Theme", None, |ui| {
            form::segmented(ui, &mut s.theme, &[(Theme::System, "System"), (Theme::Light, "Light"), (Theme::Dark, "Dark")]);
        });
        rows.row("Interface size", None, |ui| interface_size(ui, s));
    });
    ui.add_space(14.0);
    form::group(ui, |rows| {
        rows.row("Follow the desktop's accent", Some("Use the colour your desktop is set to"), |ui| {
            form::switch(ui, &mut s.system_accent);
        });
        rows.row("Accent colour", None, |ui| {
            ui.add_enabled_ui(!s.system_accent, |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.spacing_mut().interact_size = vec2(26.0, 22.0);
                ui.color_edit_button_srgb(&mut s.accent).on_hover_text("Any colour");
                for preset in ACCENTS.iter().rev() {
                    let (rect, r) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::click());
                    let c = Color32::from_rgb(preset[0], preset[1], preset[2]);
                    let c = if ui.is_enabled() { c } else { c.gamma_multiply(0.45) };
                    ui.painter().circle_filled(rect.center(), 9.0, c);
                    if s.accent == *preset && !s.system_accent {
                        ui.painter().circle_stroke(rect.center(), 10.5, Stroke::new(1.5, p.text));
                    } else if r.hovered() {
                        ui.painter().circle_stroke(rect.center(), 10.5, Stroke::new(1.0, p.border));
                    }
                    if r.clicked() {
                        s.accent = *preset;
                    }
                }
            });
        });
    });
}

/// Applying the size rescales the whole window, slider included, so doing it while dragging pulls
/// the handle away from the pointer and the value jumps. A drag moves a draft; the size is applied
/// on release (or on a click or key).
fn interface_size(ui: &mut egui::Ui, s: &mut Settings) {
    let draft = egui::Id::unique("settings-ui-scale-draft");
    let mut v = ui.data(|d| d.get_temp::<f32>(draft)).unwrap_or(s.ui_scale);
    let text = format!("{:.0}%", v * 100.0);
    let r = form::slider(ui, &mut v, 0.7..=2.0, 0.05, &text);
    let held = r.is_pointer_button_down_on();
    let commit = r.clicked() || r.drag_stopped() || (r.changed() && !held);
    if commit {
        s.ui_scale = (v * 100.0).round() / 100.0;
    }
    if held && !commit {
        ui.data_mut(|d| d.insert_temp(draft, v));
    } else {
        ui.data_mut(|d| d.remove::<f32>(draft));
    }
}

fn window(ui: &mut egui::Ui, s: &mut Settings) {
    form::group(ui, |rows| {
        rows.row("Transparent window", Some("Let the desktop show through behind Ferrox"), |ui| {
            form::switch(ui, &mut s.translucent);
        });
        rows.row("Transparency", Some("How much of the desktop shows through"), |ui| {
            ui.add_enabled_ui(s.translucent, |ui| {
                let max = (1.0 - Settings::MIN_OPACITY) * 100.0;
                let mut t = ((1.0 - s.opacity) * 100.0).round();
                let text = format!("{t:.0}%");
                if form::slider(ui, &mut t, 0.0..=max, 1.0, &text).changed() {
                    s.opacity = 1.0 - t / 100.0;
                }
            });
        });
    });
    ui.add_space(14.0);
    form::group(ui, |rows| {
        rows.row("Use the desktop's font", Some("Instead of Ferrox's own Inal Sans"), |ui| {
            form::switch(ui, &mut s.desktop_font);
        });
        rows.row("System title bar", Some("Let the window manager draw it · after a restart"), |ui| {
            form::switch(ui, &mut s.system_titlebar);
        });
    });
}

fn files(ui: &mut egui::Ui, s: &mut Settings, queue: &mut Vec<Cmd>) {
    form::group(ui, |rows| {
        rows.row("Default view", None, |ui| {
            form::segmented(ui, &mut s.view, &[(ViewMode::Details, "Details"), (ViewMode::Grid, "Grid")]);
        });
        rows.row("Show hidden files", None, |ui| form::switch(ui, &mut s.show_hidden));
        rows.row("Folders before files", None, |ui| form::switch(ui, &mut s.sort.folders_first));
        rows.row("Scrolling speed", Some("For the mouse wheel and the touchpad"), |ui| {
            let text = format!("{:.1}×", s.scroll_speed);
            form::slider(ui, &mut s.scroll_speed, 0.5..=3.0, 0.1, &text)
        });
    });
    ui.add_space(14.0);
    form::group(ui, |rows| {
        rows.row("Open items with a single click", None, |ui| form::switch(ui, &mut s.single_click_open));
        rows.row("Preview files on hover", Some("Rest the pointer on a file to see inside it"), |ui| {
            form::switch(ui, &mut s.hover_preview)
        });
        rows.row("Open archives like folders", Some("Zip, 7z, rar and tar files open in Ferrox, read-only"), |ui| {
            form::switch(ui, &mut s.open_archives)
        });
        rows.row("Ask before moving to the Trash", None, |ui| form::switch(ui, &mut s.confirm_trash));
        rows.row("Reopen my tabs at start", None, |ui| form::switch(ui, &mut s.restore_session));
    });
    ui.add_space(14.0);
    form::group(ui, |rows| default_manager(rows, s, queue));
}

/// Whether Ferrox opens folders, and the program that does: looked up off the window's thread
/// (asking `xdg-mime` takes a moment), once each time Settings opens.
#[derive(Clone)]
struct Opener {
    ours: bool,
    name: String,
}

fn opener_id() -> egui::Id {
    egui::Id::unique("settings-default-file-manager")
}

fn opener(ctx: &egui::Context) -> Option<Opener> {
    let id = opener_id();
    if let Some(o) = ctx.data(|d| d.get_temp::<Option<Opener>>(id)).flatten() {
        return Some(o);
    }
    let rx = ctx.data(|d| d.get_temp::<Option<crossbeam_channel::Receiver<Opener>>>(id.with("rx"))).flatten();
    match rx {
        Some(rx) => match rx.try_recv() {
            Ok(o) => {
                ctx.data_mut(|d| {
                    d.insert_temp(id, Some(o.clone()));
                    d.remove_temp::<Option<crossbeam_channel::Receiver<Opener>>>(id.with("rx"));
                });
                return Some(o);
            }
            Err(_) => ctx.request_repaint_after(std::time::Duration::from_millis(50)),
        },
        None => {
            let (tx, rx) = crossbeam_channel::bounded(1);
            let c = ctx.clone();
            std::thread::spawn(move || {
                use ferrox_fs::default_app as d;
                let current = d::current();
                let ours = d::is_default_id(current.as_deref());
                let name = current.map(|c| d::display_name(&c)).unwrap_or_default();
                let _ = tx.send(Opener { ours, name });
                c.request_repaint();
            });
            ctx.data_mut(|d| d.insert_temp(id.with("rx"), Some(rx)));
        }
    }
    None
}

/// Forgets what was looked up, so it is asked again.
pub fn forget_opener(ctx: &egui::Context) {
    ctx.data_mut(|d| d.remove_temp::<Option<Opener>>(opener_id()));
}

fn default_manager(rows: &mut form::Rows<'_>, s: &mut Settings, queue: &mut Vec<Cmd>) {
    let ctx = rows.ui.ctx().clone();
    let Some(o) = opener(&ctx) else {
        rows.row("Default file manager", Some("Checking…"), |ui| ui.add(egui::Spinner::new().size(14.0)));
        return;
    };
    if o.ours {
        let back = s.previous_file_manager.clone();
        let label = match &back {
            Some(id) => format!("Use {} instead", ferrox_fs::default_app::display_name(id)),
            None => "Stop using Ferrox".to_string(),
        };
        let undo = rows.row("Default file manager", Some("Ferrox opens folders, and shows apps' files in their folders"), |ui| {
            ui.button(label).clicked()
        });
        if undo {
            match ferrox_fs::default_app::restore(back.as_deref()) {
                Ok(()) => {
                    s.previous_file_manager = None;
                    queue.push(Cmd::ShowInFolderService(false));
                    queue.push(Cmd::Toast("Folders open with your previous file manager again".into()));
                }
                Err(e) => queue.push(Cmd::Toast(format!("Couldn't change it: {e}"))),
            }
            forget_opener(&ctx);
        }
    } else {
        let detail = if o.name.is_empty() {
            "Open folders with Ferrox from the desktop, other apps and xdg-open".to_string()
        } else {
            format!("Folders open in {} now", o.name)
        };
        let make = rows.row("Default file manager", Some(&detail), |ui| ui.add(super::dialogs::primary(ui, "Make default")).clicked());
        if make {
            let exe = ferrox_fs::default_app::this_program();
            match exe.ok_or_else(|| "can't tell where Ferrox is".to_string()).and_then(|e| ferrox_fs::default_app::make_default(&e)) {
                Ok(previous) => {
                    if previous.is_some() {
                        s.previous_file_manager = previous;
                    }
                    queue.push(Cmd::ShowInFolderService(true));
                    queue.push(Cmd::Toast("Ferrox now opens your folders".into()));
                }
                Err(e) => queue.push(Cmd::Toast(format!("Couldn't make Ferrox the default: {e}"))),
            }
            forget_opener(&ctx);
        }
    }
}

fn locked(ui: &mut egui::Ui, s: &mut Settings) {
    form::group(ui, |rows| {
        rows.row("Lock again after", Some("An opened locked item locks itself when unused this long"), |ui| {
            ui.add(egui::DragValue::new(&mut s.relock_minutes).range(1..=120).suffix(" min"));
        });
        rows.row("Hide names of locked items", Some("Give locked files random names, so not even the name shows without the PIN"), |ui| {
            form::switch(ui, &mut s.hide_locked_names);
        });
    });
}

fn advanced(ui: &mut egui::Ui, p: &Palette, s: &mut Settings) {
    form::group(ui, |rows| {
        rows.row("Terminal", Some("The command Open in Terminal runs"), |ui| {
            ui.add(
                egui::TextEdit::singleline(&mut s.terminal)
                    .align(egui::Align2::LEFT_CENTER)
                    .hint_text("detect automatically")
                    .desired_width(170.0),
            );
        });
    });
    ui.add_space(14.0);
    let path = Settings::default_path();
    form::group(ui, |rows| {
        rows.custom(|ui| {
            ui.label(RichText::new("Settings file").color(p.text));
            ui.add(
                egui::Label::new(RichText::new(path.display().to_string()).monospace().size(11.5).color(p.text3)).wrap().selectable(true),
            );
        });
    });
}

// ── about ───────────────────────────────────────────────────────────────────────────────────

const SOURCE: &str = "https://github.com/evildevill/ferrox";
const GITHUB: &str = "https://github.com/evildevill";
const WEBSITE: &str = "https://hackerwasii.com";
const DEV_SITE: &str = "https://wasii.dev";
const PATREON: &str = "https://www.patreon.com/hackerwasii";

/// The About page: the app, its updates and its links, in the plain rows the other pages use.
/// Returns the link clicked and the update button pressed, if any.
fn about(ui: &mut egui::Ui, p: &Palette, app: &mut FerroxApp) -> (Option<&'static str>, Option<super::update::Action>) {
    let mut clicked = None;
    let mut action = None;
    ui.add_space(6.0);
    ui.vertical_centered(|ui| {
        if let Some(tex) = app_icon(ui.ctx()) {
            ui.add(egui::Image::new(&tex).fit_to_exact_size(vec2(64.0, 64.0)));
        }
        ui.add_space(8.0);
        ui.label(RichText::new("Ferrox").font(theme::strong(20.0)).color(p.text));
        ui.label(RichText::new(format!("Version {}", env!("CARGO_PKG_VERSION"))).size(theme::SMALL).color(p.text3));
    });
    ui.add_space(14.0);

    form::section(ui, "Updates", |rows| {
        rows.custom(|ui| {
            ui.set_width(ui.available_width());
            action = super::update::status(ui, app, false);
            if app.settings.update_checked_at > 0 && !app.updater.busy() {
                let when = ferrox_core::format::date(app.settings.update_checked_at * 1000);
                ui.label(RichText::new(format!("Last checked {}", when.to_lowercase())).size(theme::SMALL).color(p.text3));
            }
        });
        rows.row("Check automatically", Some("Once a day, from Ferrox's releases on GitHub"), |ui| {
            form::switch(ui, &mut app.settings.check_updates)
        });
    });
    ui.add_space(10.0);
    form::section(ui, "Links", |rows| {
        for (label, text, url) in [
            ("Source code", "github.com/evildevill/ferrox", SOURCE),
            ("Creator", "github.com/evildevill", GITHUB),
            ("Website", "hackerwasii.com", WEBSITE),
            ("Developer", "wasii.dev", DEV_SITE),
            ("Support Ferrox", "patreon.com/hackerwasii", PATREON),
        ] {
            if rows.row(label, None, |ui| link(ui, p, text, url)) {
                clicked = Some(url);
            }
        }
    });
    ui.add_space(12.0);
    ui.vertical_centered(|ui| {
        ui.label(RichText::new("Free and open source · MIT License · Made with Rust").size(theme::SMALL).color(p.text3));
    });
    ui.add_space(4.0);
    (clicked, action)
}

/// A quiet link: its text and an arrow, in the accent on hover. True when clicked.
fn link(ui: &mut egui::Ui, p: &Palette, text: &str, url: &str) -> bool {
    let font = theme::body(theme::SMALL + 0.5);
    let galley = ui.painter().layout_no_wrap(text.to_string(), font, p.text2);
    let (rect, resp) = ui.allocate_exact_size(vec2(galley.size().x + 20.0, 24.0), Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(url);
    let color = if resp.hovered() { p.accent } else { p.text2 };
    ui.painter().galley_with_override_text_color(pos2(rect.min.x, rect.center().y - galley.size().y / 2.0), galley, color);
    let arrow = Rect::from_center_size(pos2(rect.max.x - 6.0, rect.center().y), vec2(12.0, 12.0));
    paint_glyph(ui.painter(), arrow, Glyph::ExternalLink, if resp.hovered() { p.accent } else { p.text3 });
    resp.clicked()
}

/// Ferrox's icon as a texture, made once.
fn app_icon(ctx: &egui::Context) -> Option<egui::TextureHandle> {
    let id = egui::Id::unique("about-app-icon");
    if let Some(tex) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)) {
        return Some(tex);
    }
    let icon = crate::integrate::window_icon()?;
    let image = egui::ColorImage::from_rgba_unmultiplied([icon.width as usize, icon.height as usize], &icon.rgba);
    let tex = ctx.load_texture("about-app-icon", image, egui::TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(id, tex.clone()));
    Some(tex)
}
