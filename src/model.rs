use anyhow::{Context, Result, ensure};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashSet};

const FORMAT: &str = "rusty.drift/1";
pub const MAX_ITEMS: usize = 20_000;

#[derive(Clone, Copy, Eq, PartialEq, Debug, PartialOrd, Ord)]
pub enum Category {
    Software,
    Updates,
    Drivers,
    Startup,
}

pub const CATEGORIES: [Category; 4] = [
    Category::Software,
    Category::Updates,
    Category::Drivers,
    Category::Startup,
];

impl Category {
    pub fn label(self) -> &'static str {
        match self {
            Self::Software => "Software",
            Self::Updates => "Updates",
            Self::Drivers => "Drivers",
            Self::Startup => "Startup",
        }
    }
    pub fn fields(self) -> &'static [Field] {
        use Field::*;
        match self {
            Self::Software => &[Publisher, Version, Installed],
            Self::Updates => &[Description, Installed],
            Self::Drivers => &[Version, Provider, Class, DriverDate, Inf, Signed],
            Self::Startup => &[Approval],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Source {
    Software64,
    Software32,
    UserSoftware,
    Updates,
    Drivers,
    Run64,
    Run32,
    UserRun,
}

pub const SOURCES: [Source; 8] = [
    Source::Software64,
    Source::Software32,
    Source::UserSoftware,
    Source::Updates,
    Source::Drivers,
    Source::Run64,
    Source::Run32,
    Source::UserRun,
];

impl Source {
    pub fn category(self) -> Category {
        match self {
            Self::Software64 | Self::Software32 | Self::UserSoftware => Category::Software,
            Self::Updates => Category::Updates,
            Self::Drivers => Category::Drivers,
            Self::Run64 | Self::Run32 | Self::UserRun => Category::Startup,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Software64 => "Machine · 64-bit uninstall",
            Self::Software32 => "Machine · 32-bit uninstall",
            Self::UserSoftware => "Current user · uninstall",
            Self::Updates => "Windows · QFE updates",
            Self::Drivers => "Windows · PnP drivers",
            Self::Run64 => "Machine · Run",
            Self::Run32 => "Machine · Run32",
            Self::UserRun => "Current user · Run",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Field {
    Publisher,
    Version,
    Installed,
    Description,
    Provider,
    DriverDate,
    Class,
    Signed,
    Inf,
    Approval,
}

impl Field {
    pub fn label(self) -> &'static str {
        match self {
            Self::Publisher => "Publisher",
            Self::Version => "Version",
            Self::Installed => "Installed date",
            Self::Description => "Description",
            Self::Provider => "Provider",
            Self::DriverDate => "Driver date",
            Self::Class => "Device class",
            Self::Signed => "Signed",
            Self::Inf => "INF file",
            Self::Approval => "Approval marker",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Coverage {
    Complete,
    Partial,
    Unavailable,
}

impl Coverage {
    pub fn label(self) -> &'static str {
        match self {
            Self::Complete => "Read",
            Self::Partial => "Partial",
            Self::Unavailable => "Unavailable",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub id: String,
    pub name: String,
    pub fields: BTreeMap<Field, String>,
}

pub fn digest(s: &str) -> String {
    format!("{:x}", Sha256::digest(s.as_bytes()))
}

pub fn identity(s: &str) -> String {
    digest(&s.to_lowercase())
}

pub fn clean(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

impl Entry {
    pub fn new(id: String, name: &str) -> Self {
        Self {
            id,
            name: clean(name),
            fields: BTreeMap::new(),
        }
    }

    pub fn put(&mut self, field: Field, value: &str) {
        let value = clean(value);
        if !value.is_empty() {
            self.fields.insert(field, value);
        }
    }

    pub fn field(&self, field: Field) -> Option<&str> {
        self.fields.get(&field).map(String::as_str)
    }

    fn valid(&self, source: Source) -> bool {
        self.id.len() == 64
            && self
                .id
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
            && valid_text(&self.name, 1024)
            && self.fields.iter().all(|(key, value)| {
                source.category().fields().contains(key) && valid_text(value, 1024)
            })
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Block {
    pub coverage: Coverage,
    pub note: String,
    pub items: Vec<Entry>,
}

impl Block {
    pub fn unavailable(reason: &str) -> Self {
        Self {
            coverage: Coverage::Unavailable,
            note: reason.to_owned(),
            items: vec![],
        }
    }
    pub fn collected(source: Source, mut rows: Vec<Entry>, mut skipped: usize) -> Self {
        let mut seen = HashSet::new();
        rows.retain(|e| {
            let valid = e.valid(source) && seen.insert(e.id.clone());
            if !valid {
                skipped += 1;
            }
            valid
        });
        rows.sort_by_cached_key(|e| e.name.to_lowercase());
        let coverage = if skipped == 0 {
            Coverage::Complete
        } else {
            Coverage::Partial
        };
        let note = if skipped > 0 {
            format!(
                "{skipped} inaccessible, incomplete or duplicate records / fields. Missing entries may be unverified."
            )
        } else {
            String::new()
        };
        Self {
            coverage,
            items: rows,
            note,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    format: String,
    pub name: String,
    pub captured: DateTime<Utc>,
    pub sources: BTreeMap<Source, Block>,
}

fn valid_text(s: &str, limit: usize) -> bool {
    !s.trim().is_empty() && s.len() <= limit && !s.chars().any(char::is_control)
}

pub fn valid_name(name: &str) -> bool {
    valid_text(name, 320) && name.trim() == name && name.chars().count() <= 80
}

impl Snapshot {
    pub fn new(name: String, captured: DateTime<Utc>, sources: BTreeMap<Source, Block>) -> Self {
        Self {
            format: FORMAT.to_owned(),
            name,
            captured,
            sources,
        }
    }
    pub fn total(&self) -> usize {
        self.sources.values().map(|b| b.items.len()).sum()
    }
    pub fn counts(&self) -> [usize; 4] {
        CATEGORIES.map(|cat| {
            self.sources
                .iter()
                .filter(|(s, _)| s.category() == cat)
                .map(|(_, b)| b.items.len())
                .sum()
        })
    }
    pub fn warnings(&self) -> usize {
        self.sources
            .values()
            .filter(|b| b.coverage != Coverage::Complete)
            .count()
    }

    pub fn validate(&self) -> Result<()> {
        ensure!(self.format == FORMAT, "Not a supported Drift snapshot");
        ensure!(
            valid_name(&self.name),
            "Use a name with 1–80 characters and no line breaks"
        );
        ensure!(
            self.sources.len() == SOURCES.len(),
            "Expected all eight sources, including unavailable sources."
        );
        ensure!(
            self.total() <= MAX_ITEMS,
            "This snapshot exceeds the 20,000 item limit."
        );
        ensure!(
            self.sources
                .values()
                .any(|b| b.coverage != Coverage::Unavailable),
            "All sources are unavailable. Check Windows access and try again."
        );
        for (&source, block) in &self.sources {
            ensure!(
                block.coverage != Coverage::Unavailable || block.items.is_empty(),
                "Unavailable source has records: {}",
                source.label()
            );
            ensure!(
                block.note.len() <= 1024 && !block.note.chars().any(char::is_control),
                "Invalid coverage note"
            );
            let mut seen = HashSet::new();
            for e in &block.items {
                ensure!(
                    e.valid(source),
                    "Invalid field or item identity in {}",
                    source.label()
                );
                ensure!(
                    seen.insert(&e.id),
                    "Duplicate identity in {}",
                    source.label()
                );
            }
        }
        Ok(())
    }
    pub fn encode(&self) -> Result<Vec<u8>> {
        self.validate()?;
        let bytes = serde_json::to_vec_pretty(self)?;
        ensure!(
            bytes.len() <= crate::desk::LIMIT,
            "This snapshot exceeds the 24 MiB limit."
        );
        Ok(bytes)
    }
}

pub fn parse(text: &str) -> Result<Snapshot> {
    let snapshot: Snapshot =
        serde_json::from_str(text).context("Not a recognized Drift JSON snapshot")?;
    snapshot.validate()?;
    Ok(snapshot)
}
