use crate::model::{Category, Coverage, Entry, Field, SOURCES, Snapshot, Source};
use anyhow::{Result, ensure};
use std::collections::HashMap;

#[derive(Clone, Copy, Eq, PartialEq, Ord, PartialOrd, Debug)]
pub enum Status {
    Added,
    Removed,
    Changed,
    Unverified,
    Same,
    Present,
}

impl Status {
    pub fn label(self) -> &'static str {
        match self {
            Self::Added => "Added",
            Self::Removed => "Removed",
            Self::Changed => "Changed",
            Self::Unverified => "Unverified",
            Self::Same => "Unchanged",
            Self::Present => "Present",
        }
    }
    pub fn difference(self) -> bool {
        matches!(self, Self::Added | Self::Removed | Self::Changed)
    }
}

pub struct Row {
    pub source: Source,
    pub status: Status,
    pub rekeyed: bool,
    before: Option<usize>,
    after: Option<usize>,
    pub subtitle: String,
    pub search: String,
}

pub struct Data {
    pub before: Option<Snapshot>,
    pub after: Snapshot,
    pub rows: Vec<Row>,
    pub alphabetical: Vec<usize>,
}

fn lookup(items: &[Entry]) -> HashMap<String, Option<usize>> {
    let mut map = HashMap::new();
    for (i, item) in items.iter().enumerate() {
        if let Some(publisher) = item.field(Field::Publisher) {
            let name = format!("{}\0{publisher}", item.name).to_lowercase();
            map.entry(name)
                .and_modify(|index| *index = None)
                .or_insert(Some(i));
        }
    }
    map
}

fn item(snapshot: &Snapshot, source: Source, id: Option<usize>) -> Option<&Entry> {
    id.map(|i| &snapshot.sources[&source].items[i])
}

fn status(left: Option<&Entry>, right: Option<&Entry>, a: Coverage, b: Coverage) -> Status {
    match (left, right) {
        (Some(l), Some(r)) if l == r => Status::Same,
        (Some(l), Some(r)) => {
            if (a != Coverage::Complete && r.fields.keys().any(|k| !l.fields.contains_key(k)))
                || (b != Coverage::Complete && l.fields.keys().any(|k| !r.fields.contains_key(k)))
            {
                Status::Unverified
            } else {
                Status::Changed
            }
        }
        (None, Some(_)) if a == Coverage::Complete => Status::Added,
        (Some(_), None) if b == Coverage::Complete => Status::Removed,
        _ => Status::Unverified,
    }
}

fn describe(source: Source, left: Option<&Entry>, right: Option<&Entry>) -> String {
    let mut parts = vec![source.label().to_owned()];
    if let Some((l, r)) = left.zip(right) {
        if l.id != r.id {
            parts.push("Registration changed".to_owned());
        }
        if l.name != r.name {
            parts.push(format!("Was {}", l.name));
        }
    }
    for &key in source.category().fields() {
        let a = left.and_then(|x| x.field(key));
        let b = right.and_then(|x| x.field(key));
        if left.is_some() && right.is_some() && left != right {
            if a != b {
                parts.push(format!(
                    "{}: {} → {}",
                    key.label(),
                    a.unwrap_or("—"),
                    b.unwrap_or("—")
                ));
            }
        } else if let Some(value) = b.or(a) {
            parts.push(value.to_owned());
        }
    }
    parts.join("   ·   ")
}

