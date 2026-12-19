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
            Page::About => "Ferrox, who makes it, and how to support it.",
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
                    Page::Files => files(ui, s),
                    Page::Locked => locked(ui, s),
                    Page::Advanced => advanced(ui, &p, s),
                    Page::About => open_link = about(ui, &p),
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

fn files(ui: &mut egui::Ui, s: &mut Settings) {
    form::group(ui, |rows| {
        rows.row("Default view", None, |ui| {
            form::segmented(ui, &mut s.view, &[(ViewMode::Details, "Details"), (ViewMode::Grid, "Grid")]);
        });
        rows.row("Show hidden files", None, |ui| form::switch(ui, &mut s.show_hidden));
        rows.row("Folders before files", None, |ui| form::switch(ui, &mut s.sort.folders_first));
    });
    ui.add_space(14.0);
    form::group(ui, |rows| {
        rows.row("Open items with a single click", None, |ui| form::switch(ui, &mut s.single_click_open));
        rows.row("Preview files on hover", Some("Rest the pointer on a file to see inside it"), |ui| {
            form::switch(ui, &mut s.hover_preview)
        });
        rows.row("Ask before moving to the Trash", None, |ui| form::switch(ui, &mut s.confirm_trash));
        rows.row("Reopen my tabs at start", None, |ui| form::switch(ui, &mut s.restore_session));
    });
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

const GITHUB: &str = "https://github.com/evildevill";
const WEBSITE: &str = "https://hackerwasii.com";
const DEV_SITE: &str = "https://wasii.dev";
const PATREON: &str = "https://www.patreon.com/hackerwasii";

/// The About page; returns the link clicked, if any.
fn about(ui: &mut egui::Ui, p: &Palette) -> Option<&'static str> {
    let mut clicked = None;
    hero(ui, p);
    ui.add_space(16.0);

    // The creator, and where to find them.
    ui.label(RichText::new("Creator").font(theme::strong(theme::SMALL)).color(p.text2));
    ui.add_space(4.0);
    form::card(ui, |ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 68.0), Sense::hover());
        let c = pos2(rect.min.x + 14.0 + 22.0, rect.center().y);
        ui.painter().circle_filled(c, 22.0, p.accent);
        ui.painter().circle_stroke(c, 25.0, Stroke::new(1.5, p.accent.gamma_multiply(0.35)));
        paint_glyph(ui.painter(), Rect::from_center_size(c, vec2(22.0, 22.0)), Glyph::Github, Color32::WHITE);
        let x = c.x + 36.0;
        ui.painter().text(pos2(x, rect.center().y - 9.0), egui::Align2::LEFT_CENTER, "evildevill", theme::strong(15.5), p.text);
        ui.painter().text(
            pos2(x, rect.center().y + 11.0),
            egui::Align2::LEFT_CENTER,
            "Designs and builds Ferrox",
            theme::body(theme::SMALL),
            p.text3,
        );
        for (glyph, title, kind, url) in [
            (Glyph::Github, "github.com/evildevill", "GitHub", GITHUB),
            (Glyph::Network, "hackerwasii.com", "Website", WEBSITE),
            (Glyph::Network, "wasii.dev", "Website", DEV_SITE),
        ] {
            if link_row(ui, p, glyph, title, kind, url) {
                clicked = Some(url);
            }
        }
        ui.add_space(4.0);
    });
    ui.add_space(16.0);

    if support(ui, p) {
        clicked = Some(PATREON);
    }
    ui.add_space(14.0);
    ui.vertical_centered(|ui| {
        ui.label(RichText::new("Made with Rust · free and open source under the MIT license").size(theme::SMALL).color(p.text3));
    });
    ui.add_space(4.0);
    clicked
}

