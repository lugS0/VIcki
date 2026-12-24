use super::*;
use crate::mod_plan::{index::Package, inspect};

fn recipe() -> Manifest {
    inspect(include_str!(
        "../../../../../../docs/examples/vickimod/vicki-mod.json"
    ))
    .unwrap()
}

fn zip(id: &str, names: &[&str], corrupt: bool) -> Result<Vec<u8>> {
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    let mut sums = String::new();
    for &name in names {
        writer.start_file(name, SimpleFileOptions::default())?;
        writer.write_all(name.as_bytes())?;
        sums.push_str(&format!("{:x}  {name}\n", Sha256::digest(name.as_bytes())));
    }
    writer.start_file(format!("checksums/{id}.txt"), SimpleFileOptions::default())?;
    if corrupt {
        sums.push('\n');
    }
    writer.write_all(sums.as_bytes())?;
    Ok(writer.finish()?.into_inner())
}

fn plan(id: &str, data: &[u8]) -> DownloadPlan {
    let bytes = data.len() as u64;
    DownloadPlan {
        version: "0.1.0".into(),
        source: "a".repeat(40),
        game_build: env!("VICKI_GAME_VERSION").into(),
        downloads: vec![Package {
            id: id.into(),
            requires: vec!["core".into()],
            file: format!("vickimod-{id}-win64.zip"),
            bytes,
            sha256: format!("{:x}", Sha256::digest(data)),
        }],
        download_bytes: bytes,
    }
}

#[test]
fn only_install_members_reach_the_staging_archive() -> Result<()> {
    let data = zip(
        "coop",
        &[
            "licenses/vickimod-coop.txt",
            "optional/vickimod_coop.asi",
            "tools/vickimod_coop_server.exe",
        ],
        false,
    )?;
    let plan = plan("coop", &data);
    let recipe = recipe();
    let payload = plan.assemble(&recipe, |name, limit| {
        assert_eq!(name, "vickimod-coop-win64.zip");
        assert_eq!(limit, data.len());
        Ok(data.clone())
    })?;
    let output = ZipArchive::new(Cursor::new(payload))?;
    assert_eq!(
        output.file_names().collect::<Vec<_>>(),
        ["optional/vickimod_coop.asi"]
    );
    assert!(
        plan.assemble(&recipe, |_, _| Ok(data[1..].to_vec()))
            .is_err()
    );
    let mut altered = data;
    altered[0] ^= 1;
    assert!(plan.assemble(&recipe, |_, _| Ok(altered.clone())).is_err());
    Ok(())
}

#[test]
fn rejects_wrong_ownership_bad_inventories_and_mismatched_tool_pins() -> Result<()> {
    let recipe = recipe();
    for data in [
        zip(
            "gps",
            &["licenses/vickimod-gps.txt", "optional/vickimod_gps.asi"],
            true,
        )?,
        zip(
            "gps",
            &["licenses/vickimod-gps.txt", "optional/vickimod_story.asi"],
            false,
        )?,
        zip(
            "gps",
            &["../outside", "licenses/vickimod-gps.txt", "optional/vickimod_gps.asi"],
            false,
        )?,
    ] {
        assert!(
            plan("gps", &data)
                .assemble(&recipe, |_, _| Ok(data.clone()))
                .is_err()
        );
    }
    let data = zip(
        "vehicles",
        &[
            "licenses/vickimod-vehicles.txt",
            "optional/vickimod_vehicles.asi",
            "tools/vickimod-logos",
            "tools/vickimod-logos.exe",
        ],
        false,
    )?;
    let plan = plan("vehicles", &data);
    let mut raw = serde_json::to_value(recipe)?;
    let check = |doc: &serde_json::Value| {
        plan.assemble(&inspect(&doc.to_string()).unwrap(), |_, _| Ok(data.clone()))
    };
    for (key, path) in [
        ("linuxSha256", "tools/vickimod-logos"),
        ("sha256", "tools/vickimod-logos.exe"),
    ] {
        assert!(check(&raw).unwrap_err().to_string().contains(path));
        raw["components"][1]["features"][0]["prepare"][0][key] =
            format!("{:x}", Sha256::digest(path.as_bytes())).into();
    }
    check(&raw)?;
    Ok(())
}
