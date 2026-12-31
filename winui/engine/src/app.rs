use anyhow::{Context, Result, anyhow, bail, ensure};
use rusty_drift_engine::{
    capture,
    compare::{self, Data, Status},
    desk::{self, Work},
    library::{self, Card, Catalog},
    model::{self, CATEGORIES, SOURCES, Snapshot},
};
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    thread::{self, JoinHandle},
};

struct Job {
    work: Arc<Work>,
    worker: JoinHandle<Result<Snapshot>>,
}

#[derive(Default)]
pub struct Engine {
    catalog: Catalog,
    job: Option<Job>,
    pending: Option<Snapshot>,
    inventory: Option<Data>,
    comparison: Option<Data>,
}

impl Drop for Engine {
    fn drop(&mut self) {
        if let Some(job) = self.job.take() {
            job.work.cancel();
            let _ = job.worker.join();
        }
    }
}

fn library_dir() -> Result<PathBuf> {
    Ok(crate::data_dir()?.join("snapshots"))
}

fn id(card: &Card) -> &str {
    card.path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
}

fn name(request: &Value, catalog: &Catalog, except: Option<&Path>) -> Result<String> {
    let name = request["name"].as_str().unwrap_or_default().trim();
    ensure!(
        model::valid_name(name),
        "Use a name with 1–80 characters and no line breaks."
    );
    ensure!(
        catalog.available(name, except),
        "A snapshot already uses this name."
    );
    if except.is_none() {
        ensure!(
            catalog.cards.len() + catalog.issues.len() < library::CAPACITY,
            "The library is full. Export and remove an older snapshot first."
        );
    }
    Ok(name.to_owned())
}

fn path(request: &Value) -> Result<&Path> {
    Ok(Path::new(
        request["path"].as_str().context("Choose a local file.")?,
    ))
}

fn summary(snapshot: &Snapshot) -> Value {
    let coverage = SOURCES.map(|source| {
        let block = &snapshot.sources[&source];
        json!({
            "source":source.label(), "count":block.items.len(),
            "status":block.coverage.label(), "note":block.note
        })
    });
    json!({
        "name":snapshot.name, "date":snapshot.captured.format("%Y-%m-%d %H:%M:%S UTC").to_string(),
        "counts":snapshot.counts(), "warnings":snapshot.warnings(), "total":snapshot.total(),
        "coverage":coverage
    })
}

fn overview(data: &Data) -> Value {
    let mut counts = [0; 6];
    let mut differences = [0; 4];
    let mut unknown = [0; 4];
    for row in &data.rows {
        counts[row.status as usize] += 1;
        let index = row.source.category() as usize;
        if row.status.difference() || row.status == Status::Present {
            differences[index] += 1;
        } else if row.status == Status::Unverified {
            unknown[index] += 1;
        }
    }
    let categories = CATEGORIES.map(|c| {
        json!({
            "name":c.label(), "count":differences[c as usize], "unverified":unknown[c as usize]
        })
    });
    json!({
        "before":data.before.as_ref().map(summary), "after":summary(&data.after),
        "reverse":data.before.as_ref().is_some_and(|a|a.captured > data.after.captured),
        "added":counts[Status::Added as usize], "removed":counts[Status::Removed as usize],
        "changed":counts[Status::Changed as usize], "same":counts[Status::Same as usize],
        "unverified":counts[Status::Unverified as usize], "categories":categories
    })
}

