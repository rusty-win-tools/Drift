use crate::{
    compare::{Data, Row, Status},
    desk::{metrics, pages},
    model::{CATEGORIES, Category, Coverage, SOURCES, Snapshot},
    plot::{Point, bars},
};
use pulse_ui::{Palette, badge, egui::*, empty, item, panel, section, small};

pub fn coverage(ui: &mut Ui, t: Palette, snapshot: &Snapshot) {
    for source in SOURCES {
        let b = &snapshot.sources[&source];
        ui.horizontal_wrapped(|ui| {
            ui.strong(source.label());
            ui.label(format!("{} items", b.items.len()));
            ui.colored_label(
                if b.coverage == Coverage::Complete {
                    t.accent
                } else {
                    t.warning
                },
                b.coverage.label(),
            );
        });
        if !b.note.is_empty() {
            ui.label(small(t, &b.note));
        }
    }
}

#[derive(Default)]
pub struct Browser {
    category: Option<Category>,
    status: usize,
    page: usize,
    query: String,
    by_name: bool,
    pub detail: Option<usize>,
}

impl Browser {
    fn matches(&self, row: &Row) -> bool {
        if self.category.is_some_and(|c| row.source.category() != c) {
            return false;
        }
        match self.status {
            0 => row.status != Status::Same,
            1 => row.status == Status::Added,
            2 => row.status == Status::Removed,
            3 => row.status == Status::Changed,
            4 => row.status == Status::Unverified,
            5 => row.status == Status::Same,
            _ => true,
        }
    }

