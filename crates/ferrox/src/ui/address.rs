//! Suggestions under the location bar while a path is typed.
//!
//! What is typed splits at its last `/` into a folder and the start of a name: the folder's entries
//! that match are offered, folders first. Before any `/` the open folder is used, together with the
//! places in the sidebar (home folders, bookmarks, devices). Each folder is read once per edit by a
//! worker, so a slow phone or network share never holds up typing.
//!
//! Keys: the best match shows greyed after the cursor and Tab or → takes it (a folder gets its `/`,
//! so Tab, Tab, Tab walks down a tree); ↑ ↓ choose; Enter opens the chosen or typed path; Escape
//! closes the list, and a second Escape leaves the field.

use std::collections::HashMap;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crossbeam_channel::Receiver;
use eframe::egui::{self, Event, EventFilter, Id, Key, LayerId, Order, Rect, Sense, Stroke, pos2, text::LayoutJob, vec2};
use ferrox_core::Location;

use super::icons::{self, Glyph, paint_glyph};
use super::theme::{self, Palette};
use crate::app::{Cmd, FerroxApp};

/// Names read from one folder; more than this many are not offered.
const MAX_LISTED: usize = 20_000;
const MAX_SHOWN: usize = 60;
const VISIBLE_ROWS: f32 = 8.0;
const ROW_H: f32 = 30.0;

/// One folder's entries: name and whether it is a folder.
type Listing = Arc<Vec<(String, bool)>>;

/// The suggestion list's state for one edit of the location bar.
#[derive(Default)]
pub struct Suggest {
    listings: HashMap<PathBuf, Listing>,
    pending: HashMap<PathBuf, Receiver<Listing>>,
    /// The text the suggestions below were made for (`None`: make them again).
    made_for: Option<String>,
    items: Vec<Item>,
    /// Chosen with ↑ ↓ or the pointer; `None` is the typed text.
    selected: Option<usize>,
    /// Escape hid the list; it comes back when the text changes.
    dismissed: bool,
    /// Whether the list was showing last frame (keys go to it only then).
    open: bool,
    /// The text when editing began: nothing is suggested until it is changed.
    start: String,
}

#[derive(Clone, Debug, PartialEq)]
struct Item {
    /// The whole field text once this is taken.
    insert: String,
    name: String,
    /// The part of `name` that matched, emphasised.
    matched: Range<usize>,
    tier: u8,
    is_dir: bool,
    path: PathBuf,
    /// Places show their icon and where they are.
    place: Option<(Glyph, String)>,
}

impl Suggest {
    /// Begins an edit that starts with `text`.
    pub fn begin(&mut self, text: &str) {
        *self = Suggest { start: text.to_string(), ..Default::default() };
    }

    fn reset_choice(&mut self) {
        self.selected = None;
        self.dismissed = false;
    }
}

// ── matching ────────────────────────────────────────────────────────────────────────────────

/// Splits typed text into the folder part (through its last `/`) and the name being typed.
fn split(text: &str) -> (&str, &str) {
    if text == "~" {
        return ("~/", "");
    }
    match text.rfind('/') {
        Some(i) => (&text[..=i], &text[i + 1..]),
        None => ("", text),
    }
}

/// Where `needle` matches `hay` at byte `at`, ignoring case: the end of the match.
fn match_at(hay: &str, at: usize, needle: &str) -> Option<usize> {
    let mut h = hay[at..].char_indices();
    for n in needle.chars() {
        let (_, c) = h.next()?;
        if !c.to_lowercase().eq(n.to_lowercase()) {
            return None;
        }
    }
    Some(h.next().map_or(hay.len(), |(i, _)| at + i))
}

