//! Static discovery and per-plugin `settings.json` persistence for launcher mod options.
//! Never loads or executes a mod binary. Works identically on Windows and Linux.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail, ensure};
use serde::{
    Deserialize, Deserializer, Serialize,
    de::{DeserializeSeed, Error as _, MapAccess, Visitor},
};
use serde_json::value::{RawValue, to_raw_value};

use crate::config::Config;

pub(crate) const MAX_SCHEMA_BYTES: usize = 64 * 1024;
pub(crate) const MAX_SETTINGS_BYTES: usize = 64 * 1024;
pub(crate) const MAX_VALUE_BYTES: usize = 4096;
const SETTINGS_FILE: &str = "settings.json";
const PE_SECTION_NAME: &[u8; 8] = b".vickopt";

pub(crate) type OptionsSnapshot = BTreeMap<String, BTreeMap<String, Box<RawValue>>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NoticeLevel {
    Info,
    Warn,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OptionKind {
    Toggle,
    Select,
    Number,
    Multiselect,
    Text,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OptionChoice {
    pub value: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OptionDependency {
    pub key: String,
    pub equals: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ModOptionDef {
    pub key: String,
    #[serde(rename = "type")]
    pub kind: OptionKind,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub depends_on: Option<OptionDependency>,
    pub default: serde_json::Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub choices: Option<Vec<OptionChoice>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub integer: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_length: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placeholder: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ModOptionsSchema {
    pub schema: u32,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notice: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notice_level: Option<NoticeLevel>,
    pub options: Vec<ModOptionDef>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModOptionsEntry {
    pub mod_name: String,
    pub mod_path: PathBuf,
    pub namespace: String,
    pub source: &'static str,
    pub schema: ModOptionsSchema,
    pub saved: BTreeMap<String, serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub settings_error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModOptionsState {
    pub native_mods_off: bool,
    pub data_dir_ready: bool,
    pub mods: Vec<ModOptionsEntry>,
    pub warnings: Vec<String>,
}

/// Matches `apps/larp/src/mods/host.rs::namespace` for standard mod filenames.
pub(crate) fn plugin_namespace(filename: &str) -> Option<String> {
    let name = filename.to_ascii_lowercase();
    if (1..=89).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        && !name.contains("..")
    {
        Some(format!("plugin-{name}"))
    } else {
        None
    }
}

fn valid_key(key: &str) -> bool {
    (1..=64).contains(&key.len())
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
}

fn valid_text(value: &str, min_len: usize, max_len: usize) -> bool {
    (min_len..=max_len).contains(&value.len()) && !value.chars().any(char::is_control)
}

fn is_scalar_json(value: &serde_json::Value) -> bool {
    !value.is_array() && !value.is_object()
}

fn check_no_duplicate_keys(value: &[u8]) -> Result<()> {
    fn reject_dups(v: &serde_json::Value) -> Result<()> {
        let _ = v;
        Ok(())
    }
    struct UniqueCheck;
    impl<'de> Visitor<'de> for UniqueCheck {
        type Value = ();
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("JSON without duplicate keys")
        }
        fn visit_bool<E>(self, _: bool) -> Result<(), E> {
            Ok(())
        }
        fn visit_i64<E>(self, _: i64) -> Result<(), E> {
            Ok(())
        }
        fn visit_u64<E>(self, _: u64) -> Result<(), E> {
            Ok(())
        }
        fn visit_f64<E>(self, _: f64) -> Result<(), E> {
            Ok(())
        }
        fn visit_str<E>(self, _: &str) -> Result<(), E> {
            Ok(())
        }
        fn visit_unit<E>(self) -> Result<(), E> {
            Ok(())
        }
        fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut seq: A) -> Result<(), A::Error> {
            while seq.next_element_seed(Seed)?.is_some() {}
            Ok(())
        }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
            let mut seen = BTreeSet::new();
            while let Some(key) = map.next_key::<String>()? {
                if !seen.insert(key.clone()) {
                    return Err(A::Error::custom(format!("Duplicate JSON key: {key}")));
                }
                map.next_value_seed(Seed)?;
            }
            Ok(())
        }
    }
    struct Seed;
    impl<'de> serde::de::DeserializeSeed<'de> for Seed {
        type Value = ();
        fn deserialize<D: serde::Deserializer<'de>>(self, d: D) -> Result<(), D::Error> {
            d.deserialize_any(UniqueCheck)
        }
    }
    let _ = reject_dups;
    let mut de = serde_json::Deserializer::from_slice(value);
    Seed.deserialize(&mut de).context("Invalid schema JSON")?;
    de.end().context("Trailing data in schema JSON")?;
    Ok(())
}

pub(crate) fn validate_value(def: &ModOptionDef, value: &serde_json::Value) -> Result<()> {
    let serialized = serde_json::to_string(value).context("Serializing option value")?;
    ensure!(
        serialized.len() <= MAX_VALUE_BYTES,
        "Option value exceeds {MAX_VALUE_BYTES} bytes"
    );
    match def.kind {
        OptionKind::Toggle => {
            ensure!(value.is_boolean(), "Expected boolean for {}", def.key);
        }
        OptionKind::Select => {
            let s = value
                .as_str()
                .with_context(|| format!("Expected string choice for {}", def.key))?;
            let choices = def
                .choices
                .as_deref()
                .context("Missing choices for select option")?;
            ensure!(
                choices.iter().any(|c| c.value == s),
                "Invalid choice '{s}' for {}",
                def.key
            );
        }
        OptionKind::Number => {
            let n = value
                .as_f64()
                .filter(|v| v.is_finite())
                .with_context(|| format!("Expected finite number for {}", def.key))?;
            let min = def.min.context("Missing min bound for number option")?;
            let max = def.max.context("Missing max bound for number option")?;
            ensure!(
                n >= min && n <= max,
                "Value {n} for {} is outside [{min}, {max}]",
                def.key
            );
            if def.integer.unwrap_or(false) {
                ensure!(
                    n.fract() == 0.0,
                    "Value {n} for {} must be an integer",
                    def.key
                );
            }
        }
        OptionKind::Multiselect => {
            let arr = value
                .as_array()
                .with_context(|| format!("Expected array for {}", def.key))?;
            let choices = def
                .choices
                .as_deref()
                .context("Missing choices for multiselect option")?;
            let mut seen = BTreeSet::new();
            for item in arr {
                let s = item
                    .as_str()
                    .with_context(|| format!("Expected string item in {}", def.key))?;
                ensure!(
                    choices.iter().any(|c| c.value == s),
                    "Invalid choice '{s}' for {}",
                    def.key
                );
                ensure!(seen.insert(s), "Duplicate choice '{s}' in {}", def.key);
            }
        }
        OptionKind::Text => {
            let s = value
                .as_str()
                .with_context(|| format!("Expected string for {}", def.key))?;
            let max_len = def.max_length.unwrap_or(128);
            ensure!(!s.contains('\0'), "NUL byte not allowed in {}", def.key);
            ensure!(
                s.len() <= max_len,
                "Text for {} exceeds {max_len} bytes",
                def.key
            );
        }
    }
    Ok(())
}

pub(crate) fn validate_schema(bytes: &[u8]) -> Result<ModOptionsSchema> {
    ensure!(
        bytes.len() <= MAX_SCHEMA_BYTES,
        "Mod options schema exceeds {MAX_SCHEMA_BYTES} bytes"
    );
    let text = std::str::from_utf8(bytes).context("Mod options schema is not UTF-8")?;
    check_no_duplicate_keys(text.as_bytes())?;
    let schema: ModOptionsSchema =
        serde_json::from_str(text).context("Invalid mod options schema")?;
    ensure!(
        schema.schema == 1,
        "Unsupported mod options schema version {}",
        schema.schema
    );
    ensure!(
        valid_text(&schema.title, 1, 80),
        "Invalid mod options title"
    );
    if let Some(desc) = &schema.description {
        ensure!(valid_text(desc, 0, 512), "Invalid mod options description");
    }
    if let Some(notice) = &schema.notice {
        ensure!(valid_text(notice, 1, 512), "Invalid mod options notice");
    }
    ensure!(
        (1..=64).contains(&schema.options.len()),
        "Mod options schema must define 1 to 64 options"
    );
    let mut keys = BTreeSet::new();
    for opt in &schema.options {
        ensure!(valid_key(&opt.key), "Invalid option key '{}'", opt.key);
        ensure!(keys.insert(opt.key.as_str()), "Duplicate option key '{}'", opt.key);
        ensure!(
            valid_text(&opt.label, 1, 120),
            "Invalid label for option '{}'",
            opt.key
        );
        if let Some(desc) = &opt.description {
            ensure!(valid_text(desc, 0, 512), "Invalid description for '{}'", opt.key);
        }
        if let Some(group) = &opt.group {
            ensure!(valid_text(group, 1, 64), "Invalid group for '{}'", opt.key);
        }
        if let Some(warn) = &opt.warning {
            ensure!(valid_text(warn, 1, 256), "Invalid warning for '{}'", opt.key);
        }
        if let Some(unit) = &opt.unit {
            ensure!(valid_text(unit, 1, 16), "Invalid unit for '{}'", opt.key);
        }
        if let Some(ph) = &opt.placeholder {
            ensure!(valid_text(ph, 0, 128), "Invalid placeholder for '{}'", opt.key);
        }
        match opt.kind {
            OptionKind::Select | OptionKind::Multiselect => {
                let max_choices = if opt.kind == OptionKind::Select {
                    64
                } else {
                    128
                };
                let choices = opt
                    .choices
                    .as_deref()
                    .with_context(|| format!("Option '{}' requires choices", opt.key))?;
                ensure!(
                    (1..=max_choices).contains(&choices.len()),
                    "Option '{}' must have 1 to {max_choices} choices",
                    opt.key
                );
                let mut seen_vals = BTreeSet::new();
                for c in choices {
                    ensure!(
                        valid_text(&c.value, 1, 64),
                        "Invalid choice value in '{}'",
                        opt.key
                    );
                    ensure!(
                        seen_vals.insert(c.value.as_str()),
                        "Duplicate choice value '{}' in '{}'",
                        c.value,
                        opt.key
                    );
                    ensure!(
                        valid_text(&c.label, 1, 120),
                        "Invalid choice label in '{}'",
                        opt.key
                    );
                    if let Some(d) = &c.description {
                        ensure!(
                            valid_text(d, 0, 256),
                            "Invalid choice description in '{}'",
                            opt.key
                        );
                    }
                }
            }
            OptionKind::Number => {
                ensure!(opt.choices.is_none(), "Choices not allowed on number option '{}'", opt.key);
                let min = opt.min.context("Number option requires min")?;
                let max = opt.max.context("Number option requires max")?;
                ensure!(
                    min.is_finite() && max.is_finite() && min < max,
                    "Invalid number range for '{}'",
                    opt.key
                );
                if let Some(step) = opt.step {
                    ensure!(
                        step.is_finite() && step > 0.0,
                        "Invalid step for '{}'",
                        opt.key
                    );
                }
            }
            OptionKind::Toggle => {
                ensure!(opt.choices.is_none(), "Choices not allowed on toggle option '{}'", opt.key);
            }
            OptionKind::Text => {
                ensure!(opt.choices.is_none(), "Choices not allowed on text option '{}'", opt.key);
                if let Some(ml) = opt.max_length {
                    ensure!(
                        (1..=512).contains(&ml),
                        "Invalid maxLength for '{}'",
                        opt.key
                    );
                }
            }
        }
        validate_value(opt, &opt.default)?;
    }
    for opt in &schema.options {
        if let Some(dep) = &opt.depends_on {
            ensure!(
                dep.key != opt.key && keys.contains(dep.key.as_str()),
                "Invalid dependsOn key '{}' on option '{}'",
                dep.key,
                opt.key
            );
            ensure!(
                is_scalar_json(&dep.equals),
                "dependsOn.equals must be a scalar on option '{}'",
                opt.key
            );
        }
    }
    Ok(schema)
}

fn read_u16_le(bytes: &[u8], off: usize) -> Option<u16> {
    Some(u16::from_le_bytes(bytes.get(off..off + 2)?.try_into().ok()?))
}

fn read_u32_le(bytes: &[u8], off: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(off..off + 4)?.try_into().ok()?))
}

/// Statically reads a PE section (up to `MAX_SCHEMA_BYTES`) without executing the file.
pub(crate) fn read_pe_section(path: &Path, section_name: &[u8; 8]) -> Result<Option<Vec<u8>>> {
    let Some(meta) = super::metadata(path)? else {
        return Ok(None);
    };
    if !meta.is_file() {
        return Ok(None);
    }
    let file_len = meta.len();
    if file_len < 0x40 {
        return Ok(None);
    }
    let mut file = File::open(path)?;
    let mut dos = [0u8; 0x40];
    file.read_exact(&mut dos)?;
    if &dos[0..2] != b"MZ" {
        return Ok(None);
    }
    let e_lfanew = read_u32_le(&dos, 0x3C).context("Missing e_lfanew")? as u64;
    if e_lfanew.saturating_add(24) > file_len {
        return Ok(None);
    }
    file.seek(SeekFrom::Start(e_lfanew))?;
    let mut pe_hdr = [0u8; 24];
    file.read_exact(&mut pe_hdr)?;
    if &pe_hdr[0..4] != b"PE\0\0" {
        return Ok(None);
    }
    let num_sections = read_u16_le(&pe_hdr, 6).unwrap_or(0) as usize;
    let opt_size = read_u16_le(&pe_hdr, 20).unwrap_or(0) as u64;
    ensure!(num_sections <= 128, "PE has too many sections");
    let table_offset = e_lfanew.saturating_add(24).saturating_add(opt_size);
    let table_bytes = (num_sections as u64).saturating_mul(40);
    if table_offset.saturating_add(table_bytes) > file_len {
        return Ok(None);
    }
    file.seek(SeekFrom::Start(table_offset))?;
    let mut table = vec![0u8; table_bytes as usize];
    file.read_exact(&mut table)?;
    for idx in 0..num_sections {
        let off = idx * 40;
        if &table[off..off + 8] != section_name {
            continue;
        }
        let virtual_size = read_u32_le(&table, off + 8).unwrap_or(0) as u64;
        let raw_size = read_u32_le(&table, off + 16).unwrap_or(0) as u64;
        let raw_ptr = read_u32_le(&table, off + 20).unwrap_or(0) as u64;
        let len = if virtual_size > 0 && virtual_size <= raw_size {
            virtual_size
        } else {
            raw_size
        };
        ensure!(
            len <= MAX_SCHEMA_BYTES as u64,
            "Embedded mod options section exceeds {MAX_SCHEMA_BYTES} bytes"
        );
        ensure!(
            raw_ptr.saturating_add(raw_size) <= file_len,
            "Embedded mod options section is out of bounds"
        );
        file.seek(SeekFrom::Start(raw_ptr))?;
        let mut data = vec![0u8; len as usize];
        file.read_exact(&mut data)?;
        while data.last() == Some(&0) {
            data.pop();
        }
        return Ok(Some(data));
    }
    Ok(None)
}

/// Hybrid discovery: sidecar `<filename>.options.json` / `<stem>.options.json` first,
/// then embedded `.vickopt` PE section.
pub(crate) fn discover_schema(mod_path: &Path) -> Result<Option<(ModOptionsSchema, &'static str)>> {
    let parent = mod_path.parent().context("Mod path has no parent folder")?;
    let file_name = mod_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or_default();
    let stem = mod_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or_default();
    for candidate in [
        format!("{file_name}.options.json"),
        format!("{stem}.options.json"),
    ] {
        if candidate == ".options.json" {
            continue;
        }
        let sidecar = parent.join(candidate);
        if let Some(bytes) = super::read_optional(&sidecar, MAX_SCHEMA_BYTES as u64)? {
            let schema = validate_schema(&bytes)
                .with_context(|| format!("Reading {}", sidecar.display()))?;
            return Ok(Some((schema, "sidecar")));
        }
    }
    if let Some(bytes) = read_pe_section(mod_path, PE_SECTION_NAME)? {
        let schema = validate_schema(&bytes).context("Reading embedded .vickopt section")?;
        return Ok(Some((schema, "embedded")));
    }
    Ok(None)
}

type RawFields = BTreeMap<String, Box<RawValue>>;

fn parse_unique_object(bytes: &[u8]) -> Result<RawFields> {
    struct Unique;
    impl<'de> Visitor<'de> for Unique {
        type Value = RawFields;
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("a settings object")
        }
        fn visit_map<A: MapAccess<'de>>(self, mut input: A) -> Result<RawFields, A::Error> {
            let mut fields = RawFields::new();
            while let Some((name, value)) = input.next_entry()? {
                if fields.insert(name, value).is_some() {
                    return Err(A::Error::custom("Duplicate property"));
                }
            }
            Ok(fields)
        }
    }
    let mut de = serde_json::Deserializer::from_slice(bytes);
    let fields = de.deserialize_map(Unique)?;
    de.end()?;
    Ok(fields)
}