    fn summary(&mut self, ui: &mut Ui, t: Palette, data: &Data) {
        let mut changes = [0; 4];
        let mut unknown = [0; 4];
        let mut statuses = [0; 6];
        for row in &data.rows {
            let index = row.source.category() as usize;
            statuses[row.status as usize] += 1;
            if row.status.difference() || row.status == Status::Present {
                changes[index] += 1;
            }
            if row.status == Status::Unverified {
                unknown[index] += 1;
            }
        }
        if let Some(before) = &data.before {
            if before.captured > data.after.captured {
                ui.colored_label(
                    t.warning,
                    "A is newer than B. Changes are shown in reverse time order.",
                );
            }
            metrics(
                ui,
                t,
                &[
                    (
                        "Added",
                        statuses[Status::Added as usize].to_string(),
                        "Only in B",
                    ),
                    (
                        "Removed",
                        statuses[Status::Removed as usize].to_string(),
                        "Only in A",
                    ),
                    (
                        "Changed",
                        statuses[Status::Changed as usize].to_string(),
                        "Matched item, new fields",
                    ),
                ],
            );
            ui.label(small(t, format!("{} unchanged   ·   {} unverified   ·   Counts cover all categories before filtering", statuses[Status::Same as usize], statuses[Status::Unverified as usize])));
        } else {
            ui.label(small(
                t,
                format!(
                    "{} items · Captured {} UTC · Select a row to inspect recorded fields",
                    data.after.total(),
                    data.after.captured.format("%Y-%m-%d %H:%M:%S")
                ),
            ));
        }
        let warnings = data.after.warnings() + data.before.as_ref().map_or(0, Snapshot::warnings);
        let label = if warnings > 0 {
            RichText::new(format!(
                "Coverage · {warnings} partial or unavailable sources"
            ))
            .color(t.warning)
        } else {
            RichText::new("Source coverage · all sources read")
        };
        ui.collapsing(label, |ui| {
            if let Some(a) = &data.before {
                ui.label(section(format!("A · {}", a.name)));
                coverage(ui, t, a);
            }
            ui.label(section(&data.after.name));
            coverage(ui, t, &data.after);
            ui.label(small(t, "A missing entry on an incomplete side is unverified, not a confirmed addition or removal."));
        });
        if warnings > 0 && data.before.is_some() {
            ui.label(small(t, "Coverage differs or is incomplete. Check unverified rows and source notes before drawing conclusions."));
        }
        ui.collapsing("Category breakdown", |ui| {
            let points = CATEGORIES.map(|c| {
                let i = c as usize;
                Point {
                    label: String::new(),
                    value: Some(f64::from(changes[i])),
                    extra: Some(f64::from(unknown[i])),
                    hint: format!(
                        "{}: {} {} · {} unverified",
                        c.label(),
                        changes[i],
                        if data.before.is_some() {
                            "confirmed changes"
                        } else {
                            "items"
                        },
                        unknown[i]
                    ),
                }
            });
            if let Some(i) = bars(ui, t, &points, "items") {
                self.category = Some(CATEGORIES[i]);
                self.page = 0;
                self.status = 0;
                self.query.clear();
            }
            ui.columns(4, |cols| {
                for (i, col) in cols.iter_mut().enumerate() {
                    col.vertical_centered(|ui| {
                        ui.label(format!("{} · {}", CATEGORIES[i].label(), changes[i]));
                    });
                }
            });
            if data.before.is_some() {
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(t.series[0], "Confirmed changes");
                    ui.colored_label(t.series[1], "Unverified");
                });
            }
        });
    }

    pub fn show(&mut self, ui: &mut Ui, t: Palette, data: &Data) {
        self.summary(ui, t, data);
        ui.horizontal_wrapped(|ui| {
            if ui
                .selectable_value(&mut self.category, None, "All categories")
                .changed()
            {
                self.page = 0;
            }
            for cat in CATEGORIES {
                if ui
                    .selectable_value(&mut self.category, Some(cat), cat.label())
                    .changed()
                {
                    self.page = 0;
                }
            }
        });
        if data.before.is_some() {
            ui.horizontal_wrapped(|ui| {
                for (i, text) in [
                    "Differences",
                    "Added",
                    "Removed",
                    "Changed",
                    "Unverified",
                    "Unchanged",
                    "All",
                ]
                .iter()
                .enumerate()
                {
                    if ui.selectable_value(&mut self.status, i, *text).changed() {
                        self.page = 0;
                    }
                }
            });
        }
        ui.horizontal_wrapped(|ui| {
            let r = pulse_ui::search(
                ui,
                &mut self.query,
                "Name, version, publisher or field · Ctrl+F",
                300.,
            );
            if r.gained_focus() {
                r.scroll_to_me(Some(Align::Center));
            }
            if r.changed() {
                self.page = 0;
            }
            if ui.checkbox(&mut self.by_name, "Sort by name").changed() {
                self.page = 0;
            }
            if ui.button("Reset").clicked() {
                *self = Self::default();
            }
        });
        let q = self.query.trim().to_lowercase();
        let indices = data
            .alphabetical
            .iter()
            .enumerate()
            .map(|(i, &sorted)| if self.by_name { sorted } else { i })
            .filter(|&i| self.matches(&data.rows[i]) && data.rows[i].search.contains(&q))
            .collect::<Vec<_>>();
        if indices.is_empty() {
            let identical = data.before.is_some()
                && data.rows.iter().all(|r| r.status == Status::Same)
                && self.status == 0
                && q.is_empty();
            if identical {
                empty(
                    ui,
                    t,
                    "\u{e73e}",
                    "No differences in observed items",
                    "Show unchanged items to browse matching records. Check source coverage for data Windows could not provide.",
                );
            } else {
                empty(
                    ui,
                    t,
                    "\u{e721}",
                    "No matching rows",
                    "Reset filters, change category or review source coverage.",
                );
            }
            return;
        }
        ui.label(small(
            t,
            format!(
                "{} matching rows · Search includes recorded values on both sides",
                indices.len()
            ),
        ));
        let range = pages(ui, t, &mut self.page, indices.len(), 12);
        for &id in &indices[range] {
            let r = &data.rows[id];
            let prefix = if data.before.is_some() {
                r.status.label()
            } else {
                r.source.category().label()
            };
            let title = format!("{prefix}    ·    {}", data.name(r));
            if item(ui, t, &title, &r.subtitle, false)
                .on_hover_text(&r.subtitle)
                .clicked()
            {
                self.detail = Some(id);
            }
        }
    }

    pub fn inspect(&mut self, ctx: &Context, t: Palette, data: &Data) {
        let Some(row) = self.detail.and_then(|i| data.rows.get(i)) else {
            return;
        };
        let m = Modal::new("item-detail".into()).frame(pulse_ui::card(t)).show(ctx, |ui| {
            ui.set_width(560.);
            ScrollArea::vertical().max_height(ctx.content_rect().height() - 160.).show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    badge(ui, t, row.status.label());
                    ui.strong(row.source.label());
                });
                ui.add(Label::new(section(data.name(row))).wrap());
                if row.status == Status::Unverified {
                    ui.colored_label(t.warning, "A missing item or field coincides with limited coverage. Its addition or removal cannot be verified.");
                }
                if row.rekeyed {
                    ui.label(small(t, "Registration changed. Matched by unique product name and publisher within the same complete registry source. Verify the versions before relying on this match."));
                }
                if row.source.category() == Category::Startup {
                    ui.label(small(t, "Only the Run entry name and first approval byte are recorded. Approval markers are undocumented and not proof of effective launch state. Command text is never read."));
                }
                if let Some(before) = &data.before {
                    ui.columns(2, |cols| {
                        cols[0].strong(format!("A · {}", before.name));
                        cols[1].strong(format!("B · {}", data.after.name));
                    });
                }
                for (key, left, right) in data.fields(row) {
                    let changed = data.before.is_some() && left != right;
                    ui.separator();
                    ui.colored_label(if changed { t.accent } else { t.sub }, if changed { format!("{key} · different") } else { key.to_owned() });
                    if data.before.is_some() {
                        ui.columns(2, |cols| {
                            cols[0].add(Label::new(left.unwrap_or("—")).wrap().selectable(true));
                            cols[1].add(Label::new(right.unwrap_or("—")).wrap().selectable(true));
                        });
                    } else { ui.add(Label::new(right.unwrap_or("—")).wrap().selectable(true)); }
                }
                let (l, r) = data.entries(row);
                if let Some(e) = r.or(l) { ui.label(small(t, format!("Item identity: {}…   ·   A dash means not recorded.", &e.id[..12]))); }
            });
            ui.button("Close   ·   Esc").clicked()
        });
        if m.inner || m.should_close() {
            self.detail = None;
        }
    }
}

