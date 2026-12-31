#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod capture;
mod compare;
mod desk;
mod library;
mod model;
mod plot;
mod registry;
mod views;

use compare::Data;
use desk::Desk;
use library::{Card, Catalog};
use model::{Snapshot, valid_name};
use pulse_ui::{Palette, Shell, body, eframe, egui::*, header, panel, primary, section, small};
use std::{path::PathBuf, sync::Arc};

const NAV: &[(&str, &str)] = &[
    ("\u{e8b7}", "Library"),
    ("\u{e8ab}", "Compare"),
    ("\u{e9f9}", "Inventory"),
    ("\u{e946}", "Guide"),
];

fn main() {
    pulse_ui::run("Drift", |cc, shell| {
        let mut app = Drift {
            shell,
            job: Desk::default(),
            library: Catalog::default(),
            page: 0,
            library_q: String::new(),
            offset: 0,
            baseline: None,
            target: None,
            active: None,
            inventory: None,
            comparison: None,
            inventory_view: views::Browser::default(),
            change_view: views::Browser::default(),
            dialog: None,
            draft: String::new(),
            focus: false,
        };
        app.refresh(&cc.egui_ctx);
        app
    });
}

struct Drift {
    shell: Shell,
    job: Desk<Done>,
    library: Catalog,
    page: usize,
    library_q: String,
    offset: usize,
    baseline: Option<PathBuf>,
    target: Option<PathBuf>,
    active: Option<PathBuf>,
    inventory: Option<Arc<Data>>,
    comparison: Option<Arc<Data>>,
    inventory_view: views::Browser,
    change_view: views::Browser,
    dialog: Option<Dialog>,
    draft: String,
    focus: bool,
}

enum Done {
    Catalog(Catalog),
    Preview(Arc<Snapshot>, bool),
    Saved(Card, Arc<Data>, bool),
    Inventory(PathBuf, Arc<Data>),
    Comparison(Arc<Data>),
    Deleted(PathBuf),
    Exported(PathBuf),
}

#[derive(Clone)]
enum Dialog {
    Capture,
    Preview(Arc<Snapshot>, bool),
    Rename(Card),
    Delete(Card),
}

impl Drift {
    fn directory(&self) -> PathBuf {
        self.shell.dir.join("snapshots")
    }

    fn refresh(&mut self, ctx: &Context) {
        let dir = self.directory();
        self.job
            .start(ctx, "Opening snapshot library…", move |work| {
                Ok(Some(Done::Catalog(library::scan(&dir, work)?)))
            });
    }

    fn open_dialog(&mut self, dialog: Dialog, draft: String) {
        self.job.error = None;
        self.dialog = Some(dialog);
        self.draft = draft;
        self.focus = true;
    }

    fn new_snapshot(&mut self) {
        self.open_dialog(
            Dialog::Capture,
            chrono::Utc::now()
                .format("Snapshot %Y-%m-%d %H%M%S UTC")
                .to_string(),
        );
    }

    fn capture(&mut self, ctx: &Context) {
        let name = self.draft.trim().to_owned();
        self.job
            .start(ctx, "Reading local inventory…", move |work| {
                let snapshot = capture::capture(name, work)?;
                work.check()?;
                Ok(Some(Done::Preview(Arc::new(snapshot), false)))
            });
    }

    fn import(&mut self, ctx: &Context, path: Option<PathBuf>) {
        self.job
            .start(ctx, "Opening a Drift snapshot…", move |work| {
                let Some(file) = desk::pick(path, &["json"]) else {
                    return Ok(None);
                };
                work.step("Checking format and item identities…")?;
                let snapshot = model::parse(&desk::read(&file)?)?;
                work.check()?;
                Ok(Some(Done::Preview(Arc::new(snapshot), true)))
            });
    }

    fn inspect(&mut self, ctx: &Context, card: Card) {
        self.job.start(ctx, "Loading inventory…", move |work| {
            let inventory = Arc::new(Data::new(None, card.load()?));
            work.check()?;
            Ok(Some(Done::Inventory(card.path, inventory)))
        });
    }