fn valid_setting_json(raw: &str) -> Result<()> {
    ensure!(
        raw.len() <= MAX_VALUE_BYTES,
        "Setting value exceeds {MAX_VALUE_BYTES} bytes"
    );
    ensure!(
        !raw.trim_start().starts_with('{') && !raw.contains("$serde_json::private::RawValue"),
        "Unsupported setting value"
    );
    match serde_json::from_str::<serde_json::Value>(raw)? {
        v if is_scalar_json(&v) => Ok(()),
        serde_json::Value::Array(items) if items.iter().all(is_scalar_json) => Ok(()),
        _ => bail!("Unsupported setting value"),
    }
}

fn read_settings_doc(path: &Path) -> Result<(RawFields, RawFields)> {
    let Some(bytes) = super::read_optional(path, MAX_SETTINGS_BYTES as u64)? else {
        let mut fields = RawFields::new();
        fields.insert("schema".into(), to_raw_value(&1)?);
        return Ok((fields, RawFields::new()));
    };
    let mut fields = parse_unique_object(&bytes).context("Damaged settings.json")?;
    let schema = fields.get("schema").context("Missing schema")?.get();
    ensure!(
        serde_json::from_str::<u64>(schema)? == 1,
        "Unsupported settings schema"
    );
    let values = parse_unique_object(fields.remove("values").context("Missing values")?.get().as_bytes())
        .context("Damaged settings values")?;
    for (k, v) in &values {
        ensure!(valid_key(k), "Invalid setting key '{k}'");
        valid_setting_json(v.get())?;
    }
    Ok((fields, values))
}

