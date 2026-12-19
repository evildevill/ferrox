//! Modal dialogs. One is open at a time (`FerroxApp::dialog`); a job's conflict question takes
//! precedence over it because that job is waiting.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crossbeam_channel::Receiver;
use eframe::egui::{self, Key, RichText};

use super::icons::Glyph;
use ferrox_core::pin::{self, Pin};
use ferrox_core::rename::{CaseChange, RenameRule};
use ferrox_core::{Entry, Location, format};
use ferrox_fs::apps::{App, AppDb};
use ferrox_fs::jobs::{JobSpec, Resolution, TransferMode};
use ferrox_fs::props::{Owner, Totals};
use zeroize::Zeroizing;

use super::form;
use super::preview::{self, Preview};
use crate::actions::Action;
use crate::app::{Cmd, FerroxApp};

pub enum Dialog {
    NewItem { dir: PathBuf, is_dir: bool, name: String },
    BulkRename { paths: Vec<PathBuf>, rule: RenameRule },
    ConfirmTrash(Vec<PathBuf>),
    ConfirmDelete(Vec<PathBuf>),
    ConfirmEmptyTrash,
    Properties(Box<Props>),
    OpenWith { paths: Vec<PathBuf>, apps: Vec<App>, all: Vec<App>, show_all: bool, filter: String },
    QuickLook(Preview),
    Palette { query: String, selected: usize },
    Settings,
    Lock(PinForm),
    Unlock(PinForm),
    Compress(CompressForm),
    ArchivePassword { archive: PathBuf, wrong: bool, retry: Option<JobSpec>, password: Zeroizing<String> },
}

/// What Compress… asks: the archive's name (without its extension), format and level.
pub struct CompressForm {
    pub sources: Vec<PathBuf>,
    pub dir: PathBuf,
    name: String,
    /// The name offered before any typing, without the "(2)" a clash added.
    base: String,
    /// The name offered last; while `name` is still it, a format change offers a new one.
    offered: String,
    format: ferrox_fs::archive::Format,
    level: ferrox_fs::archive::Level,
}

/// The PIN typed into the lock and unlock dialogs. Its buffers are made big enough up front, so
/// typing never moves the digits to new memory and leaves a copy behind; they are wiped on drop.
pub struct PinForm {
    pub paths: Vec<PathBuf>,
    pin: Zeroizing<String>,
    again: Zeroizing<String>,
    device: bool,
    /// Unlock for good, rather than open for a while.
    permanent: bool,
    /// Waiting for the PIN to be checked (opening).
    pub waiting: bool,
    pub error: Option<String>,
}

impl PinForm {
    fn new(paths: Vec<PathBuf>) -> Self {
        let field = || Zeroizing::new(String::with_capacity(64));
        PinForm { paths, pin: field(), again: field(), device: false, permanent: true, waiting: false, error: None }
    }
}

impl Dialog {
    pub fn new_item(dir: PathBuf, is_dir: bool) -> Self {
        let name = if is_dir { "New Folder" } else { "New File.txt" }.to_string();
        Dialog::NewItem { dir, is_dir, name }
    }

    pub fn bulk_rename(paths: Vec<PathBuf>) -> Self {
        Dialog::BulkRename { paths, rule: RenameRule::default() }
    }

    pub fn open_with(db: &AppDb, paths: Vec<PathBuf>) -> Self {
        let first = &paths[0];
        let name = first.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let mime = db.mime_for(&name, first.is_dir());
        let apps: Vec<App> = db.apps_for(&mime).into_iter().cloned().collect();
        let show_all = apps.is_empty();
        Dialog::OpenWith { paths, apps, all: db.all().to_vec(), show_all, filter: String::new() }
    }

    pub fn properties(ctx: &egui::Context, paths: Vec<PathBuf>) -> Self {
        Dialog::Properties(Box::new(Props::new(ctx, paths)))
    }

    pub fn quick_look(ctx: &egui::Context, path: PathBuf) -> Self {
        Dialog::QuickLook(Preview::quick_look(ctx, path))
    }

    pub fn palette() -> Self {
        Dialog::Palette { query: String::new(), selected: 0 }
    }

    /// Compress… for `sources`, into `dir`; `format` is the one chosen last time.
    pub fn compress(sources: Vec<PathBuf>, dir: PathBuf, format: &str) -> Self {
        use ferrox_fs::archive::{Format, Level};
        let name = match sources.as_slice() {
            [one] => {
                let n = one.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                // A file's name without its extension ("report.pdf" → "report.zip").
                if one.is_dir() { n } else { ferrox_core::names::split_ext(&n).0.to_string() }
            }
            _ => dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "Archive".into()),
        };
        let format = Format::ALL.into_iter().find(|f| f.ext() == format).unwrap_or(Format::Zip);
        let offered = free_archive_name(&dir, &name, format);
        Dialog::Compress(CompressForm { sources, dir, name: offered.clone(), base: name, offered, format, level: Level::Normal })
    }

    /// Asks for an archive's password; `retry` is the job to run again with it.
    pub fn archive_password(archive: PathBuf, wrong: bool, retry: Option<JobSpec>) -> Self {
        Dialog::ArchivePassword { archive, wrong, retry, password: Zeroizing::new(String::with_capacity(128)) }
    }

    pub fn lock(paths: Vec<PathBuf>) -> Self {
        Dialog::Lock(PinForm::new(paths))
    }

    pub fn unlock(paths: Vec<PathBuf>) -> Self {
        Dialog::Unlock(PinForm::new(paths))
    }

    /// Asks for the PIN to open a locked item for a while.
    pub fn open_locked(path: PathBuf) -> Self {
        Dialog::Unlock(PinForm { permanent: false, ..PinForm::new(vec![path]) })
    }
}

// ── properties ──────────────────────────────────────────────────────────────────────────────

pub struct Props {
    pub paths: Vec<PathBuf>,
    info: Option<(Option<Entry>, Option<Owner>)>,
    info_rx: Receiver<(Option<Entry>, Option<Owner>)>,
    totals: Totals,
    counting: bool,
    totals_rx: Receiver<(Totals, bool)>,
    cancel: Arc<AtomicBool>,
    mode: u32,
    mode_loaded: bool,
    chmod: Option<(u32, Receiver<std::io::Result<()>>)>,
    pub error: Option<String>,
}

impl Props {
    fn new(ctx: &egui::Context, paths: Vec<PathBuf>) -> Self {
        let first = paths[0].clone();
        let info_rx = crate::worker::spawn(ctx, move || (ferrox_fs::listing::entry_from(&first), ferrox_fs::props::owner(&first)));
        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, totals_rx) = crossbeam_channel::unbounded();
        let (flag, list, c) = (cancel.clone(), paths.clone(), ctx.clone());
        std::thread::spawn(move || {
            let mut sum = Totals::default();
            for p in &list {
                let base = sum;
                let t = ferrox_fs::props::tree_size(p, &flag, |t| {
                    let _ = tx.send((Totals { bytes: base.bytes + t.bytes, files: base.files + t.files, dirs: base.dirs + t.dirs }, false));
                    c.request_repaint();
                });
                sum = Totals { bytes: sum.bytes + t.bytes, files: sum.files + t.files, dirs: sum.dirs + t.dirs };
            }
            let _ = tx.send((sum, true));
            c.request_repaint();
        });
        Props {
            paths,
            info: None,
            info_rx,
            totals: Totals::default(),
            counting: true,
            totals_rx,
            cancel,
            mode: 0,
            mode_loaded: false,
            chmod: None,
            error: None,
        }
    }

    pub fn pump(&mut self) {
        if let Ok(info) = self.info_rx.try_recv() {
            if let Some(e) = &info.0 {
                self.mode = e.mode;
                self.mode_loaded = true;
            }
            self.info = Some(info);
        }
        for (t, done) in self.totals_rx.try_iter() {
            self.totals = t;
            self.counting = !done;
        }
        if let Some((old, rx)) = &self.chmod
            && let Ok(r) = rx.try_recv()
        {
            if let Err(e) = r {
                self.error = Some(format!("Permissions not changed: {e}"));
                self.mode = *old;
            }
            self.chmod = None;
        }
    }

    fn set_mode(&mut self, ctx: &egui::Context, old: u32) {
        let (path, mode) = (self.paths[0].clone(), self.mode);
        self.error = None;
        self.chmod = Some((old, crate::worker::spawn(ctx, move || ferrox_fs::props::set_mode(&path, mode))));
    }
}