/// The app's icon, name and version on an accent-tinted card with faint rings.
fn hero(ui: &mut egui::Ui, p: &Palette) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 132.0), Sense::hover());
    let painter = ui.painter();
    let radius = CornerRadius::same(theme::RADIUS + 4);
    let base = if p.dark { Color32::from_white_alpha(10) } else { Color32::WHITE };
    painter.rect_filled(rect, radius, base);
    painter.rect_filled(rect, radius, p.accent.gamma_multiply(if p.dark { 0.16 } else { 0.09 }));
    // Rings rising from the right edge (cut by it), clear of the rounded corners and the text.
    let rc = pos2(rect.max.x + 6.0, rect.center().y);
    let rings = painter.with_clip_rect(rect.shrink(1.0));
    for (r, a) in [(22.0, 0.30), (38.0, 0.18), (54.0, 0.10)] {
        rings.circle_stroke(rc, r, Stroke::new(1.5, p.accent.gamma_multiply(a)));
    }
    rings.circle_filled(rc, 9.0, p.accent.gamma_multiply(0.35));
    painter.rect_stroke(rect, radius, Stroke::new(1.0, p.accent.gamma_multiply(0.25)), egui::StrokeKind::Inside);

    // The icon, lifted by a soft shadow.
    let icon = Rect::from_min_size(pos2(rect.min.x + 24.0, rect.center().y - 36.0), vec2(72.0, 72.0));
    let shadow =
        egui::epaint::Shadow { offset: [0, 6], blur: 18, spread: 0, color: Color32::from_black_alpha(if p.dark { 90 } else { 40 }) };
    painter.add(shadow.as_shape(icon.shrink(4.0), CornerRadius::same(16)));
    if let Some(tex) = app_icon(ui.ctx()) {
        painter.image(tex.id(), icon, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
    }

    let x = icon.max.x + 20.0;
    painter.text(pos2(x, rect.center().y - 24.0), egui::Align2::LEFT_CENTER, "Ferrox", theme::strong(26.0), p.text);
    painter.text(
        pos2(x, rect.center().y + 2.0),
        egui::Align2::LEFT_CENTER,
        "A fast file manager for Linux that never freezes",
        theme::body(theme::BODY - 0.5),
        p.text2,
    );
    let mut cx = x;
    for (i, text) in
        [format!("Version {}", env!("CARGO_PKG_VERSION")), "MIT License".into(), "Built with Rust".into()].into_iter().enumerate()
    {
        let g = painter.layout_no_wrap(text, theme::strong(11.0), if i == 0 { p.accent } else { p.text2 });
        let chip = Rect::from_min_size(pos2(cx, rect.center().y + 20.0), vec2(g.size().x + 18.0, 22.0));
        let fill = if i == 0 { p.accent.gamma_multiply(0.16) } else { p.hover };
        painter.rect_filled(chip, CornerRadius::same(11), fill);
        painter.galley(pos2(chip.min.x + 9.0, chip.center().y - g.size().y / 2.0), g, p.text);
        cx = chip.max.x + 6.0;
    }
}

/// A link: an icon in a tinted tile, the address, what it is, and an arrow; true when clicked.
fn link_row(ui: &mut egui::Ui, p: &Palette, glyph: Glyph, title: &str, kind: &str, url: &str) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 50.0), Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(url);
    let painter = ui.painter();
    let row = rect.shrink2(vec2(6.0, 2.0));
    if resp.hovered() {
        painter.rect_filled(row, CornerRadius::same(theme::RADIUS_SM), if resp.is_pointer_button_down_on() { p.pressed } else { p.hover });
    }
    painter.hline((rect.min.x + 14.0)..=(rect.max.x - 14.0), rect.min.y, Stroke::new(1.0, p.divider));
    let tile = Rect::from_center_size(pos2(rect.min.x + 14.0 + 16.0, rect.center().y), vec2(32.0, 32.0));
    painter.rect_filled(tile, CornerRadius::same(8), p.accent.gamma_multiply(0.14));
    paint_glyph(painter, tile.shrink(8.0), glyph, p.accent);
    let x = tile.max.x + 12.0;
    painter.text(pos2(x, rect.center().y - 8.0), egui::Align2::LEFT_CENTER, title, theme::body(theme::BODY), p.text);
    painter.text(pos2(x, rect.center().y + 10.0), egui::Align2::LEFT_CENTER, kind, theme::body(theme::SMALL - 0.5), p.text3);
    let arrow = Rect::from_center_size(pos2(rect.max.x - 28.0, rect.center().y), vec2(15.0, 15.0));
    paint_glyph(painter, arrow, Glyph::ExternalLink, if resp.hovered() { p.accent } else { p.text3 });
    resp.clicked()
}

/// The support card: a warm note and the Patreon button; true when the button is clicked.
fn support(ui: &mut egui::Ui, p: &Palette) -> bool {
    let warm = Color32::from_rgb(0xF9, 0x68, 0x54); // Patreon's coral
    let mut clicked = false;
    egui::Frame::new()
        .fill(warm.gamma_multiply(if p.dark { 0.14 } else { 0.08 }))
        .stroke(Stroke::new(1.0, warm.gamma_multiply(0.35)))
        .corner_radius(CornerRadius::same(theme::RADIUS + 4))
        .inner_margin(egui::Margin::same(16))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (badge, _) = ui.allocate_exact_size(vec2(40.0, 40.0), Sense::hover());
                ui.painter().circle_filled(badge.center(), 20.0, warm.gamma_multiply(0.18));
                paint_glyph(ui.painter(), badge.shrink(10.0), Glyph::Heart, warm);
                ui.add_space(6.0);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 3.0;
                    ui.label(RichText::new("Support Ferrox").font(theme::strong(15.0)).color(p.text));
                    ui.label(
                        RichText::new("Ferrox is free. If it makes your day a little easier, you can back its development on Patreon.")
                            .size(theme::SMALL + 0.5)
                            .color(p.text2),
                    );
                });
            });
            ui.add_space(12.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let ink = Color32::WHITE;
                let button = egui::Button::new(RichText::new("Support on Patreon").color(ink).strong())
                    .fill(warm)
                    .stroke(Stroke::NONE)
                    .corner_radius(CornerRadius::same(theme::RADIUS_SM))
                    .min_size(vec2(170.0, 32.0));
                let r = ui.add(button).on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(PATREON);
                clicked = r.clicked();
            });
        });
    clicked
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
