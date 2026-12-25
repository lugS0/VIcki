//! Per-plugin storage. Reads never create a directory or rewrite a document.
use serde::de::{Error, MapAccess, Visitor};
use serde_json::value::{RawValue, to_raw_value};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{ErrorKind, Read, Write},
    path::{Component, Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering},
    },
};

use vicki_mod_api::{
    INCOMPATIBLE as SCHEMA, INVALID, IO_ERROR as IO, LIMIT, UNAVAILABLE as MISSING,
};
const MAX_FILE: usize = 64 * 1024;
const MAX_VALUE: usize = 4096;
const FILE: &str = "settings.json";

// Includes the complete read-modify-rename cycle, even for two handles to
// the same plugin. No plugin callbacks are made while holding this lock.
static ACCESS: Mutex<()> = Mutex::new(());

pub(super) struct Storage {
    dir: Option<PathBuf>,
}

fn valid_key(key: &str) -> bool {
    (1..=64).contains(&key.len())
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
}

fn setting_value(json: &str, error: i32) -> Result<(), i32> {
    if json.len() > MAX_VALUE {
        return Err(LIMIT);
    }
    // With raw_value enabled serde_json can interpret a reserved object as a scalar.
    if json.trim_start().starts_with('{') || json.contains("$serde_json::private::RawValue") {
        return Err(error);
    }
    match serde_json::from_str::<serde_json::Value>(json) {
        Ok(value) if !value.is_array() && !value.is_object() => Ok(()),
        Ok(serde_json::Value::Array(items))
            if items.iter().all(|v| !v.is_array() && !v.is_object()) =>
        {
            Ok(())
        }
        _ => Err(error),
    }
}

// Preserve unknown fields (including numeric precision) and refuse duplicate
// properties instead of silently keeping only the last one during an update.
type Fields = BTreeMap<String, Box<RawValue>>;

fn object(bytes: &[u8]) -> Result<Fields, i32> {
    use serde::Deserializer;
    struct Unique;
    impl<'de> Visitor<'de> for Unique {
        type Value = Fields;

        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("a settings object")
        }

        fn visit_map<A: MapAccess<'de>>(self, mut input: A) -> Result<Fields, A::Error> {
            let mut fields = Fields::new();
            while let Some((name, value)) = input.next_entry()? {
                if fields.insert(name, value).is_some() {
                    return Err(A::Error::custom("Duplicate property"));
                }
            }
            Ok(fields)
        }
    }
    let mut input = serde_json::Deserializer::from_slice(bytes);
    let fields = input.deserialize_map(Unique).map_err(|_| IO)?;
    input.end().map_err(|_| IO)?;
    Ok(fields)
}

fn metadata(path: &Path) -> Result<Option<fs::Metadata>, i32> {
    let meta = match path.symlink_metadata() {
        Ok(meta) => meta,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(IO),
    };
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return Err(IO);
        }
    }
    if meta.is_symlink() {
        return Err(IO);
    }
    Ok(Some(meta))
}

fn directory(dir: &Path, create: bool) -> Result<(), i32> {
    larp_core::ensure_outside_repo(dir).map_err(|_| IO)?;
    // Validate each ancestor before descending, including the data root.
    let ancestors: Vec<_> = dir.ancestors().collect();
    for path in ancestors.into_iter().rev() {
        match metadata(path)? {
            Some(meta) if meta.is_dir() => (),
            None if create => {
                fs::create_dir(path).map_err(|_| IO)?;
                if !metadata(path)?.is_some_and(|m| m.is_dir()) {
                    return Err(IO);
                }
            }
            None => return Err(MISSING),
            _ => return Err(IO),
        }
    }
    Ok(())
}

fn load(dir: &Path) -> Result<(Fields, Fields), i32> {
    let path = dir.join(FILE);
    let Some(meta) = metadata(&path)? else {
        let mut fields = Fields::new();
        fields.insert("schema".into(), to_raw_value(&1).map_err(|_| IO)?);
        return Ok((fields, Fields::new()));
    };
    if !meta.is_file() {
        return Err(IO);
    }
    let mut bytes = Vec::new();
    File::open(path)
        .map_err(|_| IO)?
        .take(MAX_FILE as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| IO)?;
    if bytes.len() > MAX_FILE {
        return Err(LIMIT);
    }
    let mut fields = object(&bytes)?;
    let schema = fields.get("schema").ok_or(IO)?.get();
    if serde_json::from_str::<u64>(schema).map_err(|_| IO)? != 1 {
        return Err(SCHEMA);
    }
    let values = object(fields.remove("values").ok_or(IO)?.get().as_bytes())?;
    for (key, value) in &values {
        if !valid_key(key) {
            return Err(IO);
        }
        setting_value(value.get(), IO)?;
    }
    Ok((fields, values))
}