impl Drop for Props {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

// ── drawing ─────────────────────────────────────────────────────────────────────────────────

pub fn show(app: &mut FerroxApp, ctx: &egui::Context) {
    if !app.jobs.conflicts.is_empty() {
        conflict(app, ctx);
        return;
    }
    let Some(mut dialog) = app.dialog.take() else { return };
    let keep = match &mut dialog {
        Dialog::NewItem { dir, is_dir, name } => new_item(app, ctx, dir, *is_dir, name),
        Dialog::BulkRename { paths, rule } => bulk_rename(app, ctx, paths, rule),
        Dialog::ConfirmTrash(paths) => confirm(
            app,
            ctx,
            &format!("Move {} to the Trash?", describe(paths)),
            "You can restore them from the Trash.",
            "Move to Trash",
            Cmd::Job(JobSpec::Trash(paths.clone())),
        ),
        Dialog::ConfirmDelete(paths) => confirm(
            app,
            ctx,
            &format!("Permanently delete {}?", describe(paths)),
            if paths.iter().any(|p| ferrox_fs::devices::is_gvfs_path(p)) {
                "Phones, cameras and network shares keep no Trash. This can't be undone."
            } else {
                "This can't be undone."
            },
            "Delete",
            Cmd::Job(JobSpec::Delete(paths.clone())),
        ),
        Dialog::ConfirmEmptyTrash => {
            confirm(app, ctx, "Empty the Trash?", "Everything in it is deleted for good.", "Empty Trash", Cmd::Job(JobSpec::EmptyTrash))
        }
        Dialog::Properties(p) => properties(ctx, p),
        Dialog::OpenWith { paths, apps, all, show_all, filter } => open_with(app, ctx, paths, apps, all, show_all, filter),
        Dialog::QuickLook(p) => quick_look(app, ctx, p),
        Dialog::Palette { query, selected } => palette(app, ctx, query, selected),
        Dialog::Settings => super::settings::show(app, ctx),
        Dialog::Lock(form) => lock(app, ctx, form),
        Dialog::Unlock(form) => unlock(app, ctx, form),
        Dialog::Compress(form) => compress(app, ctx, form),
        Dialog::ArchivePassword { archive, wrong, retry, password } => archive_password(app, ctx, archive, *wrong, retry, password),
    };
    // A dialog may have opened another one (the palette running "Settings").
    if keep && app.dialog.is_none() {
        app.dialog = Some(dialog);
    }
}

fn describe(paths: &[PathBuf]) -> String {
    match paths {
        [one] => format!("\"{}\"", one.file_name().map(|n| n.to_string_lossy()).unwrap_or_default()),
        many => format::count(many.len(), "item", "items"),
    }
}

fn modal(ctx: &egui::Context, id: &str, width: f32, add: impl FnOnce(&mut egui::Ui) -> bool) -> bool {
    let p = super::theme::Palette::of(ctx);
    let frame = egui::Frame::popup(&ctx.global_style()).inner_margin(22).corner_radius(super::theme::RADIUS + 4);
    let backdrop = egui::Color32::from_black_alpha(if p.dark { 120 } else { 60 });
    let resp = egui::Modal::new(egui::Id::unique(id)).frame(frame).backdrop_color(backdrop).show(ctx, |ui| {
        ui.set_width(width);
        add(ui)
    });
    resp.inner && !resp.should_close()
}

fn buttons(ui: &mut egui::Ui, ok: &str, ok_enabled: bool) -> (bool, bool) {
    let mut out = (false, false);
    ui.add_space(8.0);
    footer(ui, |ui| {
        out.0 = ui.add_enabled(ok_enabled, primary(ui, ok)).clicked();
        out.1 = ui.button("Cancel").clicked();
    });
    out
}

/// A dialog's bottom row, laid right to left. Its height is fixed: a right-to-left layout centred
/// vertically would otherwise stretch to all the height on offer, which in a dialog is its own size
/// from the frame before, so a dialog that should shrink (after the interface size changes) never would.
fn footer<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> egui::InnerResponse<R> {
    let size = egui::vec2(ui.available_width(), ui.spacing().interact_size.y);
    ui.allocate_ui_with_layout(size, egui::Layout::right_to_left(egui::Align::Center), add)
}

/// The dialog's main button, filled with the accent (Fluent's "accent button").
pub(super) fn primary(ui: &egui::Ui, text: &str) -> egui::Button<'static> {
    let p = super::theme::Palette::of(ui.ctx());
    let ink = if p.dark { egui::Color32::from_black_alpha(230) } else { egui::Color32::WHITE };
    egui::Button::new(RichText::new(text.to_string()).color(ink)).fill(p.accent).stroke(egui::Stroke::NONE).min_size(egui::vec2(88.0, 30.0))
}

fn new_item(app: &mut FerroxApp, ctx: &egui::Context, dir: &std::path::Path, is_dir: bool, name: &mut String) -> bool {
    modal(ctx, "new-item", 380.0, |ui| {
        ui.heading(if is_dir { "New folder" } else { "New file" });
        ui.add_space(6.0);
        let r = ui.add(egui::TextEdit::singleline(name).align(egui::Align2::LEFT_CENTER).desired_width(f32::INFINITY));
        if !r.has_focus() && !ui.memory(|m| m.focused().is_some()) && !submitting(ui) {
            r.request_focus();
            // The suggested name is selected (a file's up to its extension), so typing replaces it.
            let stem = if is_dir { name.chars().count() } else { ferrox_core::names::split_ext(name).0.chars().count() };
            if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), r.id) {
                let range = egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(stem));
                state.cursor.set_char_range(Some(range));
                state.store(ui.ctx(), r.id);
            }
        }
        let path = dir.join(name.trim());
        // The listed names are enough here: the job itself never replaces anything.
        let taken = app.pane().entries.iter().any(|e| e.name == name.trim());
        let problem = match ferrox_core::names::validate(name.trim()) {
            Err(e) => Some(e.to_string()),
            Ok(()) if taken => Some("An item with this name already exists".into()),
            Ok(()) => None,
        };
        if let Some(p) = &problem {
            ui.label(RichText::new(p).color(ui.visuals().error_fg_color).small());
        }
        let enter = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        let (ok, cancel) = buttons(ui, "Create", problem.is_none());
        if (ok || enter) && problem.is_none() {
            app.queue.push(Cmd::Job(JobSpec::Create { path, dir: is_dir }));
            return false;
        }
        !cancel
    })
}

