use std::{
    fs,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result, bail, ensure};
use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::settings;

pub const DEFAULT_VODKA_PC_XML: &str = include_str!("../../public/keymap-vodka-pc.xml");
const MAX_XML_BYTES: usize = 2 * 1024 * 1024;
const MAX_BACKUPS: usize = 10;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NativeKeymapPayload {
    pub path: PathBuf,
    pub digest: Option<String>,
    pub xml: String,
    pub exists: bool,
    pub native_kbm: bool,
    pub flight_mouse: bool,
    pub backups: Vec<String>,
}

/// Resolves `keymappings.xml` in the same folder `larp-hle::keymap::user_path` reads:
/// above `bin\` if the executable lives in a `bin` subfolder, else beside `larp_exe`,
/// falling back to `launcher_base`.
pub fn resolve_path(larp_exe: &Path, launcher_base: &Path) -> PathBuf {
    let dir = larp_exe
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(|exe_dir| {
            if exe_dir
                .file_name()
                .is_some_and(|n| n.eq_ignore_ascii_case("bin"))
            {
                exe_dir.parent().unwrap_or(exe_dir)
            } else {
                exe_dir
            }
        })
        .unwrap_or(launcher_base);
    dir.join("keymappings.xml")
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}

fn backup_dir(xml_path: &Path) -> PathBuf {
    xml_path
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join("backups")
        .join("keymaps")
}

fn list_backups(xml_path: &Path) -> Vec<String> {
    let dir = backup_dir(xml_path);
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_ok_and(|ft| ft.is_file()))
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|name| name.ends_with(".xml"))
        .collect();
    names.sort();
    names.reverse();
    names.truncate(MAX_BACKUPS);
    names
}

fn write_backup(xml_path: &Path, existing_bytes: &[u8]) -> Result<()> {
    let dir = backup_dir(xml_path);
    fs::create_dir_all(&dir).with_context(|| format!("Creating {}", dir.display()))?;
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let mut candidate = dir.join(format!("keymappings-{secs}.xml"));
    let mut seq = 1u32;
    while candidate.exists() {
        candidate = dir.join(format!("keymappings-{secs}-{seq}.xml"));
        seq += 1;
    }
    settings::atomic_write(&candidate, existing_bytes)?;
    let mut all: Vec<String> = list_backups(xml_path);
    // Prune anything beyond MAX_BACKUPS.
    if let Ok(entries) = fs::read_dir(&dir) {
        let mut names: Vec<String> = entries
            .filter_map(|e| e.ok())
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|name| name.ends_with(".xml"))
            .collect();
        names.sort();
        names.reverse();
        for old in names.into_iter().skip(MAX_BACKUPS) {
            let _ = fs::remove_file(dir.join(old));
        }
    }
    let _ = &mut all;
    Ok(())
}

fn read_ini_bool(text: &str, wanted_key: &str, default: bool) -> bool {
    let mut current = default;
    for raw in text.trim_start_matches('\u{feff}').lines() {
        let line = raw.trim();
        if line.starts_with([';', '#', '[']) {
            continue;
        }
        let Some((key, val)) = line.split_once('=') else {
            continue;
        };
        if !key.trim().eq_ignore_ascii_case(wanted_key) {
            continue;
        }
        let cleaned = val.split([';', '#']).next().unwrap_or("").trim().to_ascii_lowercase();
        current = match cleaned.as_str() {
            "1" | "true" | "on" | "yes" => true,
            "0" | "false" | "off" | "no" => false,
            _ => current,
        };
    }
    current
}

fn set_ini_untested_flags(text: &str, updates: &[(&str, &str)]) -> String {
    let (bom, source) = text
        .strip_prefix('\u{feff}')
        .map_or(("", text), |rest| ("\u{feff}", rest));
    let newline = if source.contains("\r\n") || source.is_empty() {
        "\r\n"
    } else {
        "\n"
    };
    let mut lines: Vec<String> = source.lines().map(|l| l.to_owned()).collect();
    let mut seen = vec![false; updates.len()];

    for line in &mut lines {
        let trimmed = line.trim();
        if trimmed.starts_with([';', '#', '[']) {
            continue;
        }
        let Some((k, _)) = trimmed.split_once('=') else {
            continue;
        };
        let key_trim = k.trim();
        let matched = updates
            .iter()
            .enumerate()
            .find(|(_, (target_key, _))| key_trim.eq_ignore_ascii_case(target_key))
            .map(|(idx, (k, v))| (idx, *k, *v));
        if let Some((idx, target_key, target_val)) = matched {
            *line = format!("{target_key} = {target_val}");
            seen[idx] = true;
        }
    }

    let missing: Vec<String> = updates
        .iter()
        .enumerate()
        .filter(|(idx, _)| !seen[*idx])
        .map(|(_, (k, v))| format!("{k} = {v}"))
        .collect();

    if !missing.is_empty() {
        if let Some(pos) = lines
            .iter()
            .position(|l| l.trim().eq_ignore_ascii_case("[untested]"))
        {
            let insert_at = lines[pos + 1..]
                .iter()
                .position(|l| l.trim().starts_with('['))
                .map_or(lines.len(), |rel| pos + 1 + rel);
            for (offset, item) in missing.into_iter().enumerate() {
                lines.insert(insert_at + offset, item);
            }
        } else {
            if !lines.is_empty() && !lines.last().unwrap().trim().is_empty() {
                lines.push(String::new());
            }
            lines.push("[untested]".to_owned());
            lines.extend(missing);
        }
    }

    let mut out = String::from(bom);
    out.push_str(&lines.join(newline));
    if !out.ends_with(newline) {
        out.push_str(newline);
    }
    out
}

