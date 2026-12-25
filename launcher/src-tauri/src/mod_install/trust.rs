use crate::mod_dependencies::read_selected;
use larp_launcher::mod_plan::{self, Manifest, publisher, publisher::VICKIMOD_KEY as PUBLISHER};
use serde::{Deserialize, Serialize};
use std::path::Path;

pub(super) const REFERENCE: &str =
    include_str!("../../../../docs/examples/vickimod-vehicles/vicki-mod.json");
pub(super) const VICKIMOD: &str = include_str!("../../../../docs/examples/vickimod/vicki-mod.json");
pub(super) const VICKIMOD_WINDOWS_LOGOS: &str =
    include_str!("../../../../docs/examples/vickimod/vicki-mod-windows-logos.json");

// Only publisher-signed rebuilds may change the tools to import 1.9.
// Never pair the example's 1.7 executable hashes with new unsigned inputs.
pub(super) fn logos_19() -> anyhow::Result<String> {
    let mut recipe: serde_json::Value = serde_json::from_str(VICKIMOD)?;
    let logos = &mut recipe["components"][1]["features"][0];
    logos["dataVersion"] = "1.9.0".into();
    logos["estimatedOutputBytes"] = 3_373_041_627_u64.into();
    let zip = &mut logos["inputs"][0];
    zip["version"] = "1.9".into();
    zip["url"] = "https://github.com/robin00795/gta6-real-car-logos/releases/download/v1.9/Vrais-Logos-Voitures-1.9.zip".into();
    zip["bytes"] = 328_522_826.into();
    zip["sha256"] = super::vehicles::ZIP_19.into();
    let names = &mut logos["inputs"][1];
    names["version"] = "1.9".into();
    names["url"] =
        "https://raw.githubusercontent.com/robin00795/gta6-real-car-logos/v1.9/docs/VEHICLES.md"
            .into();
    logos["prepare"][1]["member"] = super::vehicles::CREDITS_19.into();
    Ok(recipe.to_string())
}

const NAMESPACE: &str = "vicki-mod-v1";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Trust {
    Unverified,
    Pinned,
    Signed,
}

pub(crate) fn trust(path: &Path, raw: &str, manifest: &Manifest) -> Trust {
    classify(path, raw, manifest, PUBLISHER).unwrap_or(Trust::Unverified)
}

