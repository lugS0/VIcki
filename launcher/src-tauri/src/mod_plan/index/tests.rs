use super::*;
use serde_json::{Value, json};
use ssh_key::{HashAlg, LineEnding, PrivateKey, private::Ed25519Keypair};

fn fixture() -> Value {
    let packages: Vec<_> = PACKAGES
        .iter()
        .enumerate()
        .map(|(i, id)| {
            json!({
                "id": id, "requires": if i == 0 { vec![] } else { vec!["core"] },
                "file": format!("vickimod-{id}-win64.zip"), "bytes": (i+1)*100,
                "sha256": format!("{i:064x}"),
            })
        })
        .collect();
    json!({
        "schema": 1, "id": "vickimod", "version": "0.1.0",
        "gameBuild": env!("VICKI_GAME_VERSION"), "source": "a".repeat(40),
        "packages": packages,
        "launcher": {
            "package": {"file": "vickimod-win64.zip", "bytes": 5400, "sha256": "b".repeat(64)},
            "manifest": {"file": "vicki-mod.json", "bytes": 5756, "sha256": "c".repeat(64)}
        }
    })
}

fn sign(raw: &str, namespace: &str) -> (String, String) {
    let key = PrivateKey::from(Ed25519Keypair::from_seed(&[9; 32]));
    let signature = key
        .sign(namespace, HashAlg::Sha512, raw.as_bytes())
        .unwrap();
    (
        key.public_key().to_openssh().unwrap(),
        signature.to_pem(LineEnding::LF).unwrap(),
    )
}

fn signed(raw: &str, version: &str) -> Result<VerifiedIndex> {
    let (key, sig) = sign(raw, NAMESPACE);
    authenticate(raw, &sig, version, &key)
}

/// Exercise the actual packer's output without altering the preview or
/// teaching production code to trust local packages.
#[test]
#[ignore = "Set VICKIMOD_PREVIEW to the unsigned VIckiMOD build output"]
fn vickimod_preview_split_archives() -> Result<()> {
    use sha2::{Digest, Sha256};
    use std::{
        fs::File,
        io::{self, Cursor, Read},
        path::PathBuf,
    };

    let dir = PathBuf::from(std::env::var_os("VICKIMOD_PREVIEW").context("Missing preview")?);
    let read = |name: &str, limit: usize| -> Result<Vec<u8>> {
        let mut bytes = Vec::new();
        File::open(dir.join(name))?
            .take(limit as u64 + 1)
            .read_to_end(&mut bytes)?;
        ensure!(bytes.len() <= limit, "Oversized {name}");
        Ok(bytes)
    };
    let raw = String::from_utf8(read("vickimod-index.json", MAX_MANIFEST_BYTES)?)?;
    let recipe = String::from_utf8(read("vicki-mod.json", MAX_MANIFEST_BYTES)?)?;
    let manifest = super::super::inspect(&recipe)?;
    let version = manifest.version();
    // Even when signed by the test publisher, a preview is not a release.
    let error = signed(&raw, version).unwrap_err();
    assert!(error.to_string().contains("previews are unsupported"));
    let source = serde_json::from_str::<Index>(&raw)?.source;
    let commit = source
        .strip_suffix(" (local preview)")
        .context("Expected a preview build")?;
    // Only remove the local marker in memory. Authentication below checks
    // the 40-character commit, complete package graph and file pins.
    let candidate = raw.replacen(&source, commit, 1);
    let index = signed(&candidate, version)?;
    assert!(inspect(&candidate, &sign(&candidate, NAMESPACE).1, version).is_err());
    let catalog = index.catalog(&recipe)?;
    let full = read("vickimod-win64.zip", MAX_PACKAGE_BYTES)?;
    assert_eq!(full.len() as u64, index.0.launcher.package.bytes);
    catalog.verify_package(&full)?;
    let selection: Vec<_> = PACKAGES[1..].iter().map(|id| id.to_string()).collect();
    let plan = index.plan(&selection)?;
    assert_eq!(plan.packages().len(), PACKAGES.len());
    let assembled = plan.assemble(&catalog, read)?;
    let mut combined = zip::ZipArchive::new(Cursor::new(full))?;
    let mut split = zip::ZipArchive::new(Cursor::new(assembled))?;
    let mut wanted: BTreeSet<_> = catalog
        .components
        .iter()
        .flat_map(|c| c.install.iter().map(|file| file.from.as_str()))
        .collect();
    wanted.extend([
        "tools/vickimod-catalog.exe",
        "tools/vickimod-catalog",
        "tools/vickimod-logos.exe",
        "tools/vickimod-logos",
    ]);
    assert_eq!(split.file_names().collect::<BTreeSet<_>>(), wanted);
    for i in 0..split.len() {
        let mut member = split.by_index(i)?;
        let mut original = combined.by_name(member.name())?;
        let mut hash = Sha256::new();
        let count = io::copy(&mut member, &mut hash)?;
        let mut expected = Sha256::new();
        assert_eq!(
            io::copy(&mut original.by_ref().take(count + 1), &mut expected)?,
            count
        );
        assert_eq!(hash.finalize(), expected.finalize(), "{}", member.name());
    }
    Ok(())
}