/// How well `name` matches `typed`, lower being better, and the part that matched:
/// 0 starts with it exactly, 1 starts with it in another case, 2 has it at a word's start
/// ("rust" in "my-rust-app", "Bar" in "fooBar"), 3 has it anywhere.
fn rank(name: &str, typed: &str) -> Option<(u8, Range<usize>)> {
    if typed.is_empty() {
        return Some((0, 0..0));
    }
    if name.starts_with(typed) {
        return Some((0, 0..typed.len()));
    }
    if let Some(end) = match_at(name, 0, typed) {
        return Some((1, 0..end));
    }
    let mut anywhere = None;
    let mut prev = None::<char>;
    for (i, c) in name.char_indices() {
        if let Some(pc) = prev
            && let Some(end) = match_at(name, i, typed)
        {
            let word_start = !pc.is_alphanumeric() || (pc.is_lowercase() && c.is_uppercase());
            if word_start {
                return Some((2, i..end));
            }
            anywhere.get_or_insert((3, i..end));
        }
        prev = Some(c);
    }
    anywhere
}

/// The entries of a folder that match `typed`, best first: by how well they match, folders before
/// files, hidden ones last, then in natural order. Hidden entries only when asked for or when
/// `typed` starts with a dot.
fn matches(entries: &[(String, bool)], typed: &str, show_hidden: bool) -> Vec<(usize, u8, Range<usize>)> {
    let dot = typed.starts_with('.');
    let mut hits: Vec<(usize, u8, Range<usize>)> = entries
        .iter()
        .enumerate()
        .filter(|(_, (name, _))| dot || show_hidden || !name.starts_with('.'))
        .filter_map(|(i, (name, _))| rank(name, typed).map(|(tier, r)| (i, tier, r)))
        .collect();
    hits.sort_by(|a, b| {
        let (ea, eb) = (&entries[a.0], &entries[b.0]);
        a.1.cmp(&b.1)
            .then(eb.1.cmp(&ea.1))
            .then(ea.0.starts_with('.').cmp(&eb.0.starts_with('.')))
            .then_with(|| ferrox_core::sort::natural_cmp(&ea.0, &eb.0))
    });
    hits
}

/// `path` as people write it: under the home folder it starts with `~`.
pub fn tilde(path: &Path) -> String {
    let home = crate::app::home();
    match path.strip_prefix(&home) {
        Ok(rest) if rest.as_os_str().is_empty() => "~".to_string(),
        Ok(rest) => format!("~/{}", rest.display()),
        Err(_) => path.display().to_string(),
    }
}

fn with_slash(s: String) -> String {
    if s.ends_with('/') { s } else { s + "/" }
}

/// Places from the sidebar: home folders, bookmarks and devices that are open.
fn places(app: &FerroxApp) -> Vec<(String, PathBuf, Glyph)> {
    let mut v = Vec::new();
    for (i, f) in app.places.user.iter().enumerate() {
        let glyph = match f.name {
            _ if i == 0 => Glyph::Home,
            "Desktop" => Glyph::Desktop,
            "Documents" => Glyph::Documents,
            "Downloads" => Glyph::Downloads,
            "Music" => Glyph::Music,
            "Pictures" => Glyph::Pictures,
            "Videos" => Glyph::Videos,
            _ => Glyph::Folder,
        };
        v.push((f.name.to_string(), f.path.clone(), glyph));
    }
    for b in &app.settings.bookmarks {
        let name = b.file_name().map_or_else(|| b.display().to_string(), |n| n.to_string_lossy().into_owned());
        v.push((name, b.clone(), Glyph::Star));
    }
    for (d, _) in &app.places.devices {
        if let Some(path) = &d.path {
            v.push((d.name.clone(), path.clone(), icons::device_glyph(d.kind)));
        }
    }
    v
}

// ── state ───────────────────────────────────────────────────────────────────────────────────

fn read_folder(dir: &Path) -> Listing {
    let mut v = Vec::new();
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten().take(MAX_LISTED) {
            let is_dir = match e.file_type() {
                Ok(t) if t.is_symlink() => e.path().is_dir(),
                Ok(t) => t.is_dir(),
                Err(_) => false,
            };
            v.push((e.file_name().to_string_lossy().into_owned(), is_dir));
        }
    }
    Arc::new(v)
}