/// `base`, or "base (2)"… if an archive of that name and format is already in `dir`.
fn free_archive_name(dir: &std::path::Path, base: &str, format: ferrox_fs::archive::Format) -> String {
    ferrox_core::names::unique_name(base, true, |n| dir.join(format!("{n}.{}", format.ext())).symlink_metadata().is_ok())
}

fn compress(app: &mut FerroxApp, ctx: &egui::Context, form: &mut CompressForm) -> bool {
    use ferrox_fs::archive::{Format, Level};
    modal(ctx, "compress", 440.0, |ui| {
        ui.heading(format!("Compress {}", describe(&form.sources)));
        ui.add_space(8.0);
        ui.label("Name");
        let ext = format!(".{}", form.format.ext());
        let r = ui
            .horizontal(|ui| {
                let w = ui.available_width()
                    - ui.fonts_mut(|f| f.layout_no_wrap(ext.clone(), egui::FontId::proportional(14.0), egui::Color32::WHITE).size().x)
                    - 10.0;
                let r = ui.add(egui::TextEdit::singleline(&mut form.name).desired_width(w));
                ui.label(RichText::new(&ext).color(ui.visuals().weak_text_color()));
                r
            })
            .inner;
        if !r.has_focus() && !ui.memory(|m| m.focused().is_some()) && !submitting(ui) {
            r.request_focus();
        }
        ui.add_space(10.0);
        ui.label("Format");
        let choices: Vec<(Format, &str)> = Format::ALL.iter().map(|f| (*f, f.ext())).collect();
        if form::segmented(ui, &mut form.format, &choices).changed() && form.name == form.offered {
            form.offered = free_archive_name(&form.dir, &form.base, form.format);
            form.name = form.offered.clone();
        }
        hint(
            ui,
            match form.format {
                Format::Zip => "Opens anywhere: Windows, macOS, phones.",
                Format::TarGz => "The usual one on Linux and macOS. Keeps permissions and links.",
                Format::TarXz => "The smallest tar, and the slowest to make.",
                Format::TarZst => "Nearly as small as .tar.xz, and many times faster.",
                Format::SevenZ => "Small. On Windows it needs 7-Zip. Links are left out.",
            },
        );
        ui.add_space(8.0);
        ui.label("Compression");
        form::segmented(ui, &mut form.level, &[(Level::Fast, "Fast"), (Level::Normal, "Normal"), (Level::Best, "Smallest")]);
        let file = format!("{}{ext}", form.name.trim());
        let problem = match ferrox_core::names::validate(&file) {
            _ if form.name.trim().is_empty() => Some("Type a name".to_string()),
            Err(e) => Some(e.to_string()),
            Ok(()) if form.dir.join(&file).symlink_metadata().is_ok() => Some("An item with this name already exists".into()),
            Ok(()) => None,
        };
        if let Some(p) = &problem {
            ui.add_space(4.0);
            ui.label(RichText::new(p).color(ui.visuals().error_fg_color).small());
        }
        let enter = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        let (ok, cancel) = buttons(ui, "Compress", problem.is_none());
        if (ok || enter) && problem.is_none() {
            app.settings.compress_format = form.format.ext().to_string();
            app.queue.push(Cmd::SettingsChanged);
            app.queue.push(Cmd::Job(JobSpec::Compress {
                sources: form.sources.clone(),
                dest: form.dir.join(file),
                format: form.format,
                level: form.level,
            }));
            return false;
        }
        !cancel
    })
}

fn archive_password(
    app: &mut FerroxApp,
    ctx: &egui::Context,
    archive: &std::path::Path,
    wrong: bool,
    retry: &mut Option<JobSpec>,
    password: &mut Zeroizing<String>,
) -> bool {
    modal(ctx, "archive-password", 400.0, |ui| {
        let name = archive.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        ui.heading(format!("\"{name}\" is protected"));
        ui.add_space(2.0);
        hint(ui, "Type its password. Ferrox keeps it in memory until it quits, and never writes it anywhere.");
        ui.add_space(8.0);
        let r = ui.add(egui::TextEdit::singleline(&mut **password).password(true).hint_text("Password").desired_width(f32::INFINITY));
        if !r.has_focus() && !ui.memory(|m| m.focused().is_some()) && !submitting(ui) {
            r.request_focus();
        }
        if wrong {
            ui.label(RichText::new("That password is wrong").color(ui.visuals().error_fg_color).small());
        }
        let enter = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        let (ok, cancel) = buttons(ui, "Open", !password.is_empty());
        if (ok || enter) && !password.is_empty() {
            ferrox_fs::archive::remember_password(archive, password);
            match retry.take() {
                Some(job) => app.queue.push(Cmd::Job(job)),
                None => app.queue.push(Cmd::Run(Action::Refresh)),
            }
            return false;
        }
        !cancel
    })
}

fn bulk_rename(app: &mut FerroxApp, ctx: &egui::Context, paths: &[PathBuf], rule: &mut RenameRule) -> bool {
    let names: Vec<String> = paths.iter().map(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()).collect();
    let taken: std::collections::HashSet<String> = app.pane().entries.iter().map(|e| e.name.clone()).collect();
    modal(ctx, "bulk-rename", 620.0, |ui| {
        ui.heading(format!("Rename {} items", names.len()));
        ui.add_space(6.0);
        egui::Grid::new("rename-grid").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
            ui.label("Find");
            ui.text_edit_singleline(&mut rule.find);
            ui.end_row();
            ui.label("Replace with");
            ui.text_edit_singleline(&mut rule.replace);
            ui.end_row();
            ui.label("");
            ui.checkbox(&mut rule.case_sensitive, "Match case");
            ui.end_row();
            ui.label("Name pattern");
            ui.add(egui::TextEdit::singleline(&mut rule.template).align(egui::Align2::LEFT_CENTER).hint_text("{name}, {n}, {ext}"));
            ui.end_row();
            ui.label("Numbering");
            ui.horizontal(|ui| {
                ui.label("start");
                ui.add(egui::DragValue::new(&mut rule.start).range(0..=1_000_000));
                ui.label("digits");
                ui.add(egui::DragValue::new(&mut rule.pad).range(1..=8));
            });
            ui.end_row();
            ui.label("Case");
            ui.horizontal(|ui| {
                for (label, c) in
                    [("Keep", CaseChange::Keep), ("lower", CaseChange::Lower), ("UPPER", CaseChange::Upper), ("Title", CaseChange::Title)]
                {
                    ui.radio_value(&mut rule.case, c, label);
                }
            });
            ui.end_row();
        });
        ui.separator();
        // Checked against the names listed in the folder; the rename job itself still asks
        // before replacing anything that appeared since.
        let plan = rule.plan(&names, |n| taken.contains(n));
        let problems = plan.iter().filter(|p| p.problem.is_some()).count();
        egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
            egui::Grid::new("rename-preview").striped(true).num_columns(2).show(ui, |ui| {
                for p in &plan {
                    ui.label(RichText::new(&p.old).weak());
                    match &p.problem {
                        Some(why) => ui.label(RichText::new(format!("{}  — {why}", p.new)).color(ui.visuals().error_fg_color)),
                        None if p.new == p.old => ui.label(RichText::new(&p.new).weak()),
                        None => ui.label(RichText::new(&p.new).strong()),
                    };
                    ui.end_row();
                }
            });
        });
        let changes: Vec<(PathBuf, PathBuf)> = paths
            .iter()
            .zip(&plan)
            .filter(|(_, p)| p.problem.is_none() && p.new != p.old)
            .map(|(path, p)| (path.clone(), path.with_file_name(&p.new)))
            .collect();
        let (ok, cancel) = buttons(ui, &format!("Rename {}", changes.len()), problems == 0 && !changes.is_empty());
        if ok {
            app.queue.push(Cmd::Job(JobSpec::Transfer { pairs: changes, mode: TransferMode::Move }));
            return false;
        }
        !cancel
    })
}