    fn compare(&mut self, ctx: &Context) {
        let Some(a) = self.library.find(self.baseline.as_ref()).cloned() else {
            return;
        };
        let Some(b) = self.library.find(self.target.as_ref()).cloned() else {
            return;
        };
        if a.path == b.path {
            self.shell.notice("Choose two different snapshots.");
            return;
        }
        self.job
            .start(ctx, "Checking snapshot files…", move |work| {
                let before = a.load()?;
                work.step("Matching identities and comparing fields…")?;
                let data = Arc::new(Data::new(Some(before), b.load()?));
                work.check()?;
                Ok(Some(Done::Comparison(data)))
            });
    }

    fn export_snapshot(&mut self, ctx: &Context, card: Card) {
        self.job.start(ctx, "Preparing snapshot…", move |work| {
            let bytes = card.load()?.encode()?;
            let name = card.captured.format("Drift-%Y%m%d-%H%M%S.json").to_string();
            Ok(desk::export(work, &name, &bytes)?.map(Done::Exported))
        });
    }

    fn export_current(&mut self, ctx: &Context) {
        if self.page == 1 {
            if let Some(data) = self.comparison.clone() {
                self.job
                    .start(ctx, "Preparing all differences…", move |work| {
                        let csv = compare::changes_csv(&data)?;
                        Ok(desk::export(work, "Drift-changes.csv", &csv)?.map(Done::Exported))
                    });
            } else {
                self.shell
                    .notice("Run a comparison before exporting changes.");
            }
        } else if let Some(card) = self.library.find(self.active.as_ref()).cloned() {
            self.export_snapshot(ctx, card);
        } else {
            self.shell.notice("Choose a snapshot in Library first.");
        }
    }

    fn ensure_selection(&mut self) {
        let latest = self.library.cards.first().map(|c| c.path.clone());
        if self.library.find(self.active.as_ref()).is_none() {
            self.active = latest.clone();
        }
        if self.library.find(self.target.as_ref()).is_none() {
            self.target = latest;
        }
        if self.library.find(self.baseline.as_ref()).is_none() || self.baseline == self.target {
            self.baseline = self
                .library
                .cards
                .iter()
                .find(|c| Some(&c.path) != self.target.as_ref())
                .map(|c| c.path.clone());
        }
    }

    fn finish_job(&mut self, done: Done) {
        match done {
            Done::Catalog(catalog) => {
                self.library = catalog;
                self.ensure_selection();
                self.comparison = None;
                self.inventory = None;
                self.change_view = views::Browser::default();
                self.inventory_view = views::Browser::default();
                self.page = 0;
            }
            Done::Preview(snapshot, imported) => {
                let name = snapshot.name.clone();
                self.open_dialog(Dialog::Preview(snapshot, imported), name);
            }
            Done::Inventory(path, data) => {
                self.active = Some(path);
                self.inventory = Some(data);
                self.inventory_view = views::Browser::default();
                self.page = 2;
            }
            Done::Comparison(data) => {
                self.comparison = Some(data);
                self.change_view = views::Browser::default();
                self.page = 1;
            }
            Done::Saved(card, data, new) => {
                self.dialog = None;
                self.library.cards.retain(|old| old.path != card.path);
                if new {
                    self.baseline = self
                        .library
                        .cards
                        .iter()
                        .find(|c| c.captured <= card.captured)
                        .map(|c| c.path.clone());
                    self.target = Some(card.path.clone());
                }
                self.active = Some(card.path.clone());
                self.library.cards.push(card);
                self.library.sort();
                self.ensure_selection();
                self.inventory = Some(data);
                self.inventory_view = views::Browser::default();
                self.comparison = None;
                self.library_q.clear();
                self.offset = 0;
                self.page = if new { 2 } else { 0 };
                self.shell.notice(if new {
                    "Snapshot saved to Library"
                } else {
                    "Snapshot renamed"
                });
            }
            Done::Deleted(path) => {
                self.dialog = None;
                self.library.cards.retain(|c| c.path != path);
                if self.active.as_ref() == Some(&path) {
                    self.inventory = None;
                }
                self.comparison = None;
                self.ensure_selection();
                self.page = 0;
                self.shell.notice("Deleted the local snapshot");
            }
            Done::Exported(path) => self.shell.notice(format!("Saved {}", path.display())),
        }
    }