#[test]
fn catalog_binds_the_signed_recipe_and_resolves_split_plugins_and_features() -> Result<()> {
    use sha2::{Digest, Sha256};
    let raw = include_str!("../../../../../docs/examples/vickimod/vicki-mod.json");
    let recipe = super::super::inspect(raw)?;
    let mut doc = fixture();
    doc["version"] = recipe.version().into();
    doc["launcher"]["package"]["sha256"] = recipe.package_digest().into();
    doc["launcher"]["manifest"]["bytes"] = raw.len().into();
    doc["launcher"]["manifest"]["sha256"] = format!("{:x}", Sha256::digest(raw.as_bytes())).into();
    let index = signed(&doc.to_string(), recipe.version())?;
    let catalog = index.catalog(raw)?;
    assert_eq!(catalog.components.len(), PACKAGES.len());
    let text = serde_json::to_string(&catalog)?;
    let plan = super::super::plan_for_reuse(
        &text,
        &[
            "vehicles/real-car-logos/names".into(),
            "gps".into(),
            "interiors/catalog/existing".into(),
        ],
    )?;
    assert_eq!(plan.files().count(), 13);
    assert_eq!(plan.downloads.len(), 2);
    assert!(plan.catalog_generator().is_none());
    assert!(
        plan.files()
            .any(|mapping| mapping == ("optional/vickimod_gps.asi", "mods/vickimod_gps.asi"))
    );
    assert!(index.catalog(&format!("{raw} ")).is_err());
    doc["launcher"]["package"]["sha256"] = "f".repeat(64).into();
    assert!(
        signed(&doc.to_string(), recipe.version())?
            .catalog(raw)
            .is_err()
    );
    Ok(())
}

#[test]
fn verifies_original_bytes_namespace_publisher_and_release() {
    let raw = serde_json::to_string_pretty(&fixture()).unwrap();
    let (key, sig) = sign(&raw, NAMESPACE);
    authenticate(&raw, &sig, "0.1.0", &key).unwrap();
    assert!(inspect(&raw, &sig, "0.1.0").is_err());
    assert!(authenticate(&raw, &sig, "0.1.1", &key).is_err());
    assert!(authenticate(&raw.replace('\n', "\r\n"), &sig, "0.1.0", &key).is_err());
    for wrong in [
        "",
        "bad signature",
        &sign(&raw, "vicki-mod-v1").1,
        &" ".repeat(8193),
    ] {
        assert!(authenticate(&raw, wrong, "0.1.0", &key).is_err());
    }
    assert!(signed(&format!("{raw}{}", " ".repeat(MAX_MANIFEST_BYTES)), "0.1.0").is_err());
}