/// Brings `s.items` up to date with `text`: reads the folder in the background when it isn't yet.
fn refresh(app: &mut FerroxApp, ctx: &egui::Context, text: &str) {
    let base = app.pane().dir().map(Path::to_path_buf);
    let show_hidden = app.settings.show_hidden;
    let places = places(app);
    let s = &mut app.suggest;

    let mut arrived = false;
    s.pending.retain(|dir, rx| match rx.try_recv() {
        Ok(listing) => {
            s.listings.insert(dir.clone(), listing);
            arrived = true;
            false
        }
        Err(crossbeam_channel::TryRecvError::Empty) => true,
        Err(crossbeam_channel::TryRecvError::Disconnected) => false,
    });
    if !arrived && s.made_for.as_deref() == Some(text) {
        return;
    }
    if s.made_for.as_deref() != Some(text) {
        s.reset_choice();
    }
    s.made_for = Some(text.to_string());
    s.items.clear();
    if text == s.start {
        return;
    }

    let (folder_part, typed) = split(text);
    let dir = if folder_part.is_empty() { base } else { super::toolbar::resolve(folder_part, base.as_deref()) };
    if let Some(dir) = dir.filter(|_| !text.trim().is_empty()) {
        match s.listings.get(&dir) {
            Some(listing) => {
                for (i, tier, matched) in matches(listing, typed, show_hidden).into_iter().take(MAX_SHOWN) {
                    let (name, is_dir) = &listing[i];
                    let mut insert = format!("{folder_part}{name}");
                    if *is_dir {
                        insert.push('/');
                    }
                    s.items.push(Item { insert, name: name.clone(), matched, tier, is_dir: *is_dir, path: dir.join(name), place: None });
                }
            }
            None if !s.pending.contains_key(&dir) => {
                let d = dir.clone();
                s.pending.insert(dir, crate::worker::spawn(ctx, move || read_folder(&d)));
            }
            None => {}
        }
    }

    // Before any `/`, the sidebar's places too (an entry of the open folder wins over its place).
    if folder_part.is_empty() {
        let mut found: Vec<Item> = places
            .into_iter()
            .filter(|(_, path, _)| !s.items.iter().any(|it| &it.path == path))
            .filter_map(|(name, path, glyph)| {
                let (tier, matched) = rank(&name, text.trim())?;
                (tier <= 2).then(|| {
                    let at = tilde(&path);
                    Item { insert: with_slash(at.clone()), name, matched, tier, is_dir: true, path, place: Some((glyph, at)) }
                })
            })
            .collect();
        found.sort_by_key(|it| it.tier);
        // Places rank with the folder's entries of the same tier, ahead of them.
        for it in found {
            let at = s.items.iter().position(|e| e.tier >= it.tier).unwrap_or(s.items.len());
            s.items.insert(at, it);
        }
        s.items.truncate(MAX_SHOWN);
    }
}

// ── the field and its list ──────────────────────────────────────────────────────────────────

/// Consumes presses of `key` with no modifiers held; how many there were.
fn take_key(input: &mut egui::InputState, key: Key) -> usize {
    let mut n = 0;
    input.events.retain(|e| {
        let hit = matches!(e, Event::Key { key: k, pressed: true, modifiers, .. } if *k == key && modifiers.is_none());
        n += usize::from(hit);
        !hit
    });
    n
}

/// Puts the cursor of the field `id` at the end of its text.
fn cursor_to_end(ctx: &egui::Context, id: Id, text: &str) {
    let mut state = egui::text_edit::TextEditState::load(ctx, id).unwrap_or_default();
    let end = egui::text::CCursor::new(text.chars().count());
    state.cursor.set_char_range(Some(egui::text::CCursorRange::one(end)));
    state.store(ctx, id);
}

/// Opens `path`: a folder is shown, a file opened.
fn go(app: &mut FerroxApp, path: PathBuf, typed: &str) {
    if path.is_dir() {
        app.queue.push(Cmd::Go(Location::Dir(path)));
    } else if path.exists() {
        app.queue.push(Cmd::Open(vec![path]));
    } else if let Some((file, inner)) = ferrox_fs::archive::split(&path) {
        // A folder inside an archive (`~/a.zip/docs`).
        app.queue.push(Cmd::Go(Location::Archive { file, inner: inner.trim_matches('/').to_string() }));
    } else {
        app.queue.push(Cmd::Toast(format!("\"{typed}\" doesn't exist")));
    }
}