fn write_settings_doc(dir: &Path, mut fields: RawFields, values: &RawFields) -> Result<()> {
    super::create_dir(dir)?;
    fields.insert("values".into(), to_raw_value(values)?);
    let bytes = serde_json::to_vec(&fields)?;
    ensure!(
        bytes.len() <= MAX_SETTINGS_BYTES,
        "settings.json exceeds {MAX_SETTINGS_BYTES} bytes"
    );
    let target = dir.join(SETTINGS_FILE);
    ensure!(
        super::metadata(&target)?.is_none_or(|m| m.is_file()),
        "Invalid settings target {}",
        target.display()
    );
    crate::settings::atomic_write(&target, &bytes)
}

fn data_plugins_root(config: &Config) -> Result<Option<PathBuf>> {
    if config.paths.data_dir.as_os_str().is_empty() {
        return Ok(None);
    }
    let _ = super::check_dir(&config.paths.data_dir)?;
    Ok(Some(config.paths.data_dir.join("mod-plugins")))
}

pub fn list(config: &Config) -> ModOptionsState {
    let mod_list = super::list(config);
    let native_mods_off = config.launch.disable_native_mods || mod_list.no_mods;
    let mut warnings = Vec::new();
    let plugins_root = match data_plugins_root(config) {
        Ok(root) => root,
        Err(e) => {
            warnings.push(format!("Data folder: {e:#}"));
            None
        }
    };
    let data_dir_ready = plugins_root.is_some();
    if native_mods_off {
        return ModOptionsState {
            native_mods_off: true,
            data_dir_ready,
            mods: Vec::new(),
            warnings,
        };
    }
    let mut mods = Vec::new();
    for entry in mod_list
        .mods
        .into_iter()
        .filter(|m| m.enabled && !m.conflict && !m.shadowed)
    {
        let (schema, source) = match discover_schema(&entry.path) {
            Ok(Some(pair)) => pair,
            Ok(None) => continue,
            Err(e) => {
                warnings.push(format!("{}: {e:#}", entry.name));
                continue;
            }
        };
        let Some(namespace) = plugin_namespace(&entry.name) else {
            warnings.push(format!("{}: unsupported filename for settings", entry.name));
            continue;
        };
        let mut saved = BTreeMap::new();
        let mut settings_error = None;
        if let Some(root) = &plugins_root {
            let path = root.join(&namespace).join(SETTINGS_FILE);
            match read_settings_doc(&path) {
                Ok((_, values)) => {
                    for opt in &schema.options {
                        if let Some(raw) = values.get(&opt.key)
                            && let Ok(val) = serde_json::from_str::<serde_json::Value>(raw.get())
                        {
                            saved.insert(opt.key.clone(), val);
                        }
                    }
                }
                Err(e) => {
                    settings_error = Some(format!("{e:#}"));
                }
            }
        }
        mods.push(ModOptionsEntry {
            mod_name: entry.name,
            mod_path: entry.path,
            namespace,
            source,
            schema,
            saved,
            settings_error,
        });
    }
    mods.sort_by(|a, b| {
        let a_core = a.mod_name.eq_ignore_ascii_case("vickimod_core.dll");
        let b_core = b.mod_name.eq_ignore_ascii_case("vickimod_core.dll");
        b_core
            .cmp(&a_core)
            .then_with(|| {
                a.schema
                    .title
                    .to_ascii_lowercase()
                    .cmp(&b.schema.title.to_ascii_lowercase())
            })
            .then_with(|| {
                a.mod_name
                    .to_ascii_lowercase()
                    .cmp(&b.mod_name.to_ascii_lowercase())
            })
    });
    ModOptionsState {
        native_mods_off: false,
        data_dir_ready,
        mods,
        warnings,
    }
}

