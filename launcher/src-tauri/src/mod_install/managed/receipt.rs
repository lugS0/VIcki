//! The receipt is local, untrusted data. It cannot introduce a destination,
//! a URL, a command, or a new plugin into the installer's allowlist.
use super::*;
use crate::mod_dependencies::read_selected;
use larp_launcher::mod_plan::AssetKey;
use std::io::Write;

pub(super) const FILE: &str = transaction::RECEIPT;
const LIMIT: usize = 1024 * 1024;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Entry {
    pub sha256: String,
    // An identical file present before the first install is never ours.
    pub owned: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct Receipt {
    pub schema: u8,
    pub version: String,
    pub package_sha256: String,
    // Advisory update comparison only. Installation always checks signed
    // release metadata and the actual files independently.
    #[serde(
        default,
        skip_serializing_if = "BTreeMap::is_empty",
        deserialize_with = "pins"
    )]
    pub package_pins: BTreeMap<String, String>,
    pub selections: Vec<String>,
    pub assets: BTreeMap<String, AssetKey>,
    pub files: BTreeMap<String, Entry>,
}

// A missing field denotes a legacy receipt. A present map must identify
// each component exactly once, including in the original JSON.
fn pins<'de, D: serde::Deserializer<'de>>(d: D) -> Result<BTreeMap<String, String>, D::Error> {
    use serde::de::{Error, MapAccess, Visitor};
    struct Pins;
    impl<'de> Visitor<'de> for Pins {
        type Value = BTreeMap<String, String>;

        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("a nonempty map of Six Mods package hashes")
        }

        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut pins = BTreeMap::new();
            while let Some((id, hash)) = map.next_entry()? {
                if pins.insert(id, hash).is_some() {
                    return Err(A::Error::custom("Duplicate Six Mods package pin."));
                }
            }
            if pins.is_empty() {
                return Err(A::Error::custom("Empty Six Mods package inventory."));
            }
            Ok(pins)
        }
    }
    d.deserialize_map(Pins)
}

fn sha(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|c| c.is_ascii_digit() || matches!(c, b'a'..=b'f'))
}

impl Receipt {
    pub fn new(package: &Package) -> Self {
        let mut record = Self {
            schema: 1,
            version: package.version().into(),
            package_sha256: package.digest().into(),
            package_pins: BTreeMap::new(),
            selections: package.plan.selections(),
            assets: package.plan.asset_keys(),
            files: BTreeMap::new(),
        };
        record.record_pins(package);
        record
    }