/// The location bar while it is being edited: the field in `field`, the list under `pill`.
pub fn edit(app: &mut FerroxApp, ui: &mut egui::Ui, p: &Palette, pill: Rect, field: Rect, id: Id) {
    let ctx = ui.ctx().clone();
    let popup_id = id.with("suggestions");
    let open = app.suggest.open;

    // Keys for the list are taken before the field sees them.
    let (mut down, mut up, mut tab, mut enter, mut escape) = (0, 0, false, false, false);
    if ctx.memory(|m| m.has_focus(id)) {
        ui.input_mut(|i| {
            enter = take_key(i, Key::Enter) > 0;
            tab = take_key(i, Key::Tab) > 0;
            if open {
                down = take_key(i, Key::ArrowDown);
                up = take_key(i, Key::ArrowUp);
                escape = take_key(i, Key::Escape) > 0;
            }
        });
    }

    // A click on the list must not take the focus from the field first.
    let on_list =
        open && ctx.pointer_interact_pos().and_then(|pos| ctx.layer_id_at(pos)) == Some(LayerId::new(Order::Foreground, popup_id));
    let surrender = ctx.options(|o| o.input_options.surrender_focus_on);
    if on_list {
        ctx.options_mut(|o| o.input_options.surrender_focus_on = egui::SurrenderFocusOn::Never);
    }
    let Some(text) = app.address_edit.as_mut() else { return };
    let out = ui
        .scope_builder(egui::UiBuilder::new().max_rect(field).layout(egui::Layout::left_to_right(egui::Align::Center)), |ui| {
            egui::TextEdit::singleline(text)
                .id(id)
                .frame(egui::Frame::NONE)
                .event_filter(EventFilter { tab: true, escape: open, horizontal_arrows: true, vertical_arrows: true })
                .min_size(field.size())
                .align(egui::Align2::LEFT_CENTER)
                .desired_width(field.width())
                .show(ui)
        })
        .inner;
    ctx.options_mut(|o| o.input_options.surrender_focus_on = surrender);
    let resp = out.response.response.clone();
    let text = text.clone();
    // The field's own focus (`Response::has_focus` is also false while the window is in the back).
    let focused = ctx.memory(|m| m.has_focus(id));

    if resp.lost_focus() && !enter {
        // Clicked elsewhere, or Escape with the list closed: leave the location as it was.
        app.address_edit = None;
        return;
    }

    refresh(app, &ctx, &text);
    let s = &mut app.suggest;
    let n = s.items.len();
    if escape {
        s.dismissed = true;
        s.selected = None;
    }
    if n > 0 && (down > 0 || up > 0) {
        // ↓ from the typed text goes to the first row, ↑ from the first row back to the text.
        let mut sel = s.selected.map_or(-1, |i| i as isize);
        for _ in 0..down {
            sel = if sel + 1 >= n as isize { -1 } else { sel + 1 };
        }
        for _ in 0..up {
            sel = if sel < 0 { n as isize - 1 } else { sel - 1 };
        }
        s.selected = usize::try_from(sel).ok();
    }

    // The greyed completion: the chosen row, or the best match while it starts with the text.
    let at_end = out.cursor_range.is_some_and(|r| r.is_empty() && r.primary.index.0 == text.chars().count());
    let ghost = (focused && at_end && !s.dismissed)
        .then(|| s.selected.or(Some(0)))
        .flatten()
        .and_then(|i| s.items.get(i))
        .filter(|it| it.insert.len() > text.len() && it.insert.starts_with(&text))
        .map(|it| it.insert[text.len()..].to_string());
    if let Some(rest) = &ghost {
        let font = egui::FontSelection::Default.resolve(ui.style());
        let pos = out.galley_pos + vec2(out.galley.size().x, 0.0);
        ui.painter().with_clip_rect(field).text(pos, egui::Align2::LEFT_TOP, rest, font, p.text3);
    }

    let right = focused && at_end && ui.input(|i| i.key_pressed(Key::ArrowRight) && i.modifiers.is_none());
    if tab || (right && ghost.is_some()) {
        let pick = s.selected.or(if n > 0 { Some(0) } else { None });
        if let Some(it) = pick.and_then(|i| s.items.get(i)).cloned() {
            if let Some(field_text) = app.address_edit.as_mut() {
                *field_text = it.insert.clone();
            }
            cursor_to_end(&ctx, id, &it.insert);
        }
        return;
    }

    if enter {
        let typed_path = super::toolbar::resolve(&text, app.pane().dir());
        let s = &app.suggest;
        let target = match s.selected.and_then(|i| s.items.get(i)) {
            Some(it) => Some(it.path.clone()),
            // The typed path when it exists, else the greyed completion.
            None => match typed_path {
                Some(p) if p.exists() => Some(p),
                other => ghost.and_then(|_| s.items.first()).map(|it| it.path.clone()).or(other),
            },
        };
        app.address_edit = None;
        match target {
            Some(path) => go(app, path, &text),
            None => app.queue.push(Cmd::Toast(format!("\"{text}\" doesn't exist"))),
        }
        return;
    }

    let s = &mut app.suggest;
    s.open = focused && !s.dismissed && !s.items.is_empty();
    if !s.open {
        return;
    }
    if let Some(path) = list(ui, p, pill, popup_id, s, down + up > 0) {
        app.address_edit = None;
        go(app, path, &text);
    }
}