#[test]
fn release_versions_follow_the_vickimod_tag_contract() {
    for (version, valid) in [
        ("0.1.0", true),
        ("1.2.3-beta.0", true),
        ("1.2.3-rc.12", true),
        ("v0.1.0", false),
        ("01.2.3", false),
        ("1.2.3-rc.01", false),
        ("1.2.3+extra", false),
        ("1.2.3-dev.1", false),
        ("1.2.3\n", false),
    ] {
        let mut doc = fixture();
        doc["version"] = version.into();
        assert_eq!(
            signed(&doc.to_string(), version).is_ok(),
            valid,
            "{version:?}"
        );
    }
}

#[test]
fn rejects_signed_malformed_records_even_for_unselected_packages() {
    for (path, value) in [
        ("/schema", json!(2)),
        ("/id", json!("other")),
        ("/gameBuild", json!("0.0.0.0")),
        ("/source", json!("a".repeat(40) + " (local preview)")),
        ("/source", json!("z".repeat(40))),
        ("/packages/1/id", json!("gps")),
        ("/packages/1/id", json!("unknown")),
        ("/packages/0/requires", json!(["vehicles"])),
        ("/packages/2/requires", json!([])),
        ("/packages/2/requires", json!(["core", "core"])),
        ("/packages/2/requires", json!(["coop"])),
        ("/packages/2/file", json!("../vickimod-coop-win64.zip")),
        ("/packages/4/file", json!("vickimod-core-win64.zip")),
        ("/packages/2/sha256", json!("ab")),
        ("/packages/3/sha256", json!("A".repeat(64))),
        ("/packages/7/bytes", json!(0)),
        ("/packages/7/bytes", json!(MAX_PACKAGE_BYTES + 1)),
        ("/packages/7/bytes", json!(-1)),
        ("/launcher/package/file", json!("other.zip")),
        ("/launcher/manifest/bytes", json!(MAX_MANIFEST_BYTES + 1)),
        (
            "/launcher/manifest",
            json!(["vicki-mod.json", 123, "d".repeat(64)]),
        ),
        (
            "/packages/0",
            json!(["core", [], "vickimod-core-win64.zip", 100, "d".repeat(64)]),
        ),
    ] {
        let mut doc = fixture();
        *doc.pointer_mut(path).unwrap() = value;
        assert!(signed(&doc.to_string(), "0.1.0").is_err(), "{path}");
    }
    let mut doc = fixture();
    let raw = doc
        .to_string()
        .replacen("\"schema\":1", "\"schema\":1,\"schema\":1", 1);
    assert!(signed(&raw, "0.1.0").is_err());
    doc["packages"][0]["url"] = "https://example.org".into();
    assert!(signed(&doc.to_string(), "0.1.0").is_err());
    let mut doc = fixture();
    doc["packages"].as_array_mut().unwrap().pop();
    assert!(signed(&doc.to_string(), "0.1.0").is_err());
}

#[test]
fn plans_only_selected_zips_with_core_once_and_preserves_pins() {
    let mut doc = fixture();
    doc["packages"].as_array_mut().unwrap().reverse();
    let catalog = || signed(&doc.to_string(), "0.1.0").unwrap();
    let plan =
        |ids: &[&str]| catalog().plan(&ids.iter().map(|s| s.to_string()).collect::<Vec<_>>());
    let selected = plan(&["vehicles", "gps"]).unwrap();
    let output = serde_json::to_value(selected).unwrap();
    assert_eq!(output["downloadBytes"], 1600);
    assert_eq!(
        output["downloads"],
        json!([doc["packages"][9], doc["packages"][5], doc["packages"][0]])
    );
    assert_eq!(output["source"], doc["source"]);
    assert_eq!(output["version"], doc["version"]);
    assert_eq!(output["gameBuild"], doc["gameBuild"]);
    assert_eq!(plan(&["core"]).unwrap().download_bytes, 100);
    assert_eq!(plan(&["gps", "core"]).unwrap().download_bytes, 600);
    assert_eq!(plan(&PACKAGES).unwrap().download_bytes, 5500);
    for bad in [
        &[][..],
        &["gps", "gps"],
        &["unknown"],
        &["GPS"],
        &["vehicles/real-car-logos"],
    ] {
        assert!(plan(bad).is_err());
    }
}