impl Data {
    pub fn new(before: Option<Snapshot>, after: Snapshot) -> Self {
        let mut rows = vec![];
        for source in SOURCES {
            let a = before.as_ref().map(|snapshot| &snapshot.sources[&source]);
            let b = &after.sources[&source];
            let mut push = |first: Option<usize>, second: Option<usize>| {
                let l = before.as_ref().and_then(|s| item(s, source, first));
                let r = item(&after, source, second);
                let status = a
                    .map(|x| status(l, r, x.coverage, b.coverage))
                    .unwrap_or(Status::Present);
                let subtitle = describe(source, l, r);
                let mut search = format!(
                    "{} {} {}",
                    source.category().label(),
                    status.label(),
                    source.label()
                );
                for e in [l, r].into_iter().flatten() {
                    search.push(' ');
                    search.push_str(&e.name);
                    for (key, value) in &e.fields {
                        search.push(' ');
                        search.push_str(key.label());
                        search.push(' ');
                        search.push_str(value);
                    }
                }
                rows.push(Row {
                    source,
                    before: first,
                    after: second,
                    status,
                    subtitle,
                    search: search.to_lowercase(),
                    rekeyed: l.zip(r).is_some_and(|(l, r)| l.id != r.id),
                });
            };
            let Some(a) = a else {
                for i in 0..b.items.len() {
                    push(None, Some(i));
                }
                continue;
            };
            let ids: HashMap<_, _> = b
                .items
                .iter()
                .enumerate()
                .map(|(i, item)| (&item.id, i))
                .collect();
            let mut paired: Vec<Option<usize>> =
                a.items.iter().map(|e| ids.get(&e.id).copied()).collect();
            let mut taken = vec![false; b.items.len()];
            for &j in paired.iter().flatten() {
                taken[j] = true;
            }
            // MSI upgrades can replace the registration key. Never guess across scopes or duplicate products.
            if source.category() == Category::Software
                && a.coverage == Coverage::Complete
                && b.coverage == Coverage::Complete
            {
                let old = lookup(&a.items);
                let new = lookup(&b.items);
                for (key, id) in old {
                    if let (Some(i), Some(&Some(j))) = (id, new.get(&key))
                        && paired[i].is_none()
                        && !taken[j]
                    {
                        paired[i] = Some(j);
                        taken[j] = true;
                    }
                }
            }
            for (i, paired) in paired.into_iter().enumerate() {
                push(Some(i), paired);
            }
            for (j, seen) in taken.into_iter().enumerate() {
                if !seen {
                    push(None, Some(j));
                }
            }
        }
        rows.sort_by_cached_key(|r| {
            let name = item(&after, r.source, r.after)
                .or_else(|| before.as_ref().and_then(|s| item(s, r.source, r.before)))
                .unwrap();
            (r.source.category(), r.status, name.name.to_lowercase())
        });
        let mut alphabetical: Vec<_> = (0..rows.len()).collect();
        alphabetical.sort_by_cached_key(|&i| {
            let r = &rows[i];
            let e = item(&after, r.source, r.after)
                .or_else(|| before.as_ref().and_then(|s| item(s, r.source, r.before)))
                .unwrap();
            e.name.to_lowercase()
        });
        Self {
            before,
            after,
            rows,
            alphabetical,
        }
    }

    pub fn entries(&self, r: &Row) -> (Option<&Entry>, Option<&Entry>) {
        let left = self
            .before
            .as_ref()
            .and_then(|s| item(s, r.source, r.before));
        (left, item(&self.after, r.source, r.after))
    }

    pub fn name(&self, row: &Row) -> &str {
        let (l, r) = self.entries(row);
        &r.or(l).unwrap().name
    }

    pub fn fields(&self, row: &Row) -> Vec<(&'static str, Option<&str>, Option<&str>)> {
        let (left, right) = self.entries(row);
        let mut fields = vec![(
            "Name",
            left.map(|e| e.name.as_str()),
            right.map(|e| e.name.as_str()),
        )];
        for &key in row.source.category().fields() {
            fields.push((
                key.label(),
                left.and_then(|e| e.field(key)),
                right.and_then(|e| e.field(key)),
            ));
        }
        if row.rekeyed {
            fields.push((
                "Registration digest",
                left.map(|e| e.id.as_str()),
                right.map(|e| e.id.as_str()),
            ));
        }
        fields
    }
}

fn quote(s: &str) -> String {
    let escaped = s.replace('"', "\"\"");
    let guard = if s.trim_start().starts_with(['=', '+', '-', '@']) {
        "'"
    } else {
        ""
    };
    format!("\"{guard}{escaped}\"")
}