    fn dialog(&mut self, ctx: &Context, t: Palette) {
        let Some(dialog) = self.dialog.clone() else {
            return;
        };
        let busy = self.job.busy();
        let mut close = false;
        let modal = Modal::new("snapshot-action".into()).frame(pulse_ui::card(t)).show(ctx, |ui| {
            ui.set_width(550.);
            let (title, action) = match dialog {
                Dialog::Capture => ("Name a snapshot", "Start capture"),
                Dialog::Preview(_, true) => ("Review imported snapshot", "Save a local copy"),
                Dialog::Preview(_, false) => ("Review capture", "Save snapshot"),
                Dialog::Rename(_) => ("Rename snapshot", "Save name"),
                Dialog::Delete(_) => ("Delete local snapshot?", "Delete permanently"),
            };
            ui.label(section(title));
            let deleting = matches!(dialog, Dialog::Delete(_));
            let excluding = if let Dialog::Rename(card) = &dialog { Some(card.path.as_path()) } else { None };
            let mut valid = true;
            if !deleting {
                let response = ui.add_enabled(!busy, TextEdit::singleline(&mut self.draft).desired_width(f32::INFINITY).char_limit(80).hint_text("Snapshot name"));
                if self.focus { response.request_focus(); self.focus = false; }
                let name = self.draft.trim();
                if !valid_name(name) { ui.colored_label(t.warning, "Choose a name with 1–80 characters."); valid = false; }
                else if !self.library.available(name, excluding) { ui.colored_label(t.warning, "This name is already in Library. Choose another."); valid = false; }
                if excluding.is_none() && self.library.cards.len() + self.library.issues.len() >= library::CAPACITY {
                    ui.colored_label(t.warning, "Library is full. Export and remove an older snapshot first."); valid = false;
                }
            }
            ScrollArea::vertical().max_height((ctx.content_rect().height() - 300.).max(120.)).show(ui, |ui| {
                match &dialog {
                    Dialog::Capture => {
                        ui.label("Read installed desktop software, QFE updates, PnP drivers and selected Run entry names and approval markers. Review coverage before saving.");
                        ui.label(small(t, "No startup commands, device serials, product keys or account names are requested as fields. Avoid sensitive information in the snapshot name."));
                    }
                    Dialog::Preview(s, imported) => {
                        ui.label(format!("{} items  ·  {} UTC", s.total(), s.captured.format("%Y-%m-%d %H:%M:%S")));
                        if *imported { ui.label(small(t, "This file is not authenticated. Verify its origin and date. The original file stays untouched.")); }
                        views::coverage(ui, t, s);
                    }
                    Dialog::Rename(_) => { ui.label("The capture date and recorded inventory will not change."); }
                    Dialog::Delete(card) => {
                        ui.strong(card.label());
                        ui.colored_label(t.danger, "This permanently removes the saved copy from this PC. Export a copy first if you may need it later.");
                        ui.label(small(t, "No programs, Windows settings or original imported files are removed."));
                    }
                }
            });
            self.job.status(ui, t);
            ui.horizontal_wrapped(|ui| {
                if ui.add_enabled(!busy, Button::new(if matches!(dialog, Dialog::Preview(_, _)) { "Discard" } else { "Cancel" })).clicked() { close = true; }
                let color = if deleting { t.danger } else { t.accent };
                if ui.add_enabled(valid && !busy, Button::new(RichText::new(action).color(t.contrast)).fill(color)).clicked() {
                    let name = self.draft.trim().to_owned();
                    match dialog {
                        Dialog::Capture => { self.capture(ctx); close = true; }
                        Dialog::Preview(s, _) => {
                            let dir = self.directory();
                            self.job.start(ctx, "Saving a new library entry…", move |work| {
                                let mut snapshot = (*s).clone();
                                snapshot.name = name;
                                let card = library::save_new(&dir, &snapshot, work)?;
                                Ok(Some(Done::Saved(card, Arc::new(Data::new(None, snapshot)), true)))
                            });
                        }
                        Dialog::Rename(card) => self.job.start(ctx, "Checking the saved copy…", move |work| {
                            let (card, snapshot) = card.rename(name, work)?;
                            Ok(Some(Done::Saved(card, Arc::new(Data::new(None, snapshot)), false)))
                        }),
                        Dialog::Delete(card) => self.job.start(ctx, "Checking the saved copy…", move |work| {
                            card.remove(work)?;
                            Ok(Some(Done::Deleted(card.path)))
                        }),
                    }
                }
            });
        });
        let dismiss = !self.job.busy() && modal.should_close();
        if dismiss && !close && matches!(self.dialog, Some(Dialog::Preview(..))) {
            self.shell
                .notice("Choose Save or Discard to finish reviewing this snapshot.");
        } else if close || dismiss {
            self.dialog = None;
        }
    }