    pub fn record_pins(&mut self, package: &Package) {
        if package.is_split() {
            self.package_pins = package
                .package_pins
                .iter()
                .filter(|(id, _)| self.selections.contains(id))
                .map(|(id, hash)| (id.clone(), hash.clone()))
                .collect();
        }
    }

    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.schema == 1 && sha(&self.package_sha256) && !self.files.is_empty(),
            "Invalid Six Mods installation record."
        );
        semver::Version::parse(&self.version)?;
        let mut previous = BTreeSet::new();
        let mut allowed = BTreeSet::new();
        for choice in &self.selections {
            let parent = match choice.as_str() {
                "core" => None,
                INTERIORS => Some("interiors"),
                LOGOS => Some("vehicles"),
                NAMES => Some(LOGOS),
                plugin => {
                    let path = mod_plan::index::plugin_destination(plugin)
                        .context("Unknown installed component.")?;
                    allowed.insert(path);
                    Some("core")
                }
            };
            ensure!(
                parent.is_none_or(|p| previous.contains(p)) && previous.insert(choice.as_str()),
                "Invalid installed selection."
            );
        }
        ensure!(
            previous.contains("interiors") == previous.contains(INTERIORS),
            "Incomplete interior selection."
        );
        if !self.package_pins.is_empty() {
            let components = previous.iter().filter(|id| !id.contains('/'));
            ensure!(
                self.package_pins
                    .keys()
                    .map(String::as_str)
                    .eq(components.copied())
                    && self.package_pins.values().all(|pin| sha(pin)),
                "Invalid Six Mods package inventory."
            );
        }
        // Only compiled-in recipes can extend this set. Never derive permission
        // to overwrite a settings file from an arbitrary path in the receipt.
        if previous.contains("core") {
            let recipe = mod_plan::inspect(super::super::trust::SIX_MODS)?;
            allowed.extend(
                recipe
                    .package_files()
                    .filter(|(id, _)| *id == "core")
                    .map(|(_, path)| path.to_owned()),
            );
        }
        ensure!(
            allowed.iter().all(|path| self.files.contains_key(path)),
            "Incomplete Six Mods package record."
        );
        for (id, key) in &self.assets {
            ensure!(
                matches!(id.as_str(), LOGOS | INTERIORS)
                    && key.data_format > 0
                    && key.game_build.len() <= 64
                    && key.inputs.iter().all(|v| sha(v)),
                "Invalid asset record."
            );
            semver::Version::parse(&key.data_version)?;
        }
        for id in [LOGOS, INTERIORS] {
            ensure!(
                !previous.contains(id) || self.assets.contains_key(id),
                "Missing asset record."
            );
        }
        let mut inventory = BTreeMap::new();
        for (path, file) in &self.files {
            ensure!(sha(&file.sha256), "Invalid installed file hash.");
            match asset(path) {
                Some(LOGOS) => {
                    inventory.insert(path[DATA.len()..].to_owned(), file.sha256.clone());
                }
                Some(INTERIORS) => (),
                _ => ensure!(
                    allowed.contains(path.as_str()),
                    "Unexpected installation record path."
                ),
            }
        }
        ensure!(
            self.files.contains_key(CATALOG) == self.assets.contains_key(INTERIORS)
                && self
                    .assets
                    .get(INTERIORS)
                    .is_none_or(|k| k.inputs.is_empty()),
            "Invalid catalog record."
        );
        if let Some(key) = self.assets.get(LOGOS) {
            ensure!(
                (1..=2).contains(&key.inputs.len())
                    && (!previous.contains(LOGOS)
                        || previous.contains(NAMES) == (key.inputs.len() == 2)),
                "Invalid vehicle input record."
            );
            vehicles::verify_inventory(&inventory, key.inputs.len() == 2)?;
        } else {
            ensure!(inventory.is_empty(), "Missing vehicle input record.");
        }
        Ok(())
    }
}

pub(super) fn read(
    runtime: &Path,
    cancel: &CancellationToken,
) -> Result<Option<(String, Receipt)>> {
    let path = runtime.join(FILE);
    if let Some(meta) = mods::metadata(&path)? {
        ensure!(
            meta.len() <= LIMIT as u64,
            "Oversized Six Mods installation record."
        );
    }
    let Some(digest) = transaction::inspect(runtime, FILE, cancel)? else {
        return Ok(None);
    };
    let bytes = read_selected(&path, "json", LIMIT)?;
    ensure!(
        hash(&bytes) == digest,
        "The installation record changed during review."
    );
    let record: Receipt = serde_json::from_slice(&bytes)?;
    record.validate()?;
    Ok(Some((digest, record)))
}

pub(super) fn publish(
    runtime: &Path,
    staged: &Path,
    mut changes: Vec<Change>,
    before: Option<String>,
    record: Option<Receipt>,
    cancel: &CancellationToken,
) -> Result<()> {
    let after = if let Some(record) = record {
        record.validate()?;
        let bytes = serde_json::to_vec_pretty(&record)?;
        ensure!(
            bytes.len() <= LIMIT,
            "Oversized Six Mods installation record."
        );
        let mut output = fs::File::create_new(staged.join(FILE))?;
        output.write_all(&bytes)?;
        output.sync_all()?;
        Some(hash(&bytes))
    } else {
        None
    };
    // A failed record write or stale review must roll the payload back too.
    changes.push(Change {
        path: FILE.into(),
        before,
        after,
    });
    transaction::reconcile(runtime, staged, &changes, cancel)
}