fn confirm(app: &mut FerroxApp, ctx: &egui::Context, title: &str, detail: &str, ok: &str, cmd: Cmd) -> bool {
    let mut cmd = Some(cmd);
    modal(ctx, "confirm", 400.0, |ui| {
        ui.heading(title);
        ui.label(detail);
        let enter = ui.input(|i| i.key_pressed(Key::Enter));
        let (yes, no) = buttons(ui, ok, true);
        if yes || enter {
            app.queue.push(cmd.take().expect("once"));
            return false;
        }
        !no
    })
}

// ── lock and unlock ─────────────────────────────────────────────────────────────────────────

/// A masked field that takes digits only. egui keeps an undo history of what a field held: it is
/// dropped every frame, so the PIN is not kept around in it.
/// Enter was pressed this frame. A field gives up its focus on Enter; a dialog that keeps its
/// field focused must not take the focus back then, or `lost_focus` (read live) misses the Enter.
fn submitting(ui: &egui::Ui) -> bool {
    ui.input(|i| i.key_pressed(Key::Enter))
}

fn pin_field(ui: &mut egui::Ui, salt: &str, text: &mut String, hint: &str) -> egui::Response {
    let r = ui.add(
        egui::TextEdit::singleline(text)
            .align(egui::Align2::LEFT_CENTER)
            .id_salt(salt)
            .password(true)
            .char_limit(pin::MAX_LEN)
            .hint_text(hint)
            .desired_width(f32::INFINITY),
    );
    text.retain(|c| c.is_ascii_digit());
    if let Some(mut state) = egui::text_edit::TextEditState::load(ui.ctx(), r.id) {
        state.clear_undoer();
        state.store(ui.ctx(), r.id);
    }
    r
}

fn hint(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).small().color(ui.visuals().weak_text_color()));
}

fn lock(app: &mut FerroxApp, ctx: &egui::Context, form: &mut PinForm) -> bool {
    modal(ctx, "lock", 440.0, |ui| {
        ui.heading(format!("Lock {}", describe(&form.paths)));
        ui.add_space(2.0);
        hint(
            ui,
            if app.settings.hide_locked_names {
                "It becomes one encrypted file with a random name. Without the PIN nobody can see what it is or what is inside, in Ferrox or in a terminal."
            } else {
                "It becomes one encrypted file that keeps its name. Without the PIN nobody can see what is inside, in Ferrox or in a terminal. (Settings → Locked items can hide names too.)"
            },
        );
        ui.add_space(10.0);
        ui.label("PIN (6 to 8 digits)");
        let first = pin_field(ui, "lock-pin", &mut form.pin, "••••••");
        if !first.has_focus() && !ui.memory(|m| m.focused().is_some()) && !submitting(ui) {
            first.request_focus();
        }
        ui.label("Type it again");
        let second = pin_field(ui, "lock-again", &mut form.again, "••••••");
        ui.add_space(6.0);
        ui.checkbox(&mut form.device, "Lock to this computer only");
        hint(
            ui,
            if form.device {
                "A copy of the file can't be cracked anywhere else. But it unlocks only on this computer, and only while ~/.local/share/ferrox/device.key exists: back that file up, or a reinstall loses the item for good."
            } else {
                "It unlocks on any computer with Ferrox and the PIN. Someone with a copy of the file could try every PIN: a strong PC gets through all 6-digit PINs in about a day, all 8-digit ones in a few months. For what matters most, use 8 digits and lock to this computer."
            },
        );
        let checked = Pin::choose(&form.pin, &form.again);
        // Say what is wrong once both are typed, not while the first is still being typed.
        if let Err(e) = &checked
            && form.again.len() >= form.pin.len().max(pin::MIN_LEN)
        {
            ui.add_space(4.0);
            ui.label(RichText::new(e.to_string()).color(ui.visuals().error_fg_color).small());
        }
        ui.add_space(6.0);
        hint(ui, "There is no way to recover a forgotten PIN.");
        let enter = (first.lost_focus() || second.lost_focus()) && ui.input(|i| i.key_pressed(Key::Enter));
        let (ok, cancel) = buttons(ui, "Lock", checked.is_ok());
        if (ok || enter)
            && let Ok(pin) = checked
        {
            app.queue.push(Cmd::Job(JobSpec::Lock {
                paths: form.paths.clone(),
                pin,
                device: form.device,
                hide_name: app.settings.hide_locked_names,
            }));
            return false;
        }
        !cancel
    })
}

fn unlock(app: &mut FerroxApp, ctx: &egui::Context, form: &mut PinForm) -> bool {
    let minutes = app.settings.relock_minutes;
    modal(ctx, "unlock", 400.0, |ui| {
        if form.permanent {
            ui.heading(format!("Unlock {} permanently", describe(&form.paths)));
            ui.add_space(2.0);
            hint(
                ui,
                "It is decrypted back to what it was, here in this folder, and stays unlocked. To use it for a while instead, just open it.",
            );
        } else {
            ui.heading(format!("Open {}", describe(&form.paths)));
            ui.add_space(2.0);
            hint(
                ui,
                &format!(
                    "It opens in a private folder in memory, never on the disk. Changes you make are kept. \
                     It locks itself again {minutes} min after you stop using it, and when Ferrox closes."
                ),
            );
        }
        ui.add_space(10.0);
        let field = ui.add_enabled_ui(!form.waiting, |ui| pin_field(ui, "unlock-pin", &mut form.pin, "PIN")).inner;
        if !form.waiting && !field.has_focus() && !ui.memory(|m| m.focused().is_some()) {
            field.request_focus();
        }
        if field.changed() {
            form.error = None;
        }
        if form.waiting {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(RichText::new("Checking the PIN…").small().weak());
            });
        } else if let Some(e) = &form.error {
            ui.add_space(4.0);
            ui.label(RichText::new(e.as_str()).color(ui.visuals().error_fg_color).small());
        }
        let checked = Pin::new(&form.pin);
        let enter = ui.input(|i| i.key_pressed(Key::Enter));
        let (ok, cancel) = buttons(ui, if form.permanent { "Unlock" } else { "Open" }, checked.is_ok() && !form.waiting);
        if (ok || enter)
            && !form.waiting
            && let Ok(pin) = checked
        {
            if form.permanent {
                app.queue.push(Cmd::Job(JobSpec::Unlock { paths: form.paths.clone(), pin }));
                return false;
            }
            app.queue.push(Cmd::OpenLocked(form.paths[0].clone(), pin));
            form.pin.clear();
            form.waiting = true;
        }
        !cancel
    })
}