    fn list(&mut self, ui: &mut Ui, t: Palette) {
        if !self.library.issues.is_empty() {
            ui.collapsing(RichText::new(format!("{} library issues · review files", self.library.issues.len())).color(t.warning), |ui| {
                ui.label("Unreadable files were left untouched. Check your backups and refresh the library.");
                for issue in &self.library.issues { ui.label(small(t, issue)); }
            });
        }
        if self.library.cards.is_empty() {
            panel(ui, t, |ui| {
                ui.label(section("What changed on this PC?"));
                ui.label("Save a named snapshot before an update or installation. Capture again afterwards to see item-by-item changes in software, updates, drivers and startup settings.");
                ui.horizontal_wrapped(|ui| {
                    if primary(ui, t, "Capture a baseline").clicked() {
                        self.new_snapshot();
                    }
                    if ui.button("Import a snapshot…").clicked() {
                        self.import(ui.ctx(), None);
                    }
                });
                ui.label(small(t, "Local and read-only. You review the scope and results before saving. Or drop a Drift JSON file here."));
            });
            views::guide(ui, t);
            return;
        }
        ui.horizontal_wrapped(|ui| {
            if pulse_ui::search(
                ui,
                &mut self.library_q,
                "Find by name or date · Ctrl+F",
                250.,
            )
            .changed()
            {
                self.offset = 0;
            }
            if ui.button("Clear").clicked() {
                self.library_q.clear();
                self.offset = 0;
            }
            if ui
                .add_enabled(
                    self.library.cards.len() >= 2,
                    Button::new("Compare latest two"),
                )
                .clicked()
            {
                self.baseline = Some(self.library.cards[1].path.clone());
                self.target = Some(self.library.cards[0].path.clone());
                self.comparison = None;
                self.compare(ui.ctx());
            }
        });
        let q = self.library_q.trim().to_lowercase();
        let ids: Vec<_> = self
            .library
            .cards
            .iter()
            .enumerate()
            .filter(|(_, c)| q.is_empty() || c.label().to_lowercase().contains(&q))
            .map(|(i, _)| i)
            .collect();
        ui.label(small(
            t,
            format!(
                "{} of {} snapshots · Newest first · A = baseline, B = target",
                ids.len(),
                self.library.cards.len()
            ),
        ));
        let range = desk::pages(ui, t, &mut self.offset, ids.len(), 6);
        for &i in &ids[range] {
            let c = self.library.cards[i].clone();
            panel(ui, t, |ui| {
                ui.horizontal_wrapped(|ui| {
                    if Some(&c.path) == self.baseline.as_ref() {
                        pulse_ui::badge(ui, t, "A");
                    }
                    if Some(&c.path) == self.target.as_ref() {
                        pulse_ui::badge(ui, t, "B");
                    }
                    ui.add(Label::new(section(&c.name)).truncate())
                        .on_hover_text(&c.name);
                });
                let [software, updates, drivers, startup] = c.counts;
                ui.label(small(t, format!("{} UTC    ·    {software} software    ·    {updates} updates    ·    {drivers} drivers    ·    {startup} startup", c.captured.format("%Y-%m-%d %H:%M:%S"))));
                if c.warnings > 0 {
                    ui.colored_label(
                        t.warning,
                        format!("{} sources with limited coverage", c.warnings),
                    );
                }
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Inspect").clicked() {
                        self.inspect(ui.ctx(), c.clone());
                    }
                    if ui.button("Use as A").clicked() {
                        self.baseline = Some(c.path.clone());
                        self.comparison = None;
                    }
                    if ui.button("Use as B").clicked() {
                        self.target = Some(c.path.clone());
                        self.comparison = None;
                    }
                    if ui.button("Export…").clicked() {
                        self.export_snapshot(ui.ctx(), c.clone());
                    }
                    if ui.button("Rename").clicked() {
                        self.open_dialog(Dialog::Rename(c.clone()), c.name.clone());
                    }
                    if ui.button("Delete…").clicked() {
                        self.open_dialog(Dialog::Delete(c.clone()), String::new());
                    }
                });
            });
        }
        if ids.is_empty() {
            ui.label("No matching names or dates. Clear the filter to see all snapshots.");
        }
    }

    fn picker(
        ui: &mut Ui,
        catalog: &Catalog,
        selection: &mut Option<PathBuf>,
        label: &str,
    ) -> bool {
        let old = selection.clone();
        ui.horizontal(|ui| {
            ui.label(label);
            let text = catalog
                .find(selection.as_ref())
                .map(Card::label)
                .unwrap_or_else(|| "Choose snapshot".to_owned());
            ComboBox::from_id_salt(label)
                .width(ui.available_width() - 4.)
                .truncate()
                .selected_text(text)
                .show_ui(ui, |ui| {
                    for c in &catalog.cards {
                        ui.selectable_value(selection, Some(c.path.clone()), c.label());
                    }
                });
        });
        old != *selection
    }

    fn compare_page(&mut self, ui: &mut Ui, t: Palette) {
        if self.library.cards.len() < 2 {
            pulse_ui::empty(
                ui,
                t,
                "\u{e8ab}",
                "Two snapshots needed",
                "Capture or import two versions of the same PC. Select the earlier snapshot as A and the later as B.",
            );
            return;
        }
        let first = Self::picker(ui, &self.library, &mut self.baseline, "A · Baseline");
        let second = Self::picker(ui, &self.library, &mut self.target, "B · Target");
        if first || second {
            self.comparison = None;
        }
        ui.horizontal_wrapped(|ui| {
            if ui.button("Swap").clicked() {
                std::mem::swap(&mut self.baseline, &mut self.target);
                self.comparison = None;
            }
            if primary(ui, t, "Compare A → B").clicked() {
                self.compare(ui.ctx());
            }
            if ui
                .add_enabled(self.comparison.is_some(), Button::new("All changes CSV…"))
                .clicked()
            {
                self.export_current(ui.ctx());
            }
        });
        if self.baseline == self.target {
            ui.colored_label(t.warning, "Choose two different snapshots.");
        }
        if let Some(data) = &self.comparison {
            self.change_view.show(ui, t, data);
        } else {
            ui.label(small(t, "Compare the same PC and account. No machine identifier is collected, so cross-device comparisons are not detected. Missing coverage never counts as a confirmed removal."));
        }
    }

    fn inventory_page(&mut self, ui: &mut Ui, t: Palette) {
        if self.library.cards.is_empty() {
            pulse_ui::empty(
                ui,
                t,
                "\u{e9f9}",
                "No saved inventory",
                "Capture or import a snapshot to explore recorded items.",
            );
            return;
        }
        if Self::picker(ui, &self.library, &mut self.active, "Snapshot") {
            self.inventory = None;
        }
        ui.horizontal_wrapped(|ui| {
            if self.inventory.is_none()
                && primary(ui, t, "Load inventory").clicked()
                && let Some(c) = self.library.find(self.active.as_ref())
            {
                self.inspect(ui.ctx(), c.clone());
            }
            if ui.button("Export JSON…").clicked() {
                self.export_current(ui.ctx());
            }
            if ui.button("Use as target B").clicked() {
                self.target = self.active.clone();
                self.ensure_selection();
                self.comparison = None;
                self.page = 1;
            }
        });
        if let Some(data) = &self.inventory {
            self.inventory_view.show(ui, t, data);
        }
    }
}