/// Draws the list under the location bar; returns what was clicked.
fn list(ui: &egui::Ui, p: &Palette, pill: Rect, id: Id, s: &mut Suggest, moved: bool) -> Option<PathBuf> {
    let width = pill.width().min(640.0);
    let mut clicked = None;
    egui::Area::new(id).order(Order::Foreground).fixed_pos(pos2(pill.min.x, pill.max.y + 4.0)).show(ui.ctx(), |ui| {
        egui::Frame::new()
            .fill(p.popup)
            .stroke(Stroke::new(1.0, p.border))
            .corner_radius(theme::RADIUS)
            .shadow(ui.visuals().popup_shadow)
            .inner_margin(4)
            .show(ui, |ui| {
                ui.set_width(width - 8.0);
                ui.spacing_mut().item_spacing.y = 0.0;
                egui::ScrollArea::vertical().max_height(ROW_H * VISIBLE_ROWS).show(ui, |ui| {
                    let pointer_moved = ui.input(|i| i.pointer.is_moving());
                    for (i, it) in s.items.iter().enumerate() {
                        let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::click());
                        if r.hovered() && pointer_moved {
                            s.selected = Some(i);
                        }
                        let selected = s.selected == Some(i);
                        if selected && moved {
                            r.scroll_to_me(None);
                        }
                        row(ui, p, rect, it, selected);
                        if r.clicked() {
                            clicked = Some(it.path.clone());
                        }
                    }
                });
                // How to drive it, quietly.
                let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::hover());
                ui.painter().hline(rect.x_range().shrink(4.0), rect.min.y + 2.0, Stroke::new(1.0, p.divider));
                ui.painter().text(
                    pos2(rect.min.x + 8.0, rect.center().y + 2.0),
                    egui::Align2::LEFT_CENTER,
                    "↑↓ choose   Tab complete   Enter open   Esc close",
                    theme::body(theme::SMALL - 1.0),
                    p.text3,
                );
            });
    });
    clicked
}