pub fn guide(ui: &mut Ui, t: Palette) {
    for (heading, text) in [
        (
            "Before and after",
            "Capture reads this PC only on request. Name the snapshot, review source coverage, then save it. Import previews a Drift JSON file and saves a new copy. Library stores up to 512 files under the local app folder.",
        ),
        (
            "Compare snapshots",
            "Use an earlier capture as A and a later one as B. Compare the same PC and user account. Review source coverage before interpreting changes. Export all changes and unverified fields to CSV, or export snapshots individually as JSON.",
        ),
        (
            "What is measured",
            "Installed software comes from visible Uninstall registrations. Updates use the QFE provider, not full update history. Drivers use PnP records. Startup covers selected Run entry names and approval markers only, not command text, scheduled tasks or services.",
        ),
        (
            "How identities match",
            "Exact fingerprints match within each source. For software with a changed registration key, a unique matching name and publisher can link the versions. Ambiguous products are kept separate. Drift does not determine why a change happened.",
        ),
        (
            "Privacy and recovery",
            "No network or background service. Snapshots can reveal software, device names and update state. Keep exports private. If a provider is unavailable, try another capture; if a file changed on disk, refresh Library. Delete removes only the selected library file after confirmation.",
        ),
        (
            "Shortcuts",
            "Ctrl+N capture · Ctrl+O import · Ctrl+E export selected inventory or comparison · Ctrl+1–4 views · Ctrl+F search · F5 refresh Library · Ctrl+B sidebar · Tab / Enter select · Esc close",
        ),
    ] {
        panel(ui, t, |ui| {
            ui.label(section(heading));
            ui.label(text);
        });
    }
}