pub fn changes_csv(data: &Data) -> Result<Vec<u8>> {
    let Some(before) = &data.before else {
        anyhow::bail!("Compare snapshots before exporting changes.")
    };
    let mut output =
        "\u{feff}Baseline,Target,Category,Source,Status,Item,Field,Before,After\r\n".to_owned();
    for row in data.rows.iter().filter(|r| r.status != Status::Same) {
        for (field, l, r) in data.fields(row) {
            if l == r {
                continue;
            }
            let columns = [
                &before.name,
                &data.after.name,
                row.source.category().label(),
                row.source.label(),
                row.status.label(),
                data.name(row),
                field,
                l.unwrap_or_default(),
                r.unwrap_or_default(),
            ]
            .map(quote);
            output.push_str(&columns.join(","));
            output.push_str("\r\n");
            ensure!(
                output.len() <= crate::desk::LIMIT,
                "This change table exceeds 24 MiB. Export the snapshots separately."
            );
        }
    }
    Ok(output.into_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Block, identity, parse};

    fn snapshot() -> Snapshot {
        let when = "2026-04-05T05:30:42Z".parse().unwrap();
        let sources = SOURCES
            .into_iter()
            .map(|source| (source, Block::collected(source, vec![], 0)))
            .collect();
        Snapshot::new("Before".into(), when, sources)
    }
    fn software(key: &str, version: &str) -> Entry {
        let mut e = Entry::new(identity(key), "Example Editor");
        e.put(Field::Publisher, "Example");
        e.put(Field::Version, version);
        e
    }
    fn set(snapshot: &mut Snapshot, source: Source, items: Vec<Entry>) {
        snapshot
            .sources
            .insert(source, Block::collected(source, items, 0));
    }

    #[test]
    fn change_detail_recognizes_unique_product_after_registration_rotation() {
        let mut a = snapshot();
        let mut b = snapshot();
        set(&mut a, Source::Software64, vec![software("old-reg", "1.0")]);
        set(&mut b, Source::Software64, vec![software("new-reg", "2.0")]);
        let data = Data::new(Some(a), b);
        assert_eq!(data.rows.len(), 1);
        let row = &data.rows[0];
        assert_eq!(row.status, Status::Changed);
        assert!(row.rekeyed);
        assert!(row.search.contains("1.0") && row.search.contains("2.0"));
        assert!(
            data.fields(row)
                .contains(&("Version", Some("1.0"), Some("2.0")))
        );
    }

    #[test]
    fn duplicate_titles_and_different_scopes_are_not_merged() {
        let mut a = snapshot();
        let mut b = snapshot();
        set(
            &mut a,
            Source::Software64,
            vec![software("one", "1"), software("two", "2")],
        );
        set(&mut b, Source::Software64, vec![software("three", "3")]);
        set(&mut b, Source::UserSoftware, vec![software("two", "2")]);
        let data = Data::new(Some(a), b);
        assert_eq!(
            data.rows
                .iter()
                .filter(|r| r.status == Status::Added)
                .count(),
            2
        );
        assert_eq!(
            data.rows
                .iter()
                .filter(|r| r.status == Status::Removed)
                .count(),
            2
        );
    }

    #[test]
    fn source_failures_never_turn_into_mass_additions_or_removals() {
        let mut a = snapshot();
        let mut b = snapshot();
        set(
            &mut a,
            Source::Drivers,
            vec![Entry::new(identity("device"), "Example Adapter")],
        );
        b.sources
            .insert(Source::Drivers, Block::unavailable("Provider offline"));
        a.sources
            .insert(Source::Updates, Block::unavailable("No access"));
        set(
            &mut b,
            Source::Updates,
            vec![Entry::new(identity("kb"), "KB123")],
        );
        let data = Data::new(Some(a), b);
        assert_eq!(data.rows.len(), 2);
        assert!(data.rows.iter().all(|r| r.status == Status::Unverified));
    }

    #[test]
    fn distinguish_approval_changes_and_make_csv_safe_for_spreadsheets() {
        let mut a = snapshot();
        let mut b = snapshot();
        let mut entry = Entry::new(identity("run"), "=Example, \"App\"");
        entry.put(Field::Approval, "0x02");
        set(&mut a, Source::UserRun, vec![entry.clone()]);
        entry.put(Field::Approval, "0x03");
        set(&mut b, Source::UserRun, vec![entry]);
        let csv = String::from_utf8(changes_csv(&Data::new(Some(a), b)).unwrap()).unwrap();
        assert!(csv.contains("\"'=Example, \"\"App\"\"\""));
        assert!(csv.contains("\"Approval marker\",\"0x02\",\"0x03\""));
    }

    #[test]
    fn roundtrip_rejects_unknown_payloads_and_duplicate_identities() {
        let mut snapshot = snapshot();
        set(
            &mut snapshot,
            Source::Software32,
            vec![software("id", "1.0")],
        );
        let raw = String::from_utf8(snapshot.encode().unwrap()).unwrap();
        let restored = parse(&raw).unwrap();
        assert_eq!(restored.total(), 1);
        assert!(!raw.contains("UninstallString"));
        assert!(parse(&raw.replace("\"Version\"", "\"Command\"")).is_err());
        assert!(parse(&raw.replace("rusty.drift/1", "other")).is_err());
        snapshot
            .sources
            .get_mut(&Source::Software32)
            .unwrap()
            .items
            .push(software("id", "1.0"));
        assert!(parse(&serde_json::to_string(&snapshot).unwrap()).is_err());
    }
}