fn row(ui: &egui::Ui, p: &Palette, rect: Rect, it: &Item, selected: bool) {
    let painter = ui.painter();
    if selected {
        let r = rect.shrink2(vec2(0.0, 1.0));
        painter.rect_filled(r, theme::RADIUS_SM, p.selection);
        let pill = Rect::from_center_size(pos2(r.min.x + 2.0, r.center().y), vec2(3.0, 14.0));
        painter.rect_filled(pill, 2.0, p.accent);
    }
    let icon = Rect::from_center_size(pos2(rect.min.x + 20.0, rect.center().y), vec2(16.0, 16.0));
    match &it.place {
        Some((glyph, _)) => paint_glyph(painter, icon, *glyph, p.accent),
        None => icons::paint_named(painter, icon, &it.name, it.is_dir),
    }

    // Where it is, on the right, for places.
    let mut right = rect.max.x - 10.0;
    if let Some((_, at)) = &it.place {
        let g = painter.layout_no_wrap(at.clone(), theme::body(theme::SMALL), p.text3);
        right -= g.size().x;
        painter.galley(pos2(right, rect.center().y - g.size().y / 2.0), g, p.text3);
        right -= 12.0;
    }

    // The name, the matched part in the strong face.
    let mut job = LayoutJob::default();
    let (body, strong) = (theme::body(theme::BODY), theme::strong(theme::BODY));
    let m = it.matched.clone();
    let fmt = |font: egui::FontId, color| egui::TextFormat { font_id: font, color, ..Default::default() };
    job.append(&it.name[..m.start], 0.0, fmt(body.clone(), p.text2));
    job.append(&it.name[m.clone()], 0.0, fmt(strong, p.text));
    job.append(&it.name[m.end..], 0.0, fmt(body, p.text2));
    if it.is_dir && it.place.is_none() {
        job.append("/", 0.0, fmt(theme::body(theme::BODY), p.text3));
    }
    let g = ui.ctx().fonts_mut(|f| f.layout_job(job));
    let x = rect.min.x + 36.0;
    let clip = Rect::from_min_max(pos2(x, rect.min.y), pos2(right.max(x), rect.max.y));
    painter.with_clip_rect(clip).galley(pos2(x, rect.center().y - g.size().y / 2.0), g, p.text);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(v: &[(&str, bool)]) -> Vec<(String, bool)> {
        v.iter().map(|(n, d)| (n.to_string(), *d)).collect()
    }

    #[test]
    fn splits_at_the_last_slash() {
        assert_eq!(split("/home/me/Doc"), ("/home/me/", "Doc"));
        assert_eq!(split("/home/me/"), ("/home/me/", ""));
        assert_eq!(split("~/Do"), ("~/", "Do"));
        assert_eq!(split("~"), ("~/", ""));
        assert_eq!(split("Down"), ("", "Down"));
        assert_eq!(split("/"), ("/", ""));
    }

    #[test]
    fn ranks_prefix_then_case_then_word_then_anywhere() {
        assert_eq!(rank("Documents", "Doc"), Some((0, 0..3)));
        assert_eq!(rank("Documents", "doc"), Some((1, 0..3)));
        assert_eq!(rank("my-rust-app", "rust"), Some((2, 3..7)));
        assert_eq!(rank("fooBar", "bar"), Some((2, 3..6)));
        assert_eq!(rank("trusty", "rust"), Some((3, 1..5)));
        assert_eq!(rank("Music", "xyz"), None);
        assert_eq!(rank("anything", ""), Some((0, 0..0)));
        // A later word start beats an earlier match inside a word.
        assert_eq!(rank("crust_rust", "rust"), Some((2, 6..10)));
        // Not ASCII: ranges stay on character boundaries.
        assert_eq!(rank("Ébauches", "éb"), Some((1, 0..3)));
    }

    #[test]
    fn folders_first_hidden_only_when_asked() {
        let e = names(&[("docs.txt", false), ("Docs", true), (".dotfiles", true), ("doc2", true), ("doc10", true)]);
        let order = |typed, hidden| matches(&e, typed, hidden).into_iter().map(|(i, _, _)| e[i].0.as_str()).collect::<Vec<_>>();
        // Exact-case prefixes first (folders, naturally ordered), then other cases.
        assert_eq!(order("doc", false), ["doc2", "doc10", "docs.txt", "Docs"]);
        assert_eq!(order("", false), ["doc2", "doc10", "Docs", "docs.txt"]);
        assert_eq!(order(".", false), [".dotfiles", "docs.txt"]);
        assert_eq!(order("", true).last(), Some(&"docs.txt"));
        assert!(order("", true).contains(&".dotfiles"));
    }

    #[test]
    fn tilde_for_home() {
        let home = crate::app::home();
        assert_eq!(tilde(&home), "~");
        assert_eq!(tilde(&home.join("Music")), "~/Music");
        assert_eq!(tilde(Path::new("/etc")), "/etc");
    }
}