pub fn load(larp_exe: &Path, launcher_base: &Path, data_dir: &Path) -> Result<NativeKeymapPayload> {
    let xml_path = resolve_path(larp_exe, launcher_base);
    let ini_text = settings::read_optional(&settings::path(data_dir))?;
    let native_kbm = read_ini_bool(&ini_text, "native_kbm", true);
    let flight_mouse = read_ini_bool(&ini_text, "flight_mouse", false);

    let (xml, digest, exists) = match fs::read(&xml_path) {
        Ok(bytes) => {
            let text = String::from_utf8(bytes.clone())
                .with_context(|| format!("Reading {} as UTF-8", xml_path.display()))?;
            (text, Some(sha256_hex(&bytes)), true)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            (DEFAULT_VODKA_PC_XML.to_owned(), None, false)
        }
        Err(e) => return Err(e).with_context(|| format!("Reading {}", xml_path.display())),
    };

    Ok(NativeKeymapPayload {
        backups: list_backups(&xml_path),
        path: xml_path,
        digest,
        xml,
        exists,
        native_kbm,
        flight_mouse,
    })
}

pub fn save_xml(
    larp_exe: &Path,
    launcher_base: &Path,
    data_dir: &Path,
    expected_digest: Option<&str>,
    xml: &str,
) -> Result<NativeKeymapPayload> {
    ensure!(xml.len() <= MAX_XML_BYTES, "keymappings.xml exceeds 2 MiB");
    ensure!(
        xml.contains("<CustomMappings>") && xml.contains("</CustomMappings>"),
        "Invalid keymappings.xml: missing <CustomMappings>"
    );

    let xml_path = resolve_path(larp_exe, launcher_base);
    let current_bytes = match fs::read(&xml_path) {
        Ok(bytes) => Some(bytes),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e).with_context(|| format!("Reading {}", xml_path.display())),
    };
    let current_digest = current_bytes.as_deref().map(sha256_hex);
    if expected_digest != current_digest.as_deref() {
        bail!("keymap-changed");
    }

    let next_bytes = xml.as_bytes();
    if let Some(prev) = current_bytes
        && prev != next_bytes
    {
        write_backup(&xml_path, &prev)?;
    }

    settings::atomic_write(&xml_path, next_bytes)?;
    load(larp_exe, launcher_base, data_dir)
}

pub fn restore_backup(
    larp_exe: &Path,
    launcher_base: &Path,
    data_dir: &Path,
    backup_name: &str,
) -> Result<NativeKeymapPayload> {
    ensure!(
        !backup_name.is_empty()
            && backup_name.ends_with(".xml")
            && !backup_name.contains(['/', '\\'])
            && !backup_name.contains(".."),
        "Invalid backup file name"
    );
    let xml_path = resolve_path(larp_exe, launcher_base);
    let backup_path = backup_dir(&xml_path).join(backup_name);
    let bytes = fs::read(&backup_path)
        .with_context(|| format!("Reading backup {}", backup_path.display()))?;
    let text = String::from_utf8(bytes)
        .with_context(|| format!("Backup {} is not valid UTF-8", backup_path.display()))?;
    let current_digest = fs::read(&xml_path).ok().map(|b| sha256_hex(&b));
    save_xml(
        larp_exe,
        launcher_base,
        data_dir,
        current_digest.as_deref(),
        &text,
    )
}

pub fn save_options(
    larp_exe: &Path,
    launcher_base: &Path,
    data_dir: &Path,
    native_kbm: bool,
    flight_mouse: bool,
) -> Result<NativeKeymapPayload> {
    let ini_path = settings::path(data_dir);
    let existing = settings::read_optional(&ini_path)?;
    let updated = set_ini_untested_flags(
        &existing,
        &[
            ("native_kbm", if native_kbm { "on" } else { "off" }),
            ("flight_mouse", if flight_mouse { "on" } else { "off" }),
        ],
    );
    settings::atomic_write(&ini_path, updated.as_bytes())?;
    load(larp_exe, launcher_base, data_dir)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn load_save_backup_and_options_round_trip() {
        let dir = tempdir().unwrap();
        let exe = dir.path().join("vodka.exe");
        let data = dir.path().join("data");
        fs::write(&exe, []).unwrap();

        let initial = load(&exe, dir.path(), &data).unwrap();
        assert!(!initial.exists);
        assert!(initial.native_kbm);
        assert!(!initial.flight_mouse);
        assert!(initial.xml.contains("<CustomMappings>"));

        let custom = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\r\n<CustomMappings>\r\n  <Actions />\r\n</CustomMappings>\r\n";
        let saved = save_xml(&exe, dir.path(), &data, None, custom).unwrap();
        assert!(saved.exists);
        assert!(saved.digest.is_some());

        // Stale digest is rejected cleanly.
        let err = save_xml(&exe, dir.path(), &data, None, custom).unwrap_err();
        assert!(err.to_string().contains("keymap-changed"));

        let custom2 = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\r\n<CustomMappings>\r\n  <Actions>\r\n    <Item key=\"INPUT_JUMP\"><Item><Item>KEY_J</Item></Item><Item /></Item>\r\n  </Actions>\r\n</CustomMappings>\r\n";
        let saved2 = save_xml(&exe, dir.path(), &data, saved.digest.as_deref(), custom2).unwrap();
        assert_eq!(saved2.backups.len(), 1);

        let restored = restore_backup(&exe, dir.path(), &data, &saved2.backups[0]).unwrap();
        assert_eq!(restored.xml, custom);

        let opts = save_options(&exe, dir.path(), &data, false, true).unwrap();
        assert!(!opts.native_kbm);
        assert!(opts.flight_mouse);
        let ini_text = fs::read_to_string(settings::path(&data)).unwrap();
        assert!(ini_text.contains("native_kbm = off"));
        assert!(ini_text.contains("flight_mouse = on"));
    }
}
