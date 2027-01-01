<p align="center"><img src="docs/images/banner.svg" width="100%" alt="Rusty Drift: Compare updates, drivers and Windows settings"></p>
<h1 align="center"><img src="docs/images/icon.svg" width="40" height="40" align="middle" alt=""> Rusty Drift</h1>
<p align="center">
  <a href="https://github.com/rusty-win-tools/Drift/actions/workflows/windows.yml"><img src="https://github.com/rusty-win-tools/Drift/actions/workflows/windows.yml/badge.svg?branch=main" alt="Windows CI and release"></a>
  <a href="https://github.com/rusty-win-tools/Drift/actions/workflows/security.yml"><img src="https://github.com/rusty-win-tools/Drift/actions/workflows/security.yml/badge.svg?branch=main" alt="Repository security"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue" alt="MIT license"></a>
</p>
<p align="center"><a href="#windows-downloads">Install</a> &middot; <a href="#capture-a-baseline">Capture a baseline</a> &middot; <a href="#shortcuts">Shortcuts</a> &middot; <a href="#privacy">Privacy</a> &middot; <a href="#build">Build</a> &middot; <a href="https://github.com/rusty-win-tools/Drift/blob/main/docs/images/icon.ico?raw=true">Windows icon</a></p>

Drift saves named Windows inventory snapshots and compares them field by field. Use it before and after an installation, update or troubleshooting session to see what changed in desktop software, Windows updates, drivers and selected startup entries.

## Windows downloads

Choose the download that matches **Settings > System > About > System type**. No GitHub account is required.