fn conflict(app: &mut FerroxApp, ctx: &egui::Context) {
    let c = app.jobs.conflicts.front().expect("checked by caller");
    let name = c.dest.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let (src_meta, dst_meta) = (c.source_entry.clone(), c.dest_entry.clone());
    let both_dirs = dst_meta.as_ref().is_some_and(Entry::is_dir) && src_meta.as_ref().is_some_and(Entry::is_dir);
    let mut answer = None;
    let id = egui::Id::unique("conflict-all");
    let mut for_all = ctx.data(|d| d.get_temp::<bool>(id).unwrap_or(false));
    egui::Modal::new(egui::Id::unique("conflict")).show(ctx, |ui| {
        ui.set_width(460.0);
        ui.heading(format!("\"{name}\" already exists"));
        ui.label(RichText::new(format!("in {}", c.dest.parent().map(|p| p.display().to_string()).unwrap_or_default())).weak());
        ui.add_space(6.0);
        let line = |e: &Option<Entry>| {
            e.as_ref()
                .map(|e| {
                    format!(
                        "{} · modified {}",
                        if e.is_dir() { "folder".into() } else { format::size(e.size) },
                        format::date_full(e.modified_ms)
                    )
                })
                .unwrap_or_default()
        };
        egui::Grid::new("conflict-grid").num_columns(2).show(ui, |ui| {
            ui.label(RichText::new("Existing").strong());
            ui.label(line(&dst_meta));
            ui.end_row();
            ui.label(RichText::new("New").strong());
            ui.label(line(&src_meta));
            ui.end_row();
        });
        ui.add_space(6.0);
        ui.checkbox(&mut for_all, "Do this for all conflicts");
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if ui.button(if both_dirs { "Merge" } else { "Replace" }).clicked() {
                answer = Some(Resolution::Replace);
            }
            if ui.button("Keep both").clicked() {
                answer = Some(Resolution::KeepBoth);
            }
            if ui.button("Skip").clicked() {
                answer = Some(Resolution::Skip);
            }
            if ui.button("Cancel").clicked() {
                answer = Some(Resolution::Cancel);
            }
        });
    });
    ctx.data_mut(|d| d.insert_temp(id, for_all));
    if let Some(a) = answer {
        let c = app.jobs.conflicts.pop_front().expect("present");
        c.answer(a, for_all);
        ctx.data_mut(|d| d.remove::<bool>(id));
    }
}

fn properties(ctx: &egui::Context, p: &mut Props) -> bool {
    p.pump();
    modal(ctx, "properties", 460.0, |ui| {
        let pal = super::theme::Palette::of(ui.ctx());
        let single = p.paths.len() == 1;
        let entry = p.info.as_ref().and_then(|i| i.0.as_ref()).filter(|_| single);
        let owner = p.info.as_ref().and_then(|i| i.1.as_ref()).filter(|_| single);
        let t = p.totals;

        // Header: the icon, the name, what it is.
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(egui::vec2(48.0, 48.0), egui::Sense::hover());
            match entry {
                Some(e) => super::icons::paint_entry(ui.painter(), rect, e, pal.dark),
                None => super::icons::paint_glyph(ui.painter(), rect.shrink(6.0), super::icons::Glyph::Copy, pal.accent),
            }
            ui.add_space(4.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.add_space(4.0);
                let title = if single {
                    p.paths[0].file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "/".into())
                } else {
                    format!("{} items", p.paths.len())
                };
                ui.add(egui::Label::new(RichText::new(title).font(super::theme::strong(17.0))).truncate());
                let kind = match entry {
                    Some(e) if e.is_symlink() => format!("Link · {}", e.file_kind.label()),
                    Some(e) => e.file_kind.label().to_string(),
                    None if single => String::new(),
                    None => "Selection".into(),
                };
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    ui.label(
                        RichText::new(format!("{kind}{}{}", if kind.is_empty() { "" } else { " · " }, format::size(t.bytes)))
                            .color(pal.text2),
                    );
                    if p.counting {
                        ui.add(egui::Spinner::new().size(11.0).color(pal.text3));
                    }
                });
            });
        });
        ui.add_space(10.0);

        form::section(ui, "Details", |rows| {
            if single {
                form::fact(rows, "Location", p.paths[0].parent().map(super::address::tilde).unwrap_or_default());
                if let Some(Ok(target)) = entry.filter(|e| e.is_symlink()).map(|_| std::fs::read_link(&p.paths[0])) {
                    form::fact(rows, "Link to", target.display().to_string());
                }
            }
            let counting = if p.counting { " · counting…" } else { "" };
            form::fact(rows, "Size", format!("{} ({} bytes){counting}", format::size(t.bytes), group_digits(t.bytes)));
            if t.dirs > 0 || t.files > 1 {
                form::fact(
                    rows,
                    "Contains",
                    format!(
                        "{}, {}",
                        format::count(t.files as usize, "file", "files"),
                        format::count(t.dirs as usize, "folder", "folders")
                    ),
                );
            }
            if let Some(e) = entry {
                form::fact(rows, "Modified", format::date_full(e.modified_ms));
            }
            if let Some(o) = owner {
                form::fact(rows, "Owner", format!("{} · group {}", o.user, o.group));
            }
        });

        if single && p.mode_loaded {
            ui.add_space(10.0);
            let before = p.mode;
            let (user, group) = owner.map(|o| (o.user.as_str(), o.group.as_str())).unwrap_or(("", ""));
            form::section(ui, "Permissions", |rows| {
                for (who, detail, shift) in [("Owner", user, 6), ("Group", group, 3), ("Others", "everyone else", 0)] {
                    rows.row(who, (!detail.is_empty()).then_some(detail), |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        // Right to left: Execute is laid first so the chips read Read · Write · Execute.
                        for (bit, label) in [(1u32, "Execute"), (2, "Write"), (4, "Read")] {
                            let mask = bit << shift;
                            let mut on = p.mode & mask != 0;
                            if form::chip(ui, label, &mut on).changed() {
                                p.mode = if on { p.mode | mask } else { p.mode & !mask };
                            }
                        }
                    });
                }
                rows.custom(|ui| {
                    ui.horizontal(|ui| {
                        let mono = |t: String| RichText::new(t).monospace().color(pal.text3);
                        ui.label(mono(format::permissions(p.mode, ' ').trim().to_string()));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(mono(format!("{:03o}", p.mode & 0o777)));
                            ui.label(RichText::new("octal").small().color(pal.text3));
                        });
                    });
                });
            });
            if let Some(e) = &p.error {
                ui.add_space(4.0);
                ui.label(RichText::new(e).color(ui.visuals().error_fg_color).small());
            }
            if p.mode != before {
                p.set_mode(ui.ctx(), before);
            }
        }
        ui.add_space(14.0);
        !footer(ui, |ui| ui.add(primary(ui, "Done")).clicked()).inner
    })
}

/// 36123478092 → "36,123,478,092".
fn group_digits(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn open_with(
    app: &mut FerroxApp,
    ctx: &egui::Context,
    paths: &[PathBuf],
    apps: &[App],
    all: &[App],
    show_all: &mut bool,
    filter: &mut String,
) -> bool {
    modal(ctx, "open-with", 420.0, |ui| {
        ui.heading("Open with");
        ui.label(RichText::new(describe(paths)).weak());
        ui.add_space(4.0);
        ui.checkbox(show_all, "Show all applications");
        if *show_all {
            ui.add(
                egui::TextEdit::singleline(filter)
                    .align(egui::Align2::LEFT_CENTER)
                    .hint_text("Search applications")
                    .desired_width(f32::INFINITY),
            );
        }
        let list: Vec<&App> = if *show_all {
            let f = filter.to_lowercase();
            all.iter().filter(|a| a.name.to_lowercase().contains(&f)).collect()
        } else {
            apps.iter().collect()
        };
        let mut chosen = None;
        egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
            if list.is_empty() {
                ui.label(RichText::new("No applications found").weak());
            }
            for (i, a) in list.iter().enumerate() {
                let label = if i == 0 && !*show_all { format!("{}  (default)", a.name) } else { a.name.clone() };
                if ui.add(egui::Button::new(label).frame(false).min_size(egui::vec2(ui.available_width(), 26.0))).clicked() {
                    chosen = Some(a.id.clone());
                }
            }
        });
        if let Some(id) = chosen {
            app.queue.push(Cmd::OpenWithApp(id, paths.to_vec()));
            return false;
        }
        !buttons(ui, "", false).1
    })
}