fn rows(data: &Data, request: &Value) -> Value {
    let query = request["query"]
        .as_str()
        .unwrap_or_default()
        .trim()
        .to_lowercase();
    let category = request["category"].as_str();
    let source = request["source"].as_str();
    let status = request["status"].as_str();
    let sorted = request["alphabetical"] == true;
    let offset = request["offset"].as_u64().unwrap_or_default() as usize;
    let matches = data
        .alphabetical
        .iter()
        .enumerate()
        .map(|(i, &index)| if sorted { index } else { i })
        .filter(|&i| {
            let row = &data.rows[i];
            let visible = match status {
                Some("Differences") => row.status != Status::Same,
                Some("Confirmed") => row.status.difference(),
                None => true,
                Some(label) => row.status.label() == label,
            };
            visible
                && category.is_none_or(|c| row.source.category().label() == c)
                && source.is_none_or(|s| row.source.label() == s)
                && row.search.contains(&query)
        })
        .collect::<Vec<_>>();
    let items = matches
        .iter()
        .skip(offset)
        .take(100)
        .map(|&i| {
            let row = &data.rows[i];
            let (left, right) = data.entries(row);
            json!({
                "name":data.name(row), "status":row.status.label(), "source":row.source.label(),
                "category":row.source.category().label(), "fields":data.fields(row),
                "rekeyed":row.rekeyed, "summary":row.subtitle,
                "identity":right.or(left).and_then(|entry| entry.id.get(..12))
            })
        })
        .collect::<Vec<_>>();
    json!({"total":matches.len(), "rows":items})
}

impl Engine {
    fn catalog(&mut self, selected: Option<&Card>) -> Value {
        self.inventory = None;
        self.comparison = None;
        let cards = self
            .catalog
            .cards
            .iter()
            .map(|c| {
                json!({
                    "id":id(c), "name":c.name, "label":c.label(),
                    "date":c.captured.format("%Y-%m-%d %H:%M:%S UTC").to_string(),
                    "counts":c.counts, "warnings":c.warnings
                })
            })
            .collect::<Vec<_>>();
        json!({
            "cards":cards, "issues":self.catalog.issues, "selected":selected.map(id),
            "full":self.catalog.cards.len() + self.catalog.issues.len() >= library::CAPACITY
        })
    }

    fn card(&self, key: &Value) -> Result<&Card> {
        let key = key
            .as_str()
            .filter(|s| !s.is_empty())
            .context("Select a saved snapshot.")?;
        self.catalog
            .cards
            .iter()
            .find(|c| id(c) == key)
            .context("Snapshot not found. Refresh the library and select it again.")
    }

    fn review(&mut self, snapshot: Snapshot) -> Result<Value> {
        ensure!(
            self.pending.is_none(),
            "Save or discard the current preview first."
        );
        let preview = summary(&snapshot);
        self.pending = Some(snapshot);
        Ok(preview)
    }

    fn progress(&mut self) -> Result<Value> {
        let job = self
            .job
            .as_ref()
            .context("No capture is active. Start a new capture.")?;
        if !job.worker.is_finished() {
            return Ok(json!({"running":true, "phase":job.work.phase()}));
        }
        let job = self.job.take().unwrap();
        let result = job
            .worker
            .join()
            .map_err(|_| anyhow!("The capture stopped unexpectedly."))?;
        if job.work.cancelled() {
            return Ok(json!({"running":false, "cancelled":true}));
        }
        Ok(json!({"running":false, "cancelled":false, "preview":self.review(result?)?}))
    }