fn resolve_active_mod(config: &Config, mod_path: &Path) -> Result<(String, ModOptionsSchema)> {
    let mod_list = super::list(config);
    ensure!(
        !config.launch.disable_native_mods && !mod_list.no_mods,
        "Native mods are turned off."
    );
    let entry = mod_list
        .mods
        .into_iter()
        .find(|m| m.enabled && !m.conflict && !m.shadowed && m.path == mod_path)
        .context("Mod is no longer active. Refresh and try again.")?;
    let (schema, _) = discover_schema(&entry.path)?
        .context("Mod does not declare launcher options.")?;
    let namespace =
        plugin_namespace(&entry.name).context("Unsupported mod filename for settings")?;
    Ok((namespace, schema))
}

pub fn set_value(
    config: &Config,
    mod_path: &Path,
    key: &str,
    value: serde_json::Value,
) -> Result<()> {
    let root = data_plugins_root(config)?
        .context("Choose the data folder in Settings → Launcher → Folders first.")?;
    let (namespace, schema) = resolve_active_mod(config, mod_path)?;
    let def = schema
        .options
        .iter()
        .find(|o| o.key == key)
        .with_context(|| format!("Unknown option key '{key}'"))?;
    validate_value(def, &value)?;
    let dir = root.join(namespace);
    let path = dir.join(SETTINGS_FILE);
    let (fields, mut values) = read_settings_doc(&path)?;
    let raw = to_raw_value(&value)?;
    valid_setting_json(raw.get())?;
    values.insert(key.to_owned(), raw);
    write_settings_doc(&dir, fields, &values)
}

