//! File and capture operations for the shared inventory modules, without a GUI context.
use anyhow::{Context, Result, anyhow, bail, ensure};
use std::{
    ffi::OsString,
    fs::{self, File},
    io::{Read, Write},
    os::windows::{ffi::OsStringExt, fs::MetadataExt, process::CommandExt},
    path::{Component, Path, PathBuf, Prefix},
    process::{Command, Stdio},
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Storage::FileSystem::{FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_REPARSE_POINT, GetDriveTypeW},
    System::{SystemInformation::GetSystemDirectoryW, Threading::CREATE_NO_WINDOW},
};

pub const LIMIT: usize = 24 * 1024 * 1024;

fn bounded(input: impl Read) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    input.take(LIMIT as u64 + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() <= LIMIT, "Input exceeds the 24 MiB limit.");
    Ok(bytes)
}

pub fn decode(bytes: &[u8]) -> Result<String> {
    let little = bytes.starts_with(&[0xff, 0xfe]) || bytes.get(1) == Some(&0);
    let text = if little || bytes.starts_with(&[0xfe, 0xff]) || bytes.first() == Some(&0) {
        let (words, tail) = bytes.as_chunks::<2>();
        ensure!(tail.is_empty(), "Truncated UTF-16 input.");
        let order = if little {
            u16::from_le_bytes
        } else {
            u16::from_be_bytes
        };
        String::from_utf16(&words.iter().copied().map(order).collect::<Vec<_>>())?
    } else {
        std::str::from_utf8(bytes)
            .context("Use a UTF-8 or UTF-16 file.")?
            .to_owned()
    };
    Ok(text.trim_start_matches('\u{feff}').to_owned())
}

pub fn local_file(path: &Path, extension: &str) -> Result<()> {
    let Some(Component::Prefix(prefix)) = path.components().next() else {
        bail!("Choose a file on a local drive.")
    };
    let Prefix::Disk(letter) = prefix.kind() else {
        bail!("Network and device paths are not supported.")
    };
    ensure!(
        path.is_absolute() && !path.to_string_lossy()[2..].contains(':'),
        "Choose a local file on a drive."
    );
    ensure!(
        path.extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case(extension)),
        "Choose a .{extension} file."
    );
    let root = [letter as u16, b':' as u16, b'\\' as u16, 0];
    ensure!(
        matches!(unsafe { GetDriveTypeW(root.as_ptr()) }, 2 | 3 | 5 | 6),
        "Choose a local drive, not a network location."
    );
    let mut current = path
        .ancestors()
        .last()
        .context("Choose a local file.")?
        .to_owned();
    for part in path.components().skip(2) {
        let Component::Normal(name) = part else {
            bail!("Choose a direct path to a local file.")
        };
        current.push(name);
        let info = match fs::symlink_metadata(&current) {
            Err(e) if current == path && e.kind() == std::io::ErrorKind::NotFound => break,
            result => result?,
        };
        ensure!(
            info.file_attributes() & (FILE_ATTRIBUTE_OFFLINE | FILE_ATTRIBUTE_REPARSE_POINT) == 0,
            "Choose a local file outside links or offline folders."
        );
    }
    Ok(())
}

pub fn read(path: &Path) -> Result<String> {
    ensure!(
        fs::symlink_metadata(path)?.is_file(),
        "Choose a regular file."
    );
    let file = File::open(path).context("Cannot open this snapshot. Check permissions.")?;
    ensure!(file.metadata()?.is_file(), "Choose a regular file.");
    decode(&bounded(file)?)
}

fn stage(path: &Path, bytes: &[u8]) -> Result<tempfile::NamedTempFile> {
    ensure!(bytes.len() <= LIMIT, "Output exceeds the 24 MiB limit.");
    let mut pending = tempfile::NamedTempFile::new_in(path.parent().context("Choose a folder.")?)?;
    pending.write_all(bytes)?;
    pending.as_file().sync_all()?;
    Ok(pending)
}

// Only Card::rename replaces a library file, after verifying the previously indexed checksum.
pub fn write(path: &Path, bytes: &[u8]) -> Result<()> {
    stage(path, bytes)?
        .persist(path)
        .map_err(|e| e.error)
        .context("Cannot rename this snapshot. Close other copies first.")?;
    Ok(())
}

pub fn export(path: &Path, bytes: &[u8], extension: &str) -> Result<()> {
    local_file(path, extension)?;
    stage(path, bytes)?
        .persist_noclobber(path)
        .map_err(|e| e.error)
        .context(
            "Choose a writable folder and a new filename. Existing files are never replaced.",
        )?;
    Ok(())
}

pub struct Work {
    started: Instant,
    phase: Mutex<String>,
    cancelled: AtomicBool,
}

impl Default for Work {
    fn default() -> Self {
        Self {
            started: Instant::now(),
            phase: Mutex::new("Starting inventory…".into()),
            cancelled: AtomicBool::new(false),
        }
    }
}

impl Work {
    pub fn check(&self) -> Result<()> {
        ensure!(!self.cancelled(), "Cancelled");
        ensure!(
            self.started.elapsed().as_secs() < 180,
            "The operation timed out. Try again."
        );
        Ok(())
    }

    pub fn step(&self, label: &str) -> Result<()> {
        self.check()?;
        *self.phase.lock().unwrap() = label.to_owned();
        Ok(())
    }

    pub fn phase(&self) -> String {
        self.phase.lock().unwrap().clone()
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }

    pub fn cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }

    pub fn command(
        &self,
        tool: &'static str,
        args: &[&'static str],
        folder: Option<&Path>,
        seconds: u64,
    ) -> Result<Vec<u8>> {
        self.check()?;
        let mut buffer = [0u16; 32768];
        let count =
            unsafe { GetSystemDirectoryW(buffer.as_mut_ptr(), buffer.len() as u32) } as usize;
        ensure!(
            (1..buffer.len()).contains(&count),
            "Cannot locate Windows system tools."
        );
        let system = PathBuf::from(OsString::from_wide(&buffer[..count]));
        let mut child = Command::new(system.join(tool))
            .args(args)
            .current_dir(folder.unwrap_or(&system))
            .env(
                "PSModulePath",
                system.join(r"WindowsPowerShell\v1.0\Modules"),
            )
            .creation_flags(CREATE_NO_WINDOW)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .context("Cannot start local inventory query.")?;
        let stdout = child.stdout.take().context("Missing output pipe")?;
        let output = thread::spawn(move || bounded(stdout));
        let start = Instant::now();
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break Ok(status),
                Ok(None) if start.elapsed().as_secs() < seconds && self.check().is_ok() => {
                    thread::sleep(Duration::from_millis(60));
                }
                Ok(None) => break Err(anyhow!("Windows did not finish in {seconds} seconds.")),
                Err(e) => break Err(e.into()),
            }
        };
        if status.is_err() {
            let _ = child.kill();
            let _ = child.wait();
        }
        let bytes = output
            .join()
            .map_err(|_| anyhow!("Cannot read Windows output."))??;
        self.check()?;
        ensure!(status?.success(), "Windows inventory query failed.");
        Ok(bytes)
    }
}
