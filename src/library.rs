use crate::{
    desk::{self, Work},
    model::{Snapshot, digest, parse},
};
use anyhow::{Context, Result, ensure};
use chrono::{DateTime, Utc};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

pub const CAPACITY: usize = 512;

#[derive(Clone)]
pub struct Card {
    pub path: PathBuf,
    pub name: String,
    pub captured: DateTime<Utc>,
    pub counts: [usize; 4],
    pub warnings: usize,
    checksum: String,
}

impl Card {
    fn from(path: PathBuf, data: &Snapshot, text: &str) -> Self {
        Self {
            path,
            name: data.name.clone(),
            captured: data.captured,
            counts: data.counts(),
            warnings: data.warnings(),
            checksum: digest(text),
        }
    }
    pub fn label(&self) -> String {
        format!(
            "{} · {}",
            self.name,
            self.captured.format("%Y-%m-%d %H:%M UTC")
        )
    }
    pub fn load(&self) -> Result<Snapshot> {
        ensure!(
            fs::symlink_metadata(&self.path)?.file_type().is_file(),
            "Snapshot is no longer a regular file. Refresh Library."
        );
        let text = desk::read(&self.path)?;
        ensure!(
            digest(&text) == self.checksum,
            "This snapshot changed on disk. Refresh Library before continuing."
        );
        parse(&text)
    }
    pub fn rename(&self, name: String, work: &Work) -> Result<(Self, Snapshot)> {
        let mut s = self.load()?;
        s.name = name;
        let bytes = s.encode()?;
        work.step("Saving the new name…")?;
        desk::write(&self.path, &bytes)?;
        let card = Self::from(self.path.clone(), &s, std::str::from_utf8(&bytes)?);
        Ok((card, s))
    }
    pub fn remove(&self, work: &Work) -> Result<()> {
        self.load()?;
        work.check()?;
        fs::remove_file(&self.path)
            .context("Could not delete this snapshot. Check local folder access.")
    }
}

#[derive(Default)]
pub struct Catalog {
    pub cards: Vec<Card>,
    pub issues: Vec<String>,
}

impl Catalog {
    pub fn sort(&mut self) {
        self.cards.sort_by_key(|c| std::cmp::Reverse(c.captured));
    }
    pub fn find(&self, selected: Option<&PathBuf>) -> Option<&Card> {
        self.cards.iter().find(|c| Some(&c.path) == selected)
    }
    pub fn available(&self, name: &str, excluding: Option<&Path>) -> bool {
        let key = name.to_lowercase();
        !self
            .cards
            .iter()
            .any(|c| Some(c.path.as_path()) != excluding && c.name.to_lowercase() == key)
    }
}

pub fn scan(dir: &Path, work: &Work) -> Result<Catalog> {
    fs::create_dir_all(dir).context("Cannot access the snapshot library")?;
    let mut catalog = Catalog::default();
    for entry in fs::read_dir(dir)? {
        work.check()?;
        let file = entry?;
        let name = file.file_name();
        let name = name.to_string_lossy();
        if !name.starts_with("snapshot-") || !name.ends_with(".json") {
            continue;
        }
        if catalog.cards.len() + catalog.issues.len() >= CAPACITY {
            catalog.issues.push(format!("Only the first {CAPACITY} snapshot files are indexed. Archive older snapshots before saving more."));
            break;
        }
        if !file.file_type()?.is_file() {
            catalog
                .issues
                .push(format!("Ignored non-regular file {name}"));
            continue;
        }
        if catalog.cards.len().is_multiple_of(10) {
            work.step(&format!(
                "Reading saved snapshots…  {} loaded",
                catalog.cards.len()
            ))?;
        }
        let path = file.path();
        match desk::read(&path).and_then(|text| Ok(Card::from(path.clone(), &parse(&text)?, &text)))
        {
            Ok(card) => catalog.cards.push(card),
            Err(e) => catalog.issues.push(format!("{name}: {e}")),
        }
    }
    catalog.sort();
    Ok(catalog)
}

pub fn save_new(dir: &Path, snapshot: &Snapshot, work: &Work) -> Result<Card> {
    let bytes = snapshot.encode()?;
    fs::create_dir_all(dir)?;
    // Snapshot names never become paths. A collision cannot overwrite an older capture.
    let mut pending = tempfile::Builder::new()
        .prefix("snapshot-")
        .rand_bytes(16)
        .suffix(".pending")
        .tempfile_in(dir)?;
    pending.write_all(&bytes)?;
    pending.as_file().sync_all()?;
    work.check()?;
    let path = pending.path().with_extension("json");
    pending
        .persist_noclobber(&path)
        .map_err(|e| e.error)
        .context("Could not save this snapshot. No existing capture was replaced.")?;
    Ok(Card::from(path, snapshot, std::str::from_utf8(&bytes)?))
}