pub fn reset_mod(config: &Config, mod_path: &Path) -> Result<()> {
    let root = data_plugins_root(config)?
        .context("Choose the data folder in Settings → Launcher → Folders first.")?;
    let (namespace, schema) = resolve_active_mod(config, mod_path)?;
    let dir = root.join(namespace);
    let path = dir.join(SETTINGS_FILE);
    if super::metadata(&path)?.is_none() {
        return Ok(());
    }
    let (fields, mut values) = read_settings_doc(&path)?;
    for opt in &schema.options {
        values.remove(&opt.key);
    }
    write_settings_doc(&dir, fields, &values)
}

/// Snapshots every `plugin-*/settings.json` values map for per-profile switching.
pub(crate) fn snapshot_all(config: &Config) -> Result<OptionsSnapshot> {
    let Some(root) = data_plugins_root(config)? else {
        return Ok(OptionsSnapshot::new());
    };
    if !super::check_dir(&root)? {
        return Ok(OptionsSnapshot::new());
    }
    let mut snapshot = OptionsSnapshot::new();
    for entry in fs::read_dir(&root)? {
        let entry = entry?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if !name.starts_with("plugin-") || !name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"_-.".contains(&b)) {
            continue;
        }
        let dir = entry.path();
        let Some(meta) = super::metadata(&dir)? else {
            continue;
        };
        if !meta.is_dir() {
            continue;
        }
        let settings_path = dir.join(SETTINGS_FILE);
        if super::metadata(&settings_path)?.is_none() {
            continue;
        }
        if let Ok((_, values)) = read_settings_doc(&settings_path)
            && !values.is_empty()
        {
            snapshot.insert(name, values);
        }
    }
    Ok(snapshot)
}