fn classify(path: &Path, raw: &str, manifest: &Manifest, publisher: &str) -> anyhow::Result<Trust> {
    let mut signature = path.as_os_str().to_owned();
    signature.push(".sig");
    let signature = Path::new(&signature);
    let signed = crate::mods::metadata(signature)?.is_some();
    if signed {
        let bytes = read_selected(signature, "sig", publisher::MAX_SIGNATURE_BYTES)?;
        if publisher::verify(publisher, NAMESPACE, raw.as_bytes(), &bytes).is_err() {
            return Ok(Trust::Unverified);
        }
    }
    if signed && manifest.matches_recipe(mod_plan::inspect(&logos_19()?)?, true)? {
        return Ok(Trust::Signed);
    }
    for recipe in [VICKIMOD, VICKIMOD_WINDOWS_LOGOS, REFERENCE] {
        if manifest.matches_recipe(mod_plan::inspect(recipe)?, signed)? {
            return Ok(if signed { Trust::Signed } else { Trust::Pinned });
        }
    }
    Ok(Trust::Unverified)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ssh_key::{HashAlg, LineEnding, PrivateKey, private::Ed25519Keypair};
    use std::fs;

    #[test]
    fn unsigned_packages_are_limited_to_the_entire_reference_recipe() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("vicki-mod.json");
        let check = |raw: &str| trust(&path, raw, &mod_plan::inspect(raw).unwrap());
        assert_eq!(check(REFERENCE), Trust::Pinned);
        assert_eq!(check(VICKIMOD), Trust::Pinned);
        assert_eq!(check(VICKIMOD_WINDOWS_LOGOS), Trust::Pinned);
        for component in [1, 2] {
            for pin in ["sha256", "linuxSha256"] {
                let mut doc: serde_json::Value = serde_json::from_str(VICKIMOD).unwrap();
                doc["components"][component]["features"][0]["prepare"][0][pin] =
                    "a".repeat(64).into();
                assert_eq!(check(&doc.to_string()), Trust::Unverified);
            }
        }
        let mut stripped: serde_json::Value = serde_json::from_str(VICKIMOD).unwrap();
        let tool = stripped["components"][1]["features"][0]["prepare"][0]
            .as_object_mut()
            .unwrap();
        tool.remove("linuxPath");
        tool.remove("linuxSha256");
        assert_eq!(check(&stripped.to_string()), Trust::Unverified);
        assert_eq!(check(&REFERENCE.replace("\n", "\r\n")), Trust::Pinned);
        for raw in [
            REFERENCE.replace("0.1.0\"", "0.1.1\""),
            REFERENCE.replace("b97d6d4d", "097d6d4d"),
            REFERENCE.replace("894c11c6", "094c11c6"),
            REFERENCE.replace("--offline", "--other"),
            REFERENCE.replace("mods/vickimod_core.dll", "mods/different.dll"),
        ] {
            assert_eq!(check(&raw), Trust::Unverified);
        }
        fs::write(dir.path().join("vicki-mod.json.sig"), "malformed").unwrap();
        assert_eq!(check(REFERENCE), Trust::Unverified);
    }

    #[test]
    fn only_the_pinned_publisher_can_authorize_rebuilds_in_the_mod_namespace() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("vicki-mod.json");
        let key = PrivateKey::from(Ed25519Keypair::from_seed(&[7; 32]));
        let publisher = key.public_key().to_openssh().unwrap();
        assert_ne!(publisher, PUBLISHER);
        let sign = |namespace, raw: &str| {
            let sig = key
                .sign(namespace, HashAlg::Sha512, raw.as_bytes())
                .unwrap();
            fs::write(
                dir.path().join("vicki-mod.json.sig"),
                sig.to_pem(LineEnding::LF).unwrap(),
            )
            .unwrap();
        };
        let raw = REFERENCE
            .replace("0.1.0\"", "0.1.1\"")
            .replace("b97d6d4d", "097d6d4d")
            .replace("894c11c6", "094c11c6");
        let check = |text: &str| {
            classify(&path, text, &mod_plan::inspect(text).unwrap(), &publisher).unwrap()
        };
        sign("git", &raw);
        assert_eq!(check(&raw), Trust::Unverified);
        sign(NAMESPACE, &raw);
        assert_eq!(check(&raw), Trust::Signed);
        assert_eq!(
            trust(&path, &raw, &mod_plan::inspect(&raw).unwrap()),
            Trust::Unverified
        );
        assert_eq!(check(&format!("{raw} ")), Trust::Unverified);
        let redirected = raw.replace("--offline", "--other");
        sign(NAMESPACE, &redirected);
        assert_eq!(check(&redirected), Trust::Unverified);
        let mut rebuilt: serde_json::Value = serde_json::from_str(VICKIMOD).unwrap();
        rebuilt["package"]["sha256"] = "1".repeat(64).into();
        rebuilt["components"][1]["features"][0]["prepare"][0]["sha256"] = "2".repeat(64).into();
        rebuilt["components"][1]["features"][0]["prepare"][0]["linuxSha256"] =
            "5".repeat(64).into();
        let tool = &mut rebuilt["components"][2]["features"][0]["prepare"][0];
        tool["sha256"] = "3".repeat(64).into();
        tool["linuxSha256"] = "4".repeat(64).into();
        let raw = rebuilt.to_string();
        sign(NAMESPACE, &raw);
        assert_eq!(check(&raw), Trust::Signed);
        let redirected = raw.replace("tools/vickimod-logos\"", "tools/other\"");
        sign(NAMESPACE, &redirected);
        assert_eq!(check(&redirected), Trust::Unverified);
        let changed = raw.replace("optional/vickimod_interiors.asi", "optional/other.asi");
        sign(NAMESPACE, &changed);
        assert_eq!(check(&changed), Trust::Unverified);
    }

    #[test]
    fn logos_19_requires_a_signed_combined_recipe_and_matching_pins() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("vicki-mod.json");
        let key = PrivateKey::from(Ed25519Keypair::from_seed(&[7; 32]));
        let publisher = key.public_key().to_openssh().unwrap();
        let check = |text: &str| {
            classify(&path, text, &mod_plan::inspect(text).unwrap(), &publisher).unwrap()
        };
        let sign = |raw: &str| {
            let sig = key
                .sign(NAMESPACE, HashAlg::Sha512, raw.as_bytes())
                .unwrap();
            fs::write(
                dir.path().join("vicki-mod.json.sig"),
                sig.to_pem(LineEnding::LF).unwrap(),
            )
            .unwrap();
        };
        let updated = logos_19().unwrap();
        let recipe = mod_plan::inspect(&updated).unwrap();
        assert_eq!(check(&updated), Trust::Unverified);
        assert!(super::super::current_recipe(&recipe).unwrap());
        let plan = mod_plan::plan(&updated, &["vehicles/real-car-logos/names".into()]).unwrap();
        assert_eq!(
            plan.downloads.iter().map(|d| d.bytes).sum::<u64>(),
            328_530_336
        );
        sign(&updated);
        assert_eq!(check(&updated), Trust::Signed);
        for mixed in [
            updated.replace("1.9.0", "1.7.0"),
            updated.replace("1.9/CREDITS", "1.7/CREDITS"),
            updated.replace("c7db05d9", "07db05d9"),
        ] {
            sign(&mixed);
            assert_eq!(check(&mixed), Trust::Unverified);
        }
    }
}
