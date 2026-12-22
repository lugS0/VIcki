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
                "file": format!("six-{id}-win64.zip"), "bytes": (i+1)*100,
                "sha256": format!("{i:064x}"),
            })
        })
        .collect();
    json!({
        "schema": 1, "id": "six-mods", "version": "0.1.0",
        "gameBuild": env!("SIX_GAME_VERSION"), "source": "a".repeat(40),
        "packages": packages,
        "launcher": {
            "package": {"file": "six-mods-win64.zip", "bytes": 5400, "sha256": "b".repeat(64)},
            "manifest": {"file": "vodka-mod.json", "bytes": 5756, "sha256": "c".repeat(64)}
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
        &sign(&raw, "six-vodka-mod-v1").1,
        &" ".repeat(8193),
    ] {
        assert!(authenticate(&raw, wrong, "0.1.0", &key).is_err());
    }
    assert!(signed(&format!("{raw}{}", " ".repeat(MAX_MANIFEST_BYTES)), "0.1.0").is_err());
}

#[test]
fn release_versions_follow_the_six_mods_tag_contract() {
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
        ("/packages/2/file", json!("../six-coop-win64.zip")),
        ("/packages/4/file", json!("six-core-win64.zip")),
        ("/packages/2/sha256", json!("ab")),
        ("/packages/3/sha256", json!("A".repeat(64))),
        ("/packages/7/bytes", json!(0)),
        ("/packages/7/bytes", json!(MAX_PACKAGE_BYTES + 1)),
        ("/packages/7/bytes", json!(-1)),
        ("/launcher/package/file", json!("other.zip")),
        ("/launcher/manifest/bytes", json!(MAX_MANIFEST_BYTES + 1)),
        (
            "/launcher/manifest",
            json!(["vodka-mod.json", 123, "d".repeat(64)]),
        ),
        (
            "/packages/0",
            json!(["core", [], "six-core-win64.zip", 100, "d".repeat(64)]),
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