fn publish(dir: &Path, bytes: &[u8]) -> Result<(), i32> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let target = dir.join(FILE);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let temp = dir.join(format!(".settings-{}-{id}.tmp", std::process::id()));
    directory(dir, false)?;
    let mut file = File::create_new(&temp).map_err(|_| IO)?;
    let result = (|| {
        file.write_all(bytes).map_err(|_| IO)?;
        file.sync_all().map_err(|_| IO)?;
        drop(file);
        directory(dir, false)?;
        if metadata(&target)?.is_some_and(|m| !m.is_file())
            || !metadata(&temp)?.is_some_and(|m| m.is_file())
        {
            return Err(IO);
        }
        fs::rename(&temp, target).map_err(|_| IO)
    })();
    if result.is_err() && directory(dir, false).is_ok() {
        let _ = fs::remove_file(temp);
    }
    result
}

impl Storage {
    pub(super) fn new(root: PathBuf, id: &str) -> Self {
        let valid = (1..=96).contains(&id.len())
            && !id.starts_with('.')
            && !id.ends_with('.')
            && !id.contains("..")
            && id
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"_-.".contains(&b))
            && !root.as_os_str().is_empty()
            && !root.components().any(|p| p == Component::ParentDir);
        let dir = valid
            .then(|| std::path::absolute(root).ok())
            .flatten()
            .map(|root| root.join("mod-plugins").join(id));
        Self { dir }
    }

    fn dir(&self, create: bool) -> Result<&Path, i32> {
        let dir = self.dir.as_deref().ok_or(INVALID)?;
        directory(dir, create)?;
        Ok(dir)
    }

    pub(super) fn data_dir(&self) -> Result<PathBuf, i32> {
        let _guard = ACCESS.lock().map_err(|_| IO)?;
        self.dir(true).map(Path::to_owned)
    }

    pub(super) fn get(&self, key: &str) -> Result<String, i32> {
        if !valid_key(key) {
            return Err(INVALID);
        }
        let _guard = ACCESS.lock().map_err(|_| IO)?;
        let (_, values) = load(self.dir(false)?)?;
        values.get(key).map(|v| v.get().to_owned()).ok_or(MISSING)
    }

    pub(super) fn set(&self, key: &str, json: &str) -> Result<(), i32> {
        if !valid_key(key) {
            return Err(INVALID);
        }
        setting_value(json, INVALID)?;
        let value = RawValue::from_string(json.to_owned()).map_err(|_| INVALID)?;
        let _guard = ACCESS.lock().map_err(|_| IO)?;
        let dir = self.dir(true)?;
        let (mut fields, mut values) = load(dir)?;
        values.insert(key.to_owned(), value);
        fields.insert("values".into(), to_raw_value(&values).map_err(|_| IO)?);
        let bytes = serde_json::to_vec(&fields).map_err(|_| IO)?;
        if bytes.len() > MAX_FILE {
            return Err(LIMIT);
        }
        publish(dir, &bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Scratch(PathBuf);

    impl Scratch {
        fn new() -> Self {
            static ID: AtomicU64 = AtomicU64::new(0);
            let path = std::env::temp_dir().join(format!(
                "larp-mod-storage-{}-{}",
                std::process::id(),
                ID.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&path).unwrap();
            Self(path)
        }

        fn storage(&self) -> Storage {
            Storage::new(self.0.join("data"), "plugin-example.asi")
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn lazy_isolated_and_preserves_unrelated_fields() {
        let scratch = Scratch::new();
        let one = scratch.storage();
        let two = Storage::new(scratch.0.join("data"), "plugin-other.dll");
        assert_eq!(one.get("key"), Err(MISSING));
        assert!(!scratch.0.join("data").exists());
        let dir = one.data_dir().unwrap();
        assert_eq!(dir, scratch.0.join("data/mod-plugins/plugin-example.asi"));
        let path = dir.join(FILE);
        fs::write(&path, br#"{"schema":1,"future":{"n":123456789012345678901},"values":{"old":0.1234567890123456789}}"#).unwrap();
        two.set("key", "false").unwrap();
        for value in ["true", "null", "-7", r#""hello""#] {
            one.set("key", value).unwrap();
            assert_eq!(scratch.storage().get("key").unwrap(), value);
        }
        assert_eq!(one.get("old").unwrap(), "0.1234567890123456789");
        assert!(
            fs::read_to_string(path)
                .unwrap()
                .contains(r#""future":{"n":123456789012345678901}"#)
        );
        assert_eq!(two.get("key").unwrap(), "false");
        assert_eq!(fs::read_dir(dir).unwrap().count(), 1);
    }

    #[test]
    fn invalid_input_and_repo_paths_create_nothing() {
        let scratch = Scratch::new();
        let store = scratch.storage();
        for id in [
            "",
            ".",
            "..",
            "../outside",
            r"..\outside",
            "C:other",
            "/abs",
            "a/b",
            "x\0y",
        ] {
            assert_eq!(Storage::new(scratch.0.clone(), id).data_dir(), Err(INVALID));
        }
        for key in ["", "a/b", "a.b", "é", &"x".repeat(65)] {
            assert_eq!(store.set(key, "1"), Err(INVALID));
            assert_eq!(store.get(key), Err(INVALID));
        }
        for value in [
            "",
            "bad",
            "[[]]",
            "[{}]",
            "{}",
            "1 2",
            r#" {"$serde_json::private::RawValue":"true"}"#,
            r#"[{"$serde_json::private::RawValue":"true"}]"#,
        ] {
            assert_eq!(store.set("key", value), Err(INVALID));
        }
        assert_eq!(fs::read_dir(&scratch.0).unwrap().count(), 0);
        fs::write(scratch.0.join(".larp-root"), b"").unwrap();
        assert_eq!(store.set("key", "1"), Err(IO));
        assert!(!scratch.0.join("data").exists());
    }

    #[test]
    fn never_replaces_a_damaged_or_unsupported_store() {
        let scratch = Scratch::new();
        let store = scratch.storage();
        let path = store.data_dir().unwrap().join(FILE);
        for (raw, error) in [
            ("bad", IO),
            (
                r#"{"schema":1,"values":{"a":{"$serde_json::private::RawValue":"true"}}}"#,
                IO,
            ),
            (r#"{"schema":2,"values":{}}"#, SCHEMA),
            (r#"{"schema":1,"schema":1,"values":{}}"#, IO),
            (r#"{"schema":1,"values":{"a":0,"a":1}}"#, IO),
            (r#"{"schema":1,"values":{"a":[{}]}}"#, IO),
            (r#"{"schema":1,"values":{"a":[[]]}}"#, IO),
            (r#"{"schema":1,"values":{}} trailing"#, IO),
            (&" ".repeat(MAX_FILE + 1), LIMIT),
        ] {
            fs::write(&path, raw).unwrap();
            assert_eq!(store.get("a"), Err(error));
            assert_eq!(store.set("a", "1"), Err(error));
            assert_eq!(fs::read_to_string(&path).unwrap(), raw);
        }
    }

    #[test]
    fn round_trips_flat_scalar_arrays_with_scalars() {
        let scratch = Scratch::new();
        let store = scratch.storage();
        for (key, value) in [
            ("empty", "[]"),
            ("districts", r#"["0x56479F41","0x36F4173E"]"#),
            ("nums", "[1,2,3]"),
            ("flags", "[true,false]"),
            ("enabled", "true"),
        ] {
            store.set(key, value).unwrap();
            assert_eq!(scratch.storage().get(key).unwrap(), value);
        }
    }

    #[test]
    fn enforces_value_and_document_limits_before_replacement() {
        let scratch = Scratch::new();
        let store = scratch.storage();
        let value = format!("\"{}\"", "a".repeat(MAX_VALUE - 2));
        let key = "K_-0".repeat(16);
        store.set(&key, &value).unwrap();
        assert_eq!(store.set(&key, &format!(" {value}")), Err(LIMIT));
        for i in 1..15 {
            store.set(&i.to_string(), &value).unwrap();
        }
        let path = store.data_dir().unwrap().join(FILE);
        let before = fs::read(&path).unwrap();
        assert_eq!(store.set("extra", &value), Err(LIMIT));
        assert_eq!(fs::read(path).unwrap(), before);
        assert_eq!(store.get(&key).unwrap(), value);
    }

    #[test]
    fn simultaneous_handles_keep_all_updates() {
        let scratch = Scratch::new();
        std::thread::scope(|scope| {
            for i in 0..8 {
                let store = scratch.storage();
                scope.spawn(move || store.set(&i.to_string(), "true").unwrap());
            }
        });
        for i in 0..8 {
            assert_eq!(scratch.storage().get(&i.to_string()).unwrap(), "true");
        }
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn rejects_linked_ancestors_and_settings_files() {
        #[cfg(unix)]
        use std::os::unix::fs::{symlink as link_dir, symlink as link_file};
        #[cfg(windows)]
        use std::os::windows::fs::{symlink_dir as link_dir, symlink_file as link_file};

        let scratch = Scratch::new();
        let target = Scratch::new();
        let alias = scratch.0.join("alias");
        let made = link_dir(&target.0, &alias);
        #[cfg(windows)]
        if made.as_ref().is_err_and(|e| e.raw_os_error() == Some(1314)) {
            // Windows requires Developer Mode or the create-symbolic-link privilege.
            eprintln!("Skipping linked settings paths because symlink creation is unavailable");
            return;
        }
        made.unwrap();
        let store = Storage::new(alias.join("nested"), "plugin-test.asi");
        assert_eq!(store.set("x", "1"), Err(IO));
        assert!(!target.0.join("nested").exists());
        let store = scratch.storage();
        let original = target.0.join(FILE);
        fs::write(&original, br#"{"schema":1,"values":{"x":2}}"#).unwrap();
        link_file(&original, store.data_dir().unwrap().join(FILE)).unwrap();
        assert_eq!(store.get("x"), Err(IO));
        assert_eq!(store.set("x", "1"), Err(IO));
        assert_eq!(
            fs::read(original).unwrap(),
            br#"{"schema":1,"values":{"x":2}}"#
        );
    }
}