    pub fn handle(&mut self, request: &Value) -> Result<Value> {
        let op = request["op"].as_str().context("Choose an operation.")?;
        if let Some(job) = &self.job {
            match op {
                "cancel" => {
                    job.work.cancel();
                    return Ok(json!(true));
                }
                "progress" => return self.progress(),
                _ => bail!("Finish or cancel the active capture first."),
            }
        }
        match op {
            // A final progress reply can win the race with a Cancel button click.
            "cancel" => Ok(json!(false)),
            "refresh" => {
                self.catalog = library::scan(&library_dir()?, &Work::default())?;
                Ok(self.catalog(None))
            }
            "capture" | "import" => {
                ensure!(
                    self.pending.is_none(),
                    "Save or discard the current preview first."
                );
                if op == "import" {
                    let file = match request.get("inputs") {
                        None => path(request)?,
                        Some(Value::Array(items))
                            if items.len() == 1 && request["path"].is_null() =>
                        {
                            Path::new(items[0].as_str().context("Choose a local snapshot file.")?)
                        }
                        _ => bail!("Choose exactly one Drift JSON snapshot."),
                    };
                    ensure!(crate::store::local(file), "Use a full local snapshot path.");
                    desk::local_file(file, "json")?;
                    return self.review(model::parse(&desk::read(file)?)?);
                }
                let name = name(request, &self.catalog, None)?;
                let work = Arc::new(Work::default());
                let worker = {
                    let work = work.clone();
                    thread::Builder::new()
                        .name("Drift inventory".into())
                        .spawn(move || capture::capture(name, &work))?
                };
                self.job = Some(Job { work, worker });
                Ok(json!(true))
            }
            "discard" => {
                self.pending = None;
                Ok(json!(true))
            }
            "save" | "rename" => {
                let work = Work::default();
                let dir = library_dir()?;
                let mut catalog = library::scan(&dir, &work)?;
                let card = if op == "save" {
                    let pending = self
                        .pending
                        .as_mut()
                        .context("Review a capture or imported snapshot first.")?;
                    pending.name = name(request, &catalog, None)?;
                    let card = library::save_new(&dir, pending, &work)?;
                    self.pending = None;
                    card
                } else {
                    let current = self.card(&request["id"])?;
                    let next = name(request, &catalog, Some(&current.path))?;
                    let (card, _) = current.rename(next, &work)?;
                    catalog.cards.retain(|c| c.path != card.path);
                    card
                };
                catalog.cards.push(card.clone());
                catalog.sort();
                self.catalog = catalog;
                Ok(self.catalog(Some(&card)))
            }
            "delete" => {
                ensure!(request["confirmed"] == true, "Confirm deletion first.");
                let card = self.card(&request["id"])?.clone();
                card.remove(&Work::default())?;
                self.catalog.cards.retain(|c| c.path != card.path);
                Ok(self.catalog(None))
            }
            "inventory" => {
                let data = Data::new(None, self.card(&request["id"])?.load()?);
                let overview = overview(&data);
                self.inventory = Some(data);
                Ok(overview)
            }
            "compare" => {
                let a = self.card(&request["a"])?;
                let b = self.card(&request["b"])?;
                ensure!(a.path != b.path, "Choose two different snapshots.");
                let data = Data::new(Some(a.load()?), b.load()?);
                let overview = overview(&data);
                self.comparison = Some(data);
                Ok(overview)
            }
            "rows" => {
                let data = if request["comparison"] == true {
                    &self.comparison
                } else {
                    &self.inventory
                };
                Ok(rows(
                    data.as_ref()
                        .context("Reopen the snapshots to load the data.")?,
                    request,
                ))
            }
            "export" | "csv" => {
                ensure!(request["confirmed"] == true, "Confirm export first.");
                let (bytes, ext) = if op == "csv" {
                    let data = self
                        .comparison
                        .as_ref()
                        .context("Run a comparison first.")?;
                    (compare::changes_csv(data)?, "csv")
                } else {
                    (self.card(&request["id"])?.load()?.encode()?, "json")
                };
                desk::export(path(request)?, &bytes, ext)?;
                Ok(json!(true))
            }
            _ => bail!("Unknown Drift operation."),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use model::{Block, Entry, Field, Source, identity};

    fn snapshot(name: &str) -> Snapshot {
        let sources = SOURCES
            .into_iter()
            .map(|s| (s, Block::collected(s, vec![], 0)))
            .collect();
        Snapshot::new(
            name.into(),
            "2025-05-06T07:00:00Z".parse().unwrap(),
            sources,
        )
    }

    #[test]
    fn handoff_requires_one_valid_snapshot_and_a_spare_preview() -> Result<()> {
        let fixture = tempfile::tempdir_in(std::env::current_dir()?)?;
        let file = fixture.path().join("one.json");
        let original = snapshot("Example").encode()?;
        std::fs::write(&file, &original)?;
        let mut engine = Engine::default();
        for inputs in [
            json!([]),
            json!([file, file]),
            json!(["\\\\other\\one.json"]),
            json!([fixture.path()]),
        ] {
            assert!(
                engine
                    .handle(&json!({"op":"import","inputs":inputs}))
                    .is_err()
            );
            assert!(engine.pending.is_none());
        }
        let data = engine.handle(&json!({"op":"import","inputs":[file]}))?;
        assert_eq!(data["name"], "Example");
        assert!(
            engine
                .handle(&json!({"op":"import","inputs":[file]}))
                .is_err()
        );
        assert_eq!(std::fs::read(&file)?, original);
        Ok(())
    }

    #[test]
    fn unverified_items_are_searchable_but_not_counted_as_removals() {
        let mut a = snapshot("Before");
        let mut item = Entry::new(identity("usb"), "USB adapter");
        item.put(Field::Provider, "Synthetic");
        a.sources.insert(
            Source::Drivers,
            Block::collected(Source::Drivers, vec![item], 0),
        );
        let mut b = snapshot("After");
        b.sources
            .insert(Source::Drivers, Block::unavailable("Offline"));
        let data = Data::new(Some(a), b);
        let counts = overview(&data);
        assert_eq!(counts["removed"], 0);
        assert_eq!(counts["categories"][2]["unverified"], 1);
        let matches = rows(
            &data,
            &json!({"query":"SYNTHETIC", "category":"Drivers", "status":"Differences"}),
        );
        assert_eq!(matches["rows"][0]["status"], "Unverified");
        assert_eq!(rows(&data, &json!({"status":"Removed"}))["total"], 0);
        assert_eq!(rows(&data, &json!({"status":"Confirmed"}))["total"], 0);
    }

    #[test]
    fn provider_drilldown_distinguishes_similar_names_and_surfaces_field_changes() {
        let mut before = snapshot("Before");
        let mut after = snapshot("After");
        let mut tool = Entry::new(identity("tool"), "Editor");
        tool.put(Field::Version, "1");
        before.sources.insert(
            Source::Software64,
            Block::collected(Source::Software64, vec![tool.clone()], 0),
        );
        tool.put(Field::Version, "2");
        for source in [Source::Software64, Source::Software32] {
            after
                .sources
                .insert(source, Block::collected(source, vec![tool.clone()], 0));
        }
        let data = Data::new(Some(before), after);
        let visible = rows(
            &data,
            &json!({"status":"Confirmed","source":Source::Software64.label()}),
        );
        assert_eq!(visible["total"], 1);
        assert_eq!(visible["rows"][0]["identity"], &tool.id[..12]);
        assert!(
            visible["rows"][0]["summary"]
                .as_str()
                .unwrap()
                .contains("1 → 2")
        );
        assert_eq!(
            rows(
                &data,
                &json!({"status":"Added","source":Source::Software64.label()})
            )["total"],
            0
        );
    }

    #[test]
    fn pending_snapshot_cannot_be_silently_replaced() {
        let mut engine = Engine::default();
        engine.review(snapshot("Original")).unwrap();
        assert!(engine.review(snapshot("Replacement")).is_err());
        assert_eq!(engine.pending.as_ref().unwrap().name, "Original");
        engine.handle(&json!({"op":"discard"})).unwrap();
        assert_eq!(engine.review(snapshot("Next")).unwrap()["name"], "Next");
    }

    #[test]
    fn inventory_sorts_across_sources_before_paging() {
        let mut s = snapshot("Inventory");
        let apps = (0..100)
            .map(|i| Entry::new(identity(&format!("{i}")), &format!("Tool {i:03}")))
            .collect();
        s.sources.insert(
            Source::Software64,
            Block::collected(Source::Software64, apps, 0),
        );
        s.sources.insert(
            Source::UserRun,
            Block::collected(
                Source::UserRun,
                vec![Entry::new(identity("run"), "Agent")],
                0,
            ),
        );
        let data = Data::new(None, s);
        let page = rows(&data, &json!({"alphabetical":true, "offset":100}));
        assert_eq!(page["total"], 101);
        assert_eq!(page["rows"][0]["name"], "Tool 099");
    }
}