fn quick_look(app: &mut FerroxApp, ctx: &egui::Context, p: &mut Preview) -> bool {
    use super::preview::Content;
    let screen = ctx.content_rect();
    let size = egui::vec2(screen.width() * 0.75, screen.height() * 0.8);
    // Left and right move through the folder; up and down too, unless the content scrolls.
    let scrolls = matches!(p.content, Content::Code(_) | Content::Pdf(_));
    let step = ctx.input(|i| {
        if i.key_pressed(Key::ArrowRight) || !scrolls && i.key_pressed(Key::ArrowDown) {
            1
        } else if i.key_pressed(Key::ArrowLeft) || !scrolls && i.key_pressed(Key::ArrowUp) {
            -1
        } else {
            0
        }
    });
    if step != 0 {
        let pane = app.pane_mut();
        pane.move_cursor(step, false);
        if pane.archive().is_some() {
            // The next one is still in the archive: it is taken out, then shown.
            app.queue.push(Cmd::Run(Action::QuickLook));
            return false;
        }
        if let Some(c) = pane.cursor.clone() {
            *p = Preview::quick_look(ctx, c);
        }
    }
    // A player's keys: K plays or pauses, J and L skip back and on, M turns the sound off.
    if let Content::Media(pl) = &mut p.content {
        let (k, j, l, m) = ctx.input_mut(|i| {
            let mut c = |key| i.consume_key(egui::Modifiers::NONE, key);
            (c(Key::K), c(Key::J), c(Key::L), c(Key::M))
        });
        if k {
            pl.toggle(ctx);
        }
        if j || l {
            pl.seek_by(ctx, if l { super::player::SEEK_STEP } else { -super::player::SEEK_STEP });
        }
        if m {
            pl.toggle_mute(ctx);
        }
    }
    let close_key = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Space));
    let open_key = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Enter));
    let entry = p.path.as_ref().and_then(|path| app.pane().find(path)).cloned();
    let place = entry.as_ref().and_then(|e| app.pane().row_of(&e.path).map(|i| (i + 1, app.pane().visible.len())));
    let pal = super::theme::Palette::of(ctx);
    let mut close = false;
    let mut open_it = open_key;
    let open = modal(ctx, "quick-look", size.x, |ui| {
        ui.set_height(size.y);
        // Title row: icon, name and what it is; where it is in the folder; Open and Close.
        ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), 40.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
            if let Some(e) = &entry {
                let (r, _) = ui.allocate_exact_size(egui::vec2(32.0, 32.0), egui::Sense::hover());
                super::icons::paint_entry(ui.painter(), r, e, pal.dark);
                ui.add_space(6.0);
            }
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                let name = entry.as_ref().map(|e| e.display_name().to_string()).unwrap_or_default();
                ui.add(egui::Label::new(RichText::new(name).font(super::theme::strong(15.0)).color(pal.text)).truncate());
                let mut sub: Vec<String> = Vec::new();
                if let Some(e) = &entry {
                    sub.push(if e.is_dir() { "Folder".to_string() } else { e.file_kind.label().to_string() });
                }
                if let Some(s) = p.summary() {
                    sub.push(s);
                }
                if let Some(e) = entry.as_ref().filter(|e| !e.is_dir()) {
                    sub.push(format::size(e.size));
                }
                ui.label(RichText::new(sub.join("  ·  ")).size(12.0).color(pal.text3));
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if super::icons::icon_button(ui, Glyph::Close, "Close (Space or Esc)", true).clicked() {
                    close = true;
                }
                if entry.as_ref().is_some_and(|e| !e.is_dir())
                    && super::icons::icon_button(ui, Glyph::ExternalLink, "Open with the default app (Enter)", true).clicked()
                {
                    open_it = true;
                }
                if let Some((n, of)) = place {
                    ui.add_space(6.0);
                    ui.label(RichText::new(format!("{n} of {of}")).size(12.0).color(pal.text3));
                }
            });
        });
        ui.add_space(10.0);
        preview::content(ui, p, entry.as_ref());
        true
    });
    if open_it && let Some(path) = p.path.clone() {
        app.queue.push(Cmd::Open(vec![path]));
        close = true;
    }
    open && !close_key && !close
}

