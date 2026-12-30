use crate::{
    desk::Work,
    model::{Block, Category, Entry, Field, MAX_ITEMS, Source, identity},
};
use anyhow::{Result, ensure};
use std::{
    io,
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::{ERROR_FILE_NOT_FOUND, ERROR_NO_MORE_ITEMS, ERROR_SUCCESS},
    System::Registry::*,
};

const UNINSTALL: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";
const RUN: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run";
const APPROVED: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
const APPROVED32: &str =
    r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run32";

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        // Only successfully opened handles are wrapped, never a predefined root.
        unsafe {
            RegCloseKey(self.0);
        }
    }
}

impl Key {
    fn open(root: HKEY, name: &str, view: REG_SAM_FLAGS) -> io::Result<Option<Key>> {
        let mut key = null_mut();
        let status =
            unsafe { RegOpenKeyExW(root, wide(name).as_ptr(), 0, KEY_READ | view, &mut key) };
        match status {
            ERROR_SUCCESS => Ok(Some(Self(key))),
            ERROR_FILE_NOT_FOUND => Ok(None),
            code => Err(io::Error::from_raw_os_error(code as i32)),
        }
    }

    fn next(&self, index: u32, values: bool, buffer: &mut [u16]) -> io::Result<Option<String>> {
        let mut len = buffer.len() as u32;
        // The Run values may contain credentials or arguments. Request names only (lpData is null).
        let status = unsafe {
            if values {
                RegEnumValueW(
                    self.0,
                    index,
                    buffer.as_mut_ptr(),
                    &mut len,
                    null(),
                    null_mut(),
                    null_mut(),
                    null_mut(),
                )
            } else {
                RegEnumKeyExW(
                    self.0,
                    index,
                    buffer.as_mut_ptr(),
                    &mut len,
                    null(),
                    null_mut(),
                    null_mut(),
                    null_mut(),
                )
            }
        };
        match status {
            ERROR_SUCCESS => String::from_utf16(&buffer[..len as usize])
                .map(Some)
                .map_err(io::Error::other),
            ERROR_NO_MORE_ITEMS => Ok(None),
            code => Err(io::Error::from_raw_os_error(code as i32)),
        }
    }

    fn value(
        &self,
        name: &str,
        flags: REG_ROUTINE_FLAGS,
        buf: &mut [u8],
    ) -> io::Result<Option<usize>> {
        let mut size = buf.len() as u32;
        let status = unsafe {
            RegGetValueW(
                self.0,
                null(),
                wide(name).as_ptr(),
                flags,
                null_mut(),
                buf.as_mut_ptr().cast(),
                &mut size,
            )
        };
        match status {
            ERROR_SUCCESS => Ok(Some(size as usize)),
            ERROR_FILE_NOT_FOUND => Ok(None),
            code => Err(io::Error::from_raw_os_error(code as i32)),
        }
    }
    fn text(&self, name: &str) -> io::Result<Option<String>> {
        let mut buf = [0u8; 4096];
        let flags = RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ | RRF_NOEXPAND;
        let Some(n) = self.value(name, flags, &mut buf)? else {
            return Ok(None);
        };
        let words = buf[..n]
            .as_chunks::<2>()
            .0
            .iter()
            .copied()
            .map(u16::from_le_bytes)
            .take_while(|v| *v != 0)
            .collect::<Vec<_>>();
        String::from_utf16(&words)
            .map(Some)
            .map_err(io::Error::other)
    }
}

fn installed(
    parent: &Key,
    name: &str,
    view: REG_SAM_FLAGS,
    skipped: &mut usize,
) -> io::Result<Option<Entry>> {
    let Some(key) = Key::open(parent.0, name, view)? else {
        *skipped += 1;
        return Ok(None);
    };
    let Some(display) = key.text("DisplayName")? else {
        return Ok(None);
    };
    if display.trim().is_empty() {
        return Ok(None);
    }
    let mut component = [0u8; 4];
    if key
        .value("SystemComponent", RRF_RT_REG_DWORD, &mut component)?
        .is_some()
        && u32::from_le_bytes(component) == 1
    {
        return Ok(None);
    }
    let mut item = Entry::new(identity(name), &display);
    for (field, key_name) in [
        (Field::Publisher, "Publisher"),
        (Field::Version, "DisplayVersion"),
        (Field::Installed, "InstallDate"),
    ] {
        match key.text(key_name) {
            Ok(Some(s)) => item.put(field, &s),
            Ok(None) => {}
            Err(_) => *skipped += 1,
        }
    }
    Ok(Some(item))
}

fn marker(bytes: &[u8]) -> Option<String> {
    let first = bytes.first()?;
    Some(match *first {
        0x02 => "0x02 · usually enabled".into(),
        0x03 => "0x03 · usually disabled".into(),
        n => format!("0x{n:02X} · undocumented"),
    })
}

pub fn read(source: Source, work: &Work) -> Result<Block> {
    let startup = source.category() == Category::Startup;
    let root = match source {
        Source::UserSoftware | Source::UserRun => HKEY_CURRENT_USER,
        _ => HKEY_LOCAL_MACHINE,
    };
    let view = match source {
        Source::Software32 | Source::Run32 => KEY_WOW64_32KEY,
        _ => KEY_WOW64_64KEY,
    };
    let path = if startup { RUN } else { UNINSTALL };
    let Some(key) = Key::open(root, path, view)? else {
        if source == Source::Software64 {
            return Ok(Block::unavailable(
                "Machine uninstall registry key missing.",
            ));
        }
        return Ok(Block::collected(source, vec![], 0));
    };
    let mut skipped = 0;
    let approvals = if startup {
        Key::open(
            root,
            if source == Source::Run32 {
                APPROVED32
            } else {
                APPROVED
            },
            KEY_WOW64_64KEY,
        )
    } else {
        Ok(None)
    };
    let mut items = vec![];
    let mut buffer = vec![0u16; 16385];
    for index in 0.. {
        if index % 32 == 0 {
            work.check()?;
        }
        let Some(name) = key.next(index, startup, &mut buffer)? else {
            break;
        };
        ensure!(
            (index as usize) < MAX_ITEMS,
            "Registry source exceeds the item limit"
        );
        if name.is_empty() {
            continue;
        }
        if startup {
            let mut item = Entry::new(identity(&name), &name);
            let mut raw = [0u8; 128];
            let approval = match &approvals {
                Ok(Some(k)) => match k.value(&name, RRF_RT_REG_BINARY, &mut raw) {
                    Ok(Some(size)) => marker(&raw[..size]),
                    Ok(None) => Some("No marker".into()),
                    Err(_) => None,
                },
                Ok(None) => Some("No marker".into()),
                Err(_) => None,
            };
            if let Some(value) = approval {
                item.put(Field::Approval, &value);
            } else {
                skipped += 1;
            }
            items.push(item);
        } else {
            match installed(&key, &name, view, &mut skipped) {
                Ok(Some(item)) => items.push(item),
                Ok(None) => {}
                Err(_) => skipped += 1,
            }
        }
    }
    Ok(Block::collected(source, items, skipped))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn does_not_guess_unrecognized_startup_approval_states() {
        assert!(marker(&[3, 0, 0, 0]).unwrap().contains("usually disabled"));
        assert!(marker(&[99, 0, 0]).unwrap().contains("undocumented"));
        assert!(marker(&[]).is_none());
    }
}