| Your PC | Installer | Portable |
| --- | --- | --- |
| Intel or AMD (x64) | [Install x64](https://github.com/rusty-win-tools/Drift/releases/latest/download/Drift-windows-x64.msi) | [x64 ZIP](https://github.com/rusty-win-tools/Drift/releases/latest/download/Drift-windows-x64.zip) |
| Windows on Arm (ARM64) | [Install ARM64](https://github.com/rusty-win-tools/Drift/releases/latest/download/Drift-windows-arm64.msi) | [ARM64 ZIP](https://github.com/rusty-win-tools/Drift/releases/latest/download/Drift-windows-arm64.zip) |

- **Installer:** Close the app before updating. Run the MSI, then open **Rusty Drift** from Start. It installs for your account only. Uninstall in **Settings > Apps** without removing your data or portable copies.
- **Portable:** Extract the **entire ZIP** into a new folder and run `Drift.exe`. Keep `rusty-drift-engine.exe`, the runtime, resources and subfolders together.

Both formats contain the WinUI 3 app, its local Rust engine, .NET and the Windows App SDK.
`Drift.exe` alone is not a portable copy. To check the download in PowerShell, run
`Get-FileHash .\Drift-windows-x64.msi -Algorithm SHA256`, replacing the filename with your MSI or ZIP.
Compare the hash with the entry in [SHA256SUMS.txt](https://github.com/rusty-win-tools/Drift/releases/latest/download/SHA256SUMS.txt) from the same release.

## Capture a baseline

Choose **Capture**, enter a unique name and start the read-only inventory. Review item counts and source coverage before choosing **Save snapshot**. Nothing is saved if you discard the preview. Repeat after making changes to Windows. Capture is on demand; Drift does not watch the PC or make system changes.

**Library** lists snapshots newest first. Search by name or date, inspect an inventory, export a backup, rename a snapshot or delete a local copy after confirmation. Deletion is permanent. **Refresh** rereads the saved library, not the current PC.

## Compare changes

Choose **Compare latest two** or set A and B in Library. In **Compare**, choose the earlier capture as baseline A and the later one as target B, then **Compare A → B**. Use snapshots from the same PC and user account. Drift cannot verify that they match.

Filter by category, status, name, publisher, version or field value. Expand **Category breakdown** for counts and a chart. Select a row for before/after fields. Inspect **Source coverage** before interpreting missing entries. An item missing on a partial or unavailable side is unverified, not a confirmed addition or removal.

Drift matches identities within each registry view or provider. If an installer replaces a registration key, a unique matching software name and publisher can link records within the same complete source. Such matches are marked for review. Ambiguous products remain separate.

## Save and exchange

Export a snapshot as JSON from Library or Inventory. Use **Import** or drop one Drift JSON file, review the name, date and source coverage, then save a new local copy. Imported data is not authenticated. In Compare, **All changes CSV** saves field differences and unverified rows regardless of filters; CSV cannot be reimported. Spreadsheet formula-like cells are prefixed with an apostrophe.

## Shortcuts

Ctrl+N starts a capture; Ctrl+O imports; Ctrl+E exports the selected snapshot or current comparison; Ctrl+1–4 changes views; Ctrl+F searches; F5 refreshes Library; Tab and Enter select controls and rows; Esc closes ordinary dialogs (choose Save or Discard for a snapshot preview); Ctrl+B toggles the sidebar.

## Privacy

Offline, no telemetry or elevation. Saved JSON is not encrypted and resides in `%LOCALAPPDATA%\Rusty\Drift.WinUI\snapshots`. Appearance preferences are local. Drift reads selected display metadata, not startup command values, uninstall commands, product keys or update installer identities. Device instance IDs are hashed in the local query; registry identities are also hashed. Stable fingerprints are not anonymous. Software and device labels, versions, dates and your chosen names can still be sensitive. Store backups privately.

## Troubleshooting

Partial sources are shown in the capture preview and inventory. Local Windows PowerShell, CIM availability, access policy or a busy provider may prevent a complete read. Try another capture after system activity settles. A file that changes outside Drift must be reloaded with **Refresh**. Unreadable files are reported, not overwritten. Export and archive older snapshots if the library reaches 512 files. Individual snapshots are limited to 24 MiB and 20,000 entries.

## Limitations

Windows 10 or 11, x64 or ARM64. Software uses visible Uninstall registrations in machine 64-bit and 32-bit views and the current user; portable, Store-only and hidden packages may be absent. Updates use `Win32_QuickFixEngineering`, not full Windows Update history. Drivers use `Win32_PnPSignedDriver`. Dates are provider-supplied. Fixed, noninteractive Windows PowerShell queries run without profiles.

Startup covers the selected machine and current-user Run value names and matching StartupApproved marker bytes. Markers are undocumented hints, not proof of effective launch state. Command changes under the same name, scheduled tasks, services and startup folders are outside scope. Captures are sequential, not an atomic system image. Drift is not a restore tool and cannot establish causation.

## App updates

**App updates > Check for updates** compares this copy with the latest stable release on GitHub.
Turn on **Check automatically** for daily checks while the app is open and an in-app notice for each new version.
Checks are optional and off by default. They request only this app's public release address, never upload
your files or install anything. Check preferences and results are saved locally.

## Worksets and offline guide

Open **Worksets** from the sidebar or press **Ctrl+Alt+J**. Search page names,
saved worksets and the built-in guide. Press Enter to open the first matching page.
Choose **Build**, add pages in the order you use them, rearrange the steps and
save a named workset. Reopen it under **Saved** and choose a step to go there.
Press **Ctrl+Alt+J** again to pick up at the next step. A step changes the view;
it never automatically runs a command. Up to 24 worksets are stored locally in
`worksets.txt` alongside appearance settings.

To reuse inputs, drop them into the app first. **Attach last drop** adds up to
64 local paths to a draft. Saving records the paths in plain text, not the files
or unsaved changes. Review the list and use **Open inputs in this view** to send
it through the normal drop handler. Existing format and item limits still apply.
Removing a workset never removes source files.

From Hub or a shortcut, `Drift.exe --handoff "C:\Example\Baseline.json"` uses the same import flow as a drop. Review one Drift snapshot before choosing whether to save it.

## WinUI 3 and local builds

The Windows downloads use WinUI 3 and a local Rust engine. Settings and
Worksets live in `%LOCALAPPDATA%\Rusty\Drift.WinUI`, separate from the classic app.

For a framework-dependent build, use the .NET 10 SDK, Windows App Runtime 2, stable Rust
for MSVC, Visual C++ tools and the Windows SDK:

```powershell
dotnet build .\winui\RustyDrift.csproj -c Release -r win-x64 -p:Platform=x64
cargo test --locked --release --manifest-path .\winui\engine\Cargo.toml
```

Open `Drift.exe` in the build output. Keep `rusty-drift-engine.exe` and
the other output files beside it. Press **Ctrl+Alt+J** for Worksets and help.

For a self-contained build, run `.\release.ps1` from the repository root.
It checks the Rust engine, publishes the WinUI project and verifies the ZIP
under `dist`. The root Cargo project also contains the classic interface.
GitHub Actions builds x64 and ARM64, checks the installers against the ZIPs,
and publishes both formats and checksums only for the PR merge at the tip of `main`.

## Build

Use current stable Rust MSVC, Visual Studio C++ build tools and the Windows SDK. `cargo test --locked` runs synthetic inventory and comparison tests. Run `.\release.ps1` from the repository root for a release build.

### Build the Windows installer

From the repository root in PowerShell 7.3 or later, with the .NET 10 SDK:

```powershell
.\release.ps1 -Architecture x64
.\installer\build.ps1 -Architecture x64
```

Use `arm64` in both commands for Windows on Arm. The installer script restores WiX 5.0.2
in a temporary folder and checks every installed file against the ZIP before writing
the MSI to `dist`.