/// The command palette: every command and (while searching) your places, found by a few letters.
/// It sits in the upper third of the window, as such palettes do, so the eye finds it where the
/// typing is. Arrow keys move the highlight (which glides) and scroll it into view; the wheel
/// scrolls freely, and the pointer moves the highlight only when the pointer itself moves.
fn palette(app: &mut FerroxApp, ctx: &egui::Context, query: &mut String, selected: &mut usize) -> bool {
    use super::theme::{self, Palette};
    use egui::{Align2, Color32, CornerRadius, Rect, Sense, Stroke, pos2, vec2};

    enum Item {
        Run(Action),
        Go(PathBuf),
    }
    struct Choice {
        label: String,
        keys: Vec<&'static str>,
        glyph: Glyph,
        item: Item,
        /// The label's characters (by index) that the query matched.
        hits: Vec<usize>,
        group: &'static str,
    }
    enum Line {
        Head(&'static str),
        Choice(usize),
    }
    const WIDTH: f32 = 600.0;
    const ROW: f32 = 38.0;
    const HEAD: f32 = 30.0;
    const LIST_MAX: f32 = 372.0;
    const SIDE: f32 = 8.0;

    let p = Palette::of(ctx);
    let q = query.trim().to_lowercase();
    let mut choices: Vec<Choice> = Vec::new();
    if !q.is_empty() {
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let mut places: Vec<(String, PathBuf)> = app.places.user.iter().map(|u| (u.name.to_string(), u.path.clone())).collect();
        places.extend(
            app.settings.bookmarks.iter().map(|b| (b.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(), b.clone())),
        );
        let mut found: Vec<(u8, Choice)> = places
            .into_iter()
            .filter_map(|(name, path)| {
                let label = format!("Go to {name}");
                let (score, hits) = matched(&q, &label)?;
                let glyph = if home.as_ref() == Some(&path) { Glyph::Home } else { Glyph::Folder };
                Some((score, Choice { label, keys: Vec::new(), glyph, item: Item::Go(path), hits, group: "Places" }))
            })
            .collect();
        found.sort_by_key(|f| f.0);
        choices.extend(found.into_iter().map(|f| f.1));
    }
    let mut commands: Vec<(u8, Choice)> = Action::ALL
        .iter()
        .filter(|a| **a != Action::CommandPalette)
        .filter_map(|a| {
            let (score, hits) = if q.is_empty() { (0, Vec::new()) } else { matched(&q, a.label())? };
            let group = if q.is_empty() { a.group() } else { "Commands" };
            Some((
                score,
                Choice {
                    label: a.label().to_string(),
                    keys: a.shortcut_keys(),
                    glyph: palette_glyph(*a),
                    item: Item::Run(*a),
                    hits,
                    group,
                },
            ))
        })
        .collect();
    // Best matches first: the label starts with the query, then a word does, then it is inside.
    commands.sort_by_key(|c| c.0);
    choices.extend(commands.into_iter().map(|c| c.1));

    // The lines, with a heading wherever the group changes, and where each starts.
    let mut lines: Vec<(Line, f32)> = Vec::new();
    let mut y = 4.0;
    let mut group = "";
    for (i, c) in choices.iter().enumerate() {
        if c.group != group {
            group = c.group;
            lines.push((Line::Head(group), y));
            y += HEAD;
        }
        lines.push((Line::Choice(i), y));
        y += ROW;
    }
    let content_h = y + 4.0;
    let n = choices.len();

    let salt = ("palette", 0u64);
    let mem = egui::Id::unique("ferrox-palette");
    let (last_query, scroll_offset, view_h): (String, f32, f32) = ctx.data(|d| d.get_temp(mem)).unwrap_or((String::new(), 0.0, LIST_MAX));
    let mut keyed = false;
    ctx.input(|i| {
        if i.key_pressed(Key::ArrowDown) {
            *selected = (*selected + 1).min(n.saturating_sub(1));
            keyed = true;
        }
        if i.key_pressed(Key::ArrowUp) {
            *selected = selected.saturating_sub(1);
            keyed = true;
        }
    });
    *selected = (*selected).min(n.saturating_sub(1));
    let row_y = |sel: usize| lines.iter().find(|l| matches!(l.0, Line::Choice(c) if c == sel)).map_or(0.0, |l| l.1);
    // Where the list should go: to the top for a new query, just far enough to show a row the
    // keys moved to.
    let jump = if q != last_query {
        Some(0.0)
    } else if keyed && n > 0 {
        let top = row_y(*selected);
        // The first row of a group brings its heading along.
        let top = if top - HEAD <= 4.0 { 0.0 } else { top };
        if top < scroll_offset + 4.0 {
            Some((top - 4.0).max(0.0))
        } else if top + ROW > scroll_offset + view_h - 4.0 {
            Some(top + ROW - view_h + 4.0)
        } else {
            None
        }
    } else {
        None
    };

    let enter = ctx.input(|i| i.key_pressed(Key::Enter));
    let mut run = None;
    let screen = ctx.content_rect();
    let surface = theme::solid(p.popup, if p.dark { Color32::from_rgb(0x26, 0x26, 0x29) } else { Color32::WHITE });
    let frame = egui::Frame::new().fill(surface).stroke(Stroke::new(1.0, p.border)).corner_radius(CornerRadius::same(16)).shadow(
        egui::epaint::Shadow { offset: [0, 18], blur: 50, spread: 0, color: Color32::from_black_alpha(if p.dark { 150 } else { 60 }) },
    );
    let area =
        egui::Modal::default_area(egui::Id::unique("palette")).anchor(Align2::CENTER_TOP, vec2(0.0, (screen.height() * 0.13).max(24.0)));
    let backdrop = Color32::from_black_alpha(if p.dark { 110 } else { 50 });
    let resp = egui::Modal::new(egui::Id::unique("palette")).area(area).frame(frame).backdrop_color(backdrop).show(ctx, |ui| {
        let width = WIDTH.min(screen.width() - 48.0);
        ui.set_width(width);
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);

        // The search field: large, unframed, with a magnifier.
        let (field, _) = ui.allocate_exact_size(vec2(width, 58.0), Sense::hover());
        super::icons::paint_glyph(
            ui.painter(),
            Rect::from_center_size(pos2(field.min.x + 28.0, field.center().y), vec2(19.0, 19.0)),
            Glyph::Search,
            p.text3,
        );
        let edit = Rect::from_min_max(pos2(field.min.x + 50.0, field.min.y), pos2(field.max.x - 18.0, field.max.y));
        let r = ui.put(
            edit,
            egui::TextEdit::singleline(query)
                .frame(egui::Frame::NONE)
                .font(theme::body(17.0))
                .align(Align2::LEFT_CENTER)
                .hint_text(RichText::new("Search commands and places…").color(p.text3).size(17.0))
                .desired_width(f32::INFINITY),
        );
        r.request_focus();
        if r.changed() {
            *selected = 0;
        }
        ui.painter().hline(field.x_range(), field.max.y - 0.5, Stroke::new(1.0, p.divider));

        if n == 0 {
            let (rect, _) = ui.allocate_exact_size(vec2(width, 150.0), Sense::hover());
            let c = rect.center() - vec2(0.0, 14.0);
            super::icons::paint_glyph(ui.painter(), Rect::from_center_size(c, vec2(30.0, 30.0)), Glyph::Search, p.text3);
            ui.painter().text(c + vec2(0.0, 32.0), Align2::CENTER_CENTER, "No commands match", theme::strong(14.0), p.text2);
            ui.painter().text(
                c + vec2(0.0, 52.0),
                Align2::CENTER_CENTER,
                "Try fewer letters, or another word.",
                theme::body(12.5),
                p.text3,
            );
        } else {
            let pointer_moved = ui.input(|i| i.pointer.delta() != egui::Vec2::ZERO);
            let area = super::files::smooth_area(ui, salt, jump).max_height(LIST_MAX).auto_shrink([false, true]);
            let out = area.show(ui, |ui| {
                let (content, _) = ui.allocate_exact_size(vec2(width, content_h), Sense::hover());
                let top = content.min.y;
                // The highlight glides from row to row; a new query puts it in place at once.
                let target = row_y(*selected);
                let glide_id = egui::Id::unique(("palette-pill", last_query == q, q.len()));
                let pill_y = ui.ctx().animate_value_with_time(glide_id, target, 0.11);
                let pill = Rect::from_min_size(pos2(content.min.x + SIDE, top + pill_y), vec2(width - SIDE * 2.0, ROW));
                ui.painter().rect_filled(pill, 9.0, p.accent.gamma_multiply(if p.dark { 0.18 } else { 0.13 }));

                for (line, ly) in &lines {
                    let rect = Rect::from_min_size(
                        pos2(content.min.x + SIDE, top + ly),
                        vec2(width - SIDE * 2.0, if matches!(line, Line::Head(_)) { HEAD } else { ROW }),
                    );
                    if !ui.is_rect_visible(rect) {
                        continue;
                    }
                    match line {
                        Line::Head(title) => {
                            ui.painter().text(
                                pos2(rect.min.x + 12.0, rect.max.y - 9.0),
                                Align2::LEFT_BOTTOM,
                                title.to_uppercase(),
                                theme::strong(10.5),
                                p.text3,
                            );
                        }
                        Line::Choice(i) => {
                            let c = &choices[*i];
                            let on = *i == *selected;
                            let resp = ui.interact(rect, egui::Id::unique(("palette-row", *i)), Sense::click());
                            if resp.hovered() && pointer_moved {
                                *selected = *i;
                            }
                            if resp.clicked() {
                                run = Some(*i);
                            }
                            let glyph_rect = Rect::from_center_size(pos2(rect.min.x + 22.0, rect.center().y), vec2(17.0, 17.0));
                            super::icons::paint_glyph(ui.painter(), glyph_rect, c.glyph, if on { p.accent } else { p.text2 });
                            let galley = ui.fonts_mut(|f| f.layout_job(highlighted(&c.label, &c.hits, &p)));
                            ui.painter().galley(pos2(rect.min.x + 44.0, rect.center().y - galley.size().y / 2.0), galley, p.text);
                            keycaps(ui, &c.keys, pos2(rect.max.x - 10.0, rect.center().y), &p);
                        }
                    }
                }
            });
            ctx.data_mut(|d| d.insert_temp(mem, (q.clone(), out.state.clamped_offset().y, out.inner_rect.height())));
            super::files::remember_scroll(ui, salt, &out);
        }
        if n == 0 {
            ctx.data_mut(|d| d.insert_temp(mem, (q.clone(), 0.0, LIST_MAX)));
        }

        // Keys to know.
        let (foot, _) = ui.allocate_exact_size(vec2(width, 40.0), Sense::hover());
        ui.painter().hline(foot.x_range(), foot.min.y + 0.5, Stroke::new(1.0, p.divider));
        let mut x = foot.min.x + 16.0;
        let cy = foot.center().y + 1.0;
        for (keys, what) in [(&["↑", "↓"][..], "move"), (&["Enter"][..], "run"), (&["Esc"][..], "close")] {
            x = keycaps_left(ui, keys, pos2(x, cy), &p) + 6.0;
            let g = ui.fonts_mut(|f| f.layout_no_wrap(what.to_string(), theme::body(12.0), p.text3));
            ui.painter().galley(pos2(x, cy - g.size().y / 2.0), g.clone(), p.text3);
            x += g.size().x + 18.0;
        }
        let count = if q.is_empty() { format::count(n, "command", "commands") } else { format::count(n, "result", "results") };
        ui.painter().text(pos2(foot.max.x - 16.0, cy), Align2::RIGHT_CENTER, count, theme::body(12.0), p.text3);
        true
    });
    let open = resp.inner && !resp.should_close();
    if enter && n > 0 {
        run = Some(*selected);
    }
    if let Some(i) = run {
        match choices.swap_remove(i).item {
            Item::Run(a) => app.queue.push(Cmd::Run(a)),
            Item::Go(p) => app.queue.push(Cmd::Go(Location::Dir(p))),
        }
        return false;
    }
    open
}