impl eframe::App for Drift {
    fn update(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        if !self.job.busy()
            && matches!(self.dialog, Some(Dialog::Preview(..)))
            && ctx.input(|i| i.viewport().close_requested())
        {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.shell
                .notice("Save or discard this snapshot before closing.");
        }
        if let Some(done) = self.job.poll(ctx) {
            self.finish_job(done);
        }
        let modal = self.dialog.is_some()
            || (self.page == 1 && self.change_view.detail.is_some())
            || (self.page == 2 && self.inventory_view.detail.is_some());
        if !modal {
            desk::shortcuts(ctx, &mut self.page, NAV.len());
            if self.job.busy() {
                if ctx.input(|i| !i.raw.dropped_files.is_empty()) {
                    self.shell
                        .notice("Drop one snapshot after the current task finishes.");
                }
            } else {
                let paths = pulse_ui::dropped(ctx);
                if paths.len() > 1 {
                    self.shell.notice("Drop one snapshot at a time.");
                } else if let Some(path) = paths.first() {
                    self.import(ctx, Some(path.clone()));
                } else if desk::key(ctx, Key::N) {
                    self.new_snapshot();
                } else if desk::key(ctx, Key::O) {
                    self.import(ctx, None);
                } else if desk::key(ctx, Key::E) {
                    self.export_current(ctx);
                } else if ctx.input(|i| i.key_pressed(Key::F5)) {
                    self.refresh(ctx);
                }
            }
        }
        self.shell.nav(
            ctx,
            &mut self.page,
            NAV,
            "Ctrl+N   Capture\nCtrl+O   Import\nCtrl+E   Export\nCtrl+1–4   Views",
        );
        let t = self.shell.t;
        body(t).show(ctx, |ui| {
            header(ui, NAV[self.page].1, |ui| {
                ui.add_enabled_ui(!self.job.busy(), |ui| {
                    if primary(ui, t, "Capture…").clicked() {
                        self.new_snapshot();
                    }
                    if ui.button("Import…").clicked() {
                        self.import(ctx, None);
                    }
                    if ui
                        .button("Refresh")
                        .on_hover_text("Reload the local library · F5")
                        .clicked()
                    {
                        self.refresh(ctx);
                    }
                });
            });
            if self.dialog.is_none() {
                self.job.status(ui, t);
            }
            ScrollArea::vertical()
                .id_salt(("page", self.page))
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.add_enabled_ui(!self.job.busy(), |ui| match self.page {
                        0 => self.list(ui, t),
                        1 => self.compare_page(ui, t),
                        2 => self.inventory_page(ui, t),
                        _ => views::guide(ui, t),
                    });
                });
        });
        self.dialog(ctx, t);
        if self.page == 1
            && let Some(data) = &self.comparison
        {
            self.change_view.inspect(ctx, t, data);
        }
        if self.page == 2
            && let Some(data) = &self.inventory
        {
            self.inventory_view.inspect(ctx, t, data);
        }
        self.shell.finish(ctx);
    }
}