fn raw_maps_equal(a: &RawFields, b: &RawFields) -> bool {
    a.len() == b.len()
        && a.iter()
            .all(|(k, v)| b.get(k).is_some_and(|ov| ov.get() == v.get()))
}

/// Applies the target profile's mod-options snapshot into `<data_dir>/mod-plugins/plugin-*/settings.json`.
pub(crate) fn apply_snapshot(
    config: &Config,
    outgoing: &OptionsSnapshot,
    incoming: Option<&OptionsSnapshot>,
) -> Result<()> {
    let Some(root) = data_plugins_root(config)? else {
        return Ok(());
    };
    let empty_map = RawFields::new();
    let mut namespaces: BTreeSet<&str> = outgoing.keys().map(String::as_str).collect();
    if let Some(inc) = incoming {
        namespaces.extend(inc.keys().map(String::as_str));
    }
    for ns in namespaces {
        if !ns.starts_with("plugin-")
            || ns.contains("..")
            || !ns
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"_-.".contains(&b))
        {
            continue;
        }
        let target = incoming
            .and_then(|m| m.get(ns))
            .unwrap_or(&empty_map);
        let dir = root.join(ns);
        let path = dir.join(SETTINGS_FILE);
        let exists = super::metadata(&path)?.is_some();
        if !exists && target.is_empty() {
            continue;
        }
        let (fields, current) = read_settings_doc(&path)?;
        if raw_maps_equal(&current, target) {
            continue;
        }
        write_settings_doc(&dir, fields, target)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_minimal_pe(section_name: &[u8; 8], section_data: &[u8]) -> Vec<u8> {
        let mut pe = vec![0u8; 0x200];
        pe[0..2].copy_from_slice(b"MZ");
        pe[0x3C..0x40].copy_from_slice(&0x80u32.to_le_bytes());
        pe[0x80..0x84].copy_from_slice(b"PE\0\0");
        pe[0x80 + 6..0x80 + 8].copy_from_slice(&1u16.to_le_bytes()); // NumberOfSections = 1
        pe[0x80 + 20..0x80 + 22].copy_from_slice(&0u16.to_le_bytes()); // SizeOfOptionalHeader = 0
        let sec = 0x80 + 24;
        pe[sec..sec + 8].copy_from_slice(section_name);
        let raw_ptr = 0x200u32;
        let raw_size = section_data.len() as u32;
        pe[sec + 8..sec + 12].copy_from_slice(&raw_size.to_le_bytes());
        pe[sec + 16..sec + 20].copy_from_slice(&raw_size.to_le_bytes());
        pe[sec + 20..sec + 24].copy_from_slice(&raw_ptr.to_le_bytes());
        pe.extend_from_slice(section_data);
        pe
    }

    const SAMPLE_SCHEMA: &str = r#"{
        "schema": 1,
        "title": "Sample Mod",
        "options": [
            { "key": "enabled", "type": "toggle", "label": "Enabled", "default": true },
            { "key": "mode", "type": "select", "label": "Mode", "default": "off", "choices": [
                { "value": "off", "label": "Off" },
                { "value": "on", "label": "On" }
            ]},
            { "key": "radius", "type": "number", "label": "Radius", "default": 10, "min": 5, "max": 50, "step": 5, "integer": true, "unit": "m", "dependsOn": { "key": "enabled", "equals": true } },
            { "key": "tags", "type": "multiselect", "label": "Tags", "default": [], "choices": [
                { "value": "a", "label": "A" },
                { "value": "b", "label": "B" }
            ]},
            { "key": "label", "type": "text", "label": "Label", "default": "hi", "maxLength": 16 }
        ]
    }"#;

    #[test]
    fn validates_all_five_option_types_and_rejects_bad_schemas() {
        let schema = validate_schema(SAMPLE_SCHEMA.as_bytes()).unwrap();
        assert_eq!(schema.options.len(), 5);
        assert!(validate_schema(br#"{"schema":2,"title":"X","options":[{"key":"a","type":"toggle","label":"A","default":true}]}"#).is_err());
        assert!(validate_schema(br#"{"schema":1,"title":"X","extra":1,"options":[{"key":"a","type":"toggle","label":"A","default":true}]}"#).is_err());
        assert!(validate_schema(br#"{"schema":1,"schema":1,"title":"X","options":[{"key":"a","type":"toggle","label":"A","default":true}]}"#).is_err());
        assert!(validate_schema(br#"{"schema":1,"title":"X","options":[{"key":"a","type":"number","label":"A","default":99,"min":0,"max":10}]}"#).is_err());
        assert!(validate_schema(br#"{"schema":1,"title":"X","options":[{"key":"a","type":"toggle","label":"A","default":true,"dependsOn":{"key":"missing","equals":true}}]}"#).is_err());
    }

    #[test]
    fn discovers_embedded_pe_section_and_sidecar_precedence() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let mut padded = SAMPLE_SCHEMA.as_bytes().to_vec();
        padded.extend_from_slice(&[0u8; 8]);
        let mod_path = temp.path().join("sample.asi");
        fs::write(&mod_path, build_minimal_pe(b".vickopt", &padded))?;
        let (schema, source) = discover_schema(&mod_path)?.unwrap();
        assert_eq!(source, "embedded");
        assert_eq!(schema.title, "Sample Mod");

        let sidecar = temp.path().join("sample.asi.options.json");
        fs::write(&sidecar, SAMPLE_SCHEMA.replace("Sample Mod", "Sidecar Mod"))?;
        let (schema, source) = discover_schema(&mod_path)?.unwrap();
        assert_eq!(source, "sidecar");
        assert_eq!(schema.title, "Sidecar Mod");

        let plain = temp.path().join("plain.dll");
        fs::write(&plain, build_minimal_pe(b".rdata\0\0", b"hello"))?;
        assert!(discover_schema(&plain)?.is_none());
        Ok(())
    }

    #[test]
    fn set_and_reset_preserve_unrelated_keys() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let mods_dir = temp.path().join("mods");
        let data_dir = temp.path().join("data");
        fs::create_dir_all(&mods_dir)?;
        fs::create_dir_all(&data_dir)?;
        let mod_path = mods_dir.join("sample.asi");
        fs::write(&mod_path, build_minimal_pe(b".vickopt", SAMPLE_SCHEMA.as_bytes()))?;

        let mut config = Config::default();
        config.paths.mods_dir = mods_dir;
        config.paths.data_dir = data_dir.clone();

        let ns_dir = data_dir.join("mod-plugins").join("plugin-sample.asi");
        fs::create_dir_all(&ns_dir)?;
        fs::write(
            ns_dir.join("settings.json"),
            br#"{"schema":1,"future":true,"values":{"other":"keep"}}"#,
        )?;

        set_value(&config, &mod_path, "mode", serde_json::json!("on"))?;
        set_value(&config, &mod_path, "tags", serde_json::json!(["a", "b"]))?;
        let listed = list(&config);
        assert_eq!(listed.mods.len(), 1);
        assert_eq!(listed.mods[0].saved["mode"], serde_json::json!("on"));
        assert_eq!(listed.mods[0].saved["tags"], serde_json::json!(["a", "b"]));

        reset_mod(&config, &mod_path)?;
        let (_, values) = read_settings_doc(&ns_dir.join("settings.json"))?;
        assert!(!values.contains_key("mode"));
        assert!(!values.contains_key("tags"));
        assert_eq!(values["other"].get(), r#""keep""#);
        Ok(())
    }
}