/// The palette's icon for a command: the menus' icon, or one that fits where menus have none.
fn palette_glyph(a: Action) -> Glyph {
    use Action::*;
    super::menus::glyph(a).unwrap_or(match a {
        CloseTab | Quit => Glyph::Close,
        ReopenTab => Glyph::RestoreItem,
        NextTab | Forward => Glyph::Forward,
        PrevTab | Back => Glyph::Back,
        Up => Glyph::Up,
        Home => Glyph::Home,
        FocusAddress => Glyph::Link,
        Find => Glyph::Search,
        SwitchPane => Glyph::DualPane,
        ZoomIn => Glyph::Plus,
        ZoomOut | ZoomReset => Glyph::ViewGrid,
        SelectAll | InvertSelection => Glyph::Check,
        _ => Glyph::ChevronRight,
    })
}

/// The label with the matched letters in the accent and the semibold weight.
fn highlighted(label: &str, hits: &[usize], p: &super::theme::Palette) -> egui::text::LayoutJob {
    use super::theme;
    let mut job = egui::text::LayoutJob::default();
    for (i, ch) in label.chars().enumerate() {
        let hit = hits.contains(&i);
        let format = egui::TextFormat {
            font_id: if hit { theme::strong(14.0) } else { theme::body(14.0) },
            color: if hit { p.accent } else { p.text },
            ..Default::default()
        };
        job.append(ch.encode_utf8(&mut [0; 4]), 0.0, format);
    }
    job
}

/// Keycaps ending at `right` (vertically centred on it).
fn keycaps(ui: &egui::Ui, keys: &[&str], right: egui::Pos2, p: &super::theme::Palette) {
    let widths: Vec<f32> = keys.iter().map(|k| keycap_width(ui, k)).collect();
    let total: f32 = widths.iter().sum::<f32>() + 4.0 * keys.len().saturating_sub(1) as f32;
    keycaps_left(ui, keys, egui::pos2(right.x - total, right.y), p);
}

fn keycap_width(ui: &egui::Ui, key: &str) -> f32 {
    let g = ui.fonts_mut(|f| f.layout_no_wrap(key.to_string(), super::theme::body(11.5), egui::Color32::WHITE));
    (g.size().x + 12.0).max(22.0)
}

/// Keycaps starting at `left`; returns where they end.
fn keycaps_left(ui: &egui::Ui, keys: &[&str], left: egui::Pos2, p: &super::theme::Palette) -> f32 {
    let mut x = left.x;
    let fill = if p.dark { egui::Color32::from_white_alpha(14) } else { egui::Color32::from_black_alpha(9) };
    for k in keys {
        let w = keycap_width(ui, k);
        let r = egui::Rect::from_min_size(egui::pos2(x, left.y - 11.0), egui::vec2(w, 22.0));
        ui.painter().rect(r, 6.0, fill, egui::Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
        // A slightly heavier lower edge, as a key has.
        ui.painter().hline(r.x_range().expand(-4.0), r.max.y - 0.5, egui::Stroke::new(1.0, p.border));
        let g = ui.fonts_mut(|f| f.layout_no_wrap(k.to_string(), super::theme::body(11.5), p.text2));
        ui.painter().galley(r.center() - g.size() / 2.0, g, p.text2);
        x += w + 4.0;
    }
    x - 4.0
}

/// Whether the query matches the text, how well (0: the text starts with it; 1: a word does;
/// 2: it is inside; 3: its letters come in order), and which characters of the text it matched.
fn matched(query: &str, text: &str) -> Option<(u8, Vec<usize>)> {
    if !fuzzy(query, text) {
        return None;
    }
    let lower: Vec<char> = text.chars().map(|c| c.to_lowercase().next().unwrap_or(c)).collect();
    let q: Vec<char> = query.chars().collect();
    if !q.is_empty()
        && let Some(at) = (0..lower.len().saturating_sub(q.len() - 1)).find(|&i| lower[i..].starts_with(&q))
    {
        let word = at == 0 || !lower[at - 1].is_alphanumeric();
        let score = if at == 0 {
            0
        } else if word {
            1
        } else {
            2
        };
        return Some((score, (at..at + q.len()).collect()));
    }
    let mut hits = Vec::new();
    let mut from = 0;
    for c in query.chars().filter(|c| !c.is_whitespace()) {
        let i = (from..lower.len()).find(|&i| lower[i] == c)?;
        hits.push(i);
        from = i + 1;
    }
    Some((3, hits))
}

/// Every character of the query appears in order in the text ("nf" matches "New folder").
fn fuzzy(query: &str, text: &str) -> bool {
    let mut chars = text.to_lowercase().chars().collect::<Vec<_>>().into_iter();
    query.chars().filter(|c| !c.is_whitespace()).all(|q| chars.any(|c| c == q))
}

#[cfg(test)]
mod tests {
    use super::{fuzzy, group_digits};

    #[test]
    fn digit_groups() {
        assert_eq!(group_digits(0), "0");
        assert_eq!(group_digits(999), "999");
        assert_eq!(group_digits(1000), "1,000");
        assert_eq!(group_digits(36123478092), "36,123,478,092");
    }

    #[test]
    fn fuzzy_matching() {
        assert!(fuzzy("nf", "New folder"));
        assert!(fuzzy("", "anything"));
        assert!(!fuzzy("zz", "New folder"));
        assert!(fuzzy("show hid", "Show hidden files"));
    }
}
