use crate::{
    desk::{Work, decode},
    model::{Block, Entry, Field, MAX_ITEMS, SOURCES, Snapshot, Source, identity},
    registry,
};
use anyhow::{Result, ensure};
use chrono::Utc;
use serde::Deserialize;
use std::collections::BTreeMap;

const POWERSHELL: &str = r"WindowsPowerShell\v1.0\powershell.exe";

// All script text is constant. Neither display names nor any user-provided string is evaluated.
const UPDATES: &str = r#"
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
$items = @(Get-CimInstance -ClassName Win32_QuickFixEngineering -Property HotFixID,Description,InstalledOn -OperationTimeoutSec 20 | ForEach-Object {
    [pscustomobject]@{
        id = [string]$_.HotFixID
        description = [string]$_.Description
        installed = [string]$_.CimInstanceProperties['InstalledOn'].Value
    }
})
[Console]::Out.Write((ConvertTo-Json -InputObject $items -Depth 3 -Compress))
"#;

const DRIVERS: &str = r#"
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
$sha = [System.Security.Cryptography.SHA256]::Create()
$items = @(Get-CimInstance -ClassName Win32_PnPSignedDriver -Property DeviceID,DeviceName,FriendlyName,DriverProviderName,DriverVersion,DriverDate,DeviceClass,InfName,IsSigned -OperationTimeoutSec 35 | ForEach-Object {
    $id = ''
    if ($_.DeviceID) {
        $bytes = [Text.Encoding]::UTF8.GetBytes(([string]$_.DeviceID).ToUpperInvariant())
        $id = [BitConverter]::ToString($sha.ComputeHash($bytes)).Replace('-', '').ToLowerInvariant()
    }
    $name = [string]$_.DeviceName
    if (!$name) { $name = [string]$_.FriendlyName }
    [pscustomobject]@{
        id = $id
        name = $name
        version = [string]$_.DriverVersion
        provider = [string]$_.DriverProviderName
        date = [string]$_.DriverDate
        class = [string]$_.DeviceClass
        inf = [string]$_.InfName
        signed = [string]$_.IsSigned
    }
})
$sha.Dispose()
[Console]::Out.Write((ConvertTo-Json -InputObject $items -Depth 3 -Compress))
"#;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Update {
    id: String,
    description: String,
    installed: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Driver {
    id: String,
    name: String,
    version: String,
    provider: String,
    date: String,
    class: String,
    inf: String,
    signed: String,
}

fn cim_rows(source: Source, text: &str) -> Result<Block> {
    let mut items = vec![];
    if source == Source::Updates {
        let rows: Vec<Update> = serde_json::from_str(text)?;
        ensure!(rows.len() <= MAX_ITEMS, "Update limit exceeded");
        for r in rows {
            let mut e = Entry::new(identity(r.id.trim()), &r.id);
            e.put(Field::Description, &r.description);
            e.put(Field::Installed, &r.installed);
            items.push(e);
        }
    } else {
        let rows: Vec<Driver> = serde_json::from_str(text)?;
        ensure!(rows.len() <= MAX_ITEMS, "Driver limit exceeded");
        for r in rows {
            let mut e = Entry::new(r.id, &r.name);
            e.put(Field::Provider, &r.provider);
            e.put(Field::Version, &r.version);
            e.put(Field::Class, &r.class);
            e.put(Field::DriverDate, &r.date);
            e.put(Field::Signed, &r.signed);
            e.put(
                Field::Inf,
                r.inf.rsplit(['\\', '/']).next().unwrap_or_default(),
            );
            items.push(e);
        }
    }
    if source == Source::Drivers && items.is_empty() {
        return Ok(Block::unavailable(
            "No PnP drivers were returned; coverage cannot be confirmed.",
        ));
    }
    Ok(Block::collected(source, items, 0))
}

fn cim(work: &Work, source: Source) -> Result<Block> {
    let script = if source == Source::Drivers {
        DRIVERS
    } else {
        UPDATES
    };
    let bytes = work.command(
        POWERSHELL,
        &[
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            script,
        ],
        None,
        55,
    )?;
    cim_rows(source, &decode(&bytes)?)
}

pub fn capture(name: String, work: &Work) -> Result<Snapshot> {
    let captured = Utc::now();
    let mut sources = BTreeMap::new();
    for (i, source) in SOURCES.into_iter().enumerate() {
        work.step(&format!("{} of 8   ·   Reading {}…", i + 1, source.label()))?;
        let result = match source {
            Source::Updates | Source::Drivers => cim(work, source),
            _ => registry::read(source, work),
        };
        work.check()?;
        let block = result.unwrap_or_else(|e| {
            let reason = if e.to_string().contains("did not finish") {
                "Windows timed out. Try again after other system activity settles."
            } else if matches!(source, Source::Updates | Source::Drivers) {
                "Could not read the local CIM provider. Windows PowerShell, CIM or policy may block this source."
            } else {
                "Registry source could not be read completely. Check access or try again."
            };
            Block::unavailable(reason)
        });
        sources.insert(source, block);
    }
    work.step("Validating the captured fields…")?;
    let snapshot = Snapshot::new(name, captured, sources);
    snapshot.validate()?;
    ensure!(
        snapshot.total() > 0,
        "No inventory entries were returned. Check Windows registry and CIM access or import an earlier snapshot."
    );
    Ok(snapshot)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Coverage;
    #[test]
    fn selected_cim_fields_are_normalized_and_unrecognized_payloads_rejected() {
        let qfe = r#"[{"id":"KB000001","installed":"2026-01-01","description":"Security Update"}]"#;
        let updates = cim_rows(Source::Updates, qfe).unwrap();
        assert_eq!(updates.items[0].name, "KB000001");
        assert!(
            cim_rows(
                Source::Updates,
                &qfe.replace("\"installed\"", "\"installed_by\"")
            )
            .is_err()
        );
        let driver = r#"[{"id":"DIGEST","name":"Sample Device","version":"2.1","class":"USB","date":"2026-01-01","provider":"Test","inf":"C:\\hidden\\driver.inf","signed":"True"}]"#;
        let drivers = cim_rows(
            Source::Drivers,
            &driver.replace("DIGEST", &identity("synthetic-device")),
        )
        .unwrap();
        assert_eq!(drivers.items[0].field(Field::Inf), Some("driver.inf"));
        assert_eq!(
            cim_rows(Source::Drivers, driver).unwrap().coverage,
            Coverage::Partial
        );
        assert_eq!(
            cim_rows(Source::Drivers, "[]").unwrap().coverage,
            Coverage::Unavailable
        );
    }
}
