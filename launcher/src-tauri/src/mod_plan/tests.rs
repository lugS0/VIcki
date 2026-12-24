use super::*;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::io::{Cursor, Write};

const VEHICLES: &str = include_str!("../../../../docs/examples/vickimod-vehicles/vicki-mod.json");
const WINDOWS: &str = "windows-x86_64";
const LINUX: &str = "linux-x86_64";
const GAME: &str = "1.0.2.1";
const LOGOS: &str = "vehicles/real-car-logos";
const NAMES: &str = "vehicles/real-car-logos/names";
const VICKIMOD: &str = include_str!("../../../../docs/examples/vickimod/vicki-mod.json");
const EXISTING: &str = "interiors/catalog/existing";

#[test]
fn catalog_generation_and_reuse_need_no_external_inputs_on_either_host() -> Result<()> {
    let resolve_for = |host, choices: &[&str]| {
        resolve(
            inspect(VICKIMOD)?,
            &choices.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
            host,
            GAME,
        )
    };
    let windows = resolve_for(WINDOWS, &["interiors"])?;
    assert!(
        windows.includes("core") && windows.includes("interiors") && !windows.includes("vehicles")
    );
    assert_eq!(windows.destinations().len(), 12);
    assert!(
        windows
            .destinations()
            .iter()
            .any(|p| p == "mods/vickimod/catalog/generated/interiors_catalog.json")
    );
    let doc: Value = serde_json::from_str(VICKIMOD)?;
    let tool = &doc["components"][2]["features"][0]["prepare"][0];
    for (host, name, pin) in [
        (WINDOWS, "tools/vickimod-catalog.exe", "sha256"),
        ("linux-x86_64", "tools/vickimod-catalog", "linuxSha256"),
    ] {
        let scan = resolve_for(host, &["interiors"])?;
        assert!(scan.requires_tool_approval);
        assert_eq!(
            scan.catalog_generator(),
            Some((name, tool[pin].as_str().unwrap()))
        );
        assert!(scan.downloads.is_empty());
        assert_eq!(scan.download_bytes, 0);
        assert!(scan.tools().next().is_none());
        let reuse = resolve_for(host, &[EXISTING])?;
        assert_eq!(reuse.destinations(), windows.destinations());
        assert_eq!(reuse.download_bytes, 0);
        assert!(!reuse.requires_tool_approval);
        assert!(reuse.downloads.is_empty() && reuse.catalog_generator().is_none());
        assert!(resolve_for(host, &["interiors/catalog/missing"]).is_err());
    }
    assert!(resolve_for("linux-aarch64", &["interiors"]).is_err());
    assert!(resolve_for("linux-aarch64", &[EXISTING]).is_ok());
    let both = resolve_for(WINDOWS, &["interiors", NAMES])?;
    assert!(both.catalog_generator().is_some());
    assert_eq!(both.tools().count(), 1);
    assert_eq!(both.downloads.len(), 2);
    assert_eq!(both.download_bytes, 318855680);
    let reuse = resolve_for(WINDOWS, &[EXISTING, LOGOS])?;
    assert!(reuse.catalog_generator().is_none());
    assert_eq!(reuse.downloads.len(), 1);
    assert!(reuse.requires_tool_approval);
    let linux = resolve_for(LINUX, &[EXISTING, LOGOS])?;
    assert!(linux.catalog_generator().is_none() && linux.tools_supported());
    assert_eq!(linux.download_bytes, reuse.download_bytes);
    assert_eq!(linux.tools().next().unwrap().0, "tools/vickimod-logos");
    Ok(())
}

#[test]
fn catalog_requires_fixed_output_and_checks_both_packaged_files() -> Result<()> {
    let mut doc: Value = serde_json::from_str(VICKIMOD)?;
    let c = doc["components"][2].clone();
    doc["components"] = json!([c]);
    doc["components"][0]["requires"] = json!([]);
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for name in [
        "optional/vickimod_interiors.asi",
        "tools/vickimod-catalog.exe",
        "tools/vickimod-catalog",
    ] {
        zip.start_file(name, zip::write::SimpleFileOptions::default())?;
        zip.write_all(name.as_bytes())?;
    }
    let bytes = zip.finish()?.into_inner();
    let hash = |bytes: &[u8]| json!(format!("{:x}", Sha256::digest(bytes)));
    doc["package"]["sha256"] = hash(&bytes);
    let verify = |m: &Value| inspect(&m.to_string())?.verify_package(&bytes);
    for (field, file) in [
        ("sha256", "tools/vickimod-catalog.exe"),
        ("linuxSha256", "tools/vickimod-catalog"),
    ] {
        doc["components"][0]["features"][0]["prepare"][0][field] = hash(file.as_bytes());
    }
    verify(&doc)?;
    for field in ["sha256", "linuxSha256"] {
        let mut bad = doc.clone();
        bad["components"][0]["features"][0]["prepare"][0][field] = hash(b"wrong");
        assert!(verify(&bad).is_err());
    }
    let mut missing_inputs = doc.clone();
    missing_inputs["components"][0]["features"][0]
        .as_object_mut()
        .unwrap()
        .remove("inputs");
    verify(&missing_inputs)?;
    doc["components"][0]["features"][0]["inputs"] = json!([]);
    for (ptr, value) in [
        ("/prepare/0/path", json!("tools/other.exe")),
        ("/prepare/0/linuxPath", json!("tools/other")),
        ("/prepare/0/linuxSha256", json!("none")),
        (
            "/inputs",
            fixture()["components"][1]["features"][0]["inputs"].clone(),
        ),
        ("/install/files/0", json!("another.asi")),
        ("/install/to", json!("mods/elsewhere/")),
    ] {
        let mut changed = doc.clone();
        *changed["components"][0]["features"][0]
            .pointer_mut(ptr)
            .unwrap() = value;
        assert!(inspect(&changed.to_string()).is_err(), "{ptr}");
    }
    Ok(())
}

fn fixture() -> Value {
    serde_json::from_str(VEHICLES).unwrap()
}

const IMPORTER: &str = "/components/1/features/0/prepare/0";

fn dual_fixture() -> Value {
    let mut doc = fixture();
    let tool = doc.pointer_mut(IMPORTER).unwrap();
    tool["linuxPath"] = json!("tools/vickimod-logos");
    tool["linuxSha256"] = json!("a".repeat(64));
    doc
}

#[test]
fn package_tool_plan_selects_only_the_host_binary() -> Result<()> {
    let doc = dual_fixture();
    let source = doc.pointer(IMPORTER).unwrap();
    for (host, path, pin) in [
        (WINDOWS, "path", "sha256"),
        (LINUX, "linuxPath", "linuxSha256"),
    ] {
        let plan = resolve(inspect(&doc.to_string())?, &[NAMES.into()], host, GAME)?;
        assert!(plan.requires_tool_approval && plan.tools_supported());
        assert_eq!(plan.downloads.len(), 2);
        assert_eq!(
            plan.tools().collect::<Vec<_>>(),
            [(
                source[path].as_str().unwrap(),
                source[pin].as_str().unwrap()
            )]
        );
        let preview = serde_json::to_value(plan)?;
        let tool = preview["manifest"].pointer(IMPORTER).unwrap();
        assert_eq!(tool["platform"], host);
        assert_eq!(tool["path"], source[path]);
        assert_eq!(tool["sha256"], source[pin]);
        assert!(tool.get("linuxPath").is_none() && tool.get("linuxSha256").is_none());
    }
    assert!(
        resolve(
            inspect(&doc.to_string())?,
            &[LOGOS.into()],
            "linux-aarch64",
            GAME
        )
        .is_err()
    );

    let reuse = resolve_inner(inspect(VEHICLES)?, &[LOGOS.into()], LINUX, GAME, true)?;
    assert!(!reuse.tools_supported());
    assert!(resolve(inspect(VEHICLES)?, &["vehicles".into()], LINUX, GAME)?.tools_supported());
    let mut native = fixture();
    let tool = native.pointer_mut(IMPORTER).unwrap();
    tool["platform"] = json!(LINUX);
    tool["path"] = json!("tools/vickimod-logos");
    assert!(
        resolve(inspect(&native.to_string())?, &[LOGOS.into()], LINUX, GAME)?.tools_supported()
    );
    assert!(preview(&native.to_string(), &[LOGOS]).is_err());
    Ok(())
}

#[test]
fn both_platforms_are_validated_even_for_unselected_features() {
    for field in ["linuxPath", "linuxSha256"] {
        let mut doc = dual_fixture();
        doc.pointer_mut(IMPORTER)
            .unwrap()
            .as_object_mut()
            .unwrap()
            .remove(field);
        assert!(inspect(&doc.to_string()).is_err());
    }
    for (field, value) in [
        ("linuxPath", json!("tools/../outside")),
        ("linuxPath", json!("tools/vickimod-logos.exe")),
        ("linuxPath", json!("tools/VICKIMOD-LOGOS.exe/bin")),
        ("linuxPath", json!("other/bin")),
        ("linuxSha256", json!("A".repeat(64))),
        ("linuxSha256", json!("bad")),
    ] {
        let mut doc = dual_fixture();
        doc.pointer_mut(IMPORTER).unwrap()[field] = value;
        assert!(preview(&doc.to_string(), &["core"]).is_err(), "{field}");
    }
    let mut doc = dual_fixture();
    let tool = doc.pointer_mut(IMPORTER).unwrap();
    tool["linuxPath"] = Value::Null;
    tool["linuxSha256"] = Value::Null;
    assert!(inspect(&doc.to_string()).is_err());
    let mut doc = dual_fixture();
    let tool = doc.pointer_mut(IMPORTER).unwrap();
    tool["platform"] = json!(LINUX);
    tool["path"] = json!("tools/another");
    assert!(inspect(&doc.to_string()).is_err());

    let mut all: Value = serde_json::from_str(VICKIMOD).unwrap();
    all.pointer_mut(IMPORTER).unwrap()["linuxPath"] = json!("tools/vickimod-catalog");
    assert!(inspect(&all.to_string()).is_err());
}

#[test]
fn signed_rebuild_can_change_both_pins_but_not_the_tool_set() -> Result<()> {
    let reference = || inspect(&dual_fixture().to_string());
    let mut updated = dual_fixture();
    let tool = updated.pointer_mut(IMPORTER).unwrap();
    tool["sha256"] = json!("b".repeat(64));
    tool["linuxSha256"] = json!("c".repeat(64));
    let rebuilt = inspect(&updated.to_string())?;
    assert!(rebuilt.matches_recipe(reference()?, true)?);
    assert!(!rebuilt.matches_recipe(reference()?, false)?);
    assert!(!rebuilt.matches_recipe(inspect(VEHICLES)?, true)?);
    assert!(!inspect(VEHICLES)?.matches_recipe(reference()?, true)?);
    updated.pointer_mut(IMPORTER).unwrap()["linuxPath"] = json!("tools/other");
    assert!(!inspect(&updated.to_string())?.matches_recipe(reference()?, true)?);
    Ok(())
}

fn preview(text: &str, choices: &[&str]) -> Result<Value> {
    let items = choices.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    Ok(serde_json::to_value(resolve(
        inspect(text)?,
        &items,
        WINDOWS,
        GAME,
    )?)?)
}

fn change(pointer: &str, value: Value) -> String {
    let mut m = fixture();
    *m.pointer_mut(pointer).unwrap() = value;
    m.to_string()
}

#[test]
fn vehicles_only_adds_core_without_any_tool_or_download() {
    let p = preview(VEHICLES, &["vehicles"]).unwrap();
    assert_eq!(p["downloadBytes"], 0);
    assert_eq!(p["downloads"], json!([]));
    assert_eq!(p["estimatedOutputBytes"], 0);
    assert_eq!(p["requiresToolApproval"], false);
    let components = &p["manifest"]["components"];
    assert_eq!(components[0]["id"], "core");
    assert_eq!(components[1]["id"], "vehicles");
    assert_eq!(components[1]["install"][0]["to"], "mods/vickimod_vehicles.asi");
    assert_eq!(components[1]["features"], json!([]));
    assert_eq!(
        preview(VEHICLES, &["core"]).unwrap()["manifest"]["components"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn optional_inputs_are_removed_from_the_plan_and_the_argument_list() {
    let p = preview(VEHICLES, &[LOGOS]).unwrap();
    assert_eq!(p["downloadBytes"], 318848170);
    assert_eq!(p["estimatedOutputBytes"], 3309232301_u64);
    assert_eq!(p["requiresToolApproval"], true);
    let f = &p["manifest"]["components"][1]["features"][0];
    assert_eq!(f["inputs"].as_array().unwrap().len(), 1);
    assert_eq!(
        f["prepare"][0]["args"],
        json!([
            {"literal":"--offline"}, {"input":"logos","omitIfAbsent":false},
            {"path":"gameDir"}, {"path":"newOutputDir"}
        ])
    );
    assert_eq!(f["prepare"][1]["to"], "real-car-logos-credits.txt");
    let full = preview(VEHICLES, &[NAMES]).unwrap();
    assert_eq!(
        full,
        preview(VEHICLES, &["core", "vehicles", LOGOS, NAMES]).unwrap()
    );
    assert_eq!(full["downloadBytes"], 318855680);
    assert_eq!(full["downloads"].as_array().unwrap().len(), 2);
    let feature = &full["manifest"]["components"][1]["features"][0];
    assert_eq!(feature["inputs"][1]["id"], "names");
    assert_eq!(feature["prepare"][0]["args"][4]["input"], "names");
    assert_eq!(feature["dataFormat"], 1);
    assert_eq!(feature["dataVersion"], "1.7.0");
    let needs_models = |f: &Value| {
        f["install"]["required"]
            .as_array()
            .unwrap()
            .iter()
            .any(|file| file == "vehicle-assets/models.json")
    };
    assert!(!needs_models(f));
    assert!(needs_models(feature));
}

#[test]
fn copy_only_features_must_produce_every_declared_output() {
    let mut m = fixture();
    let f = &mut m["components"][1]["features"][0];
    f["prepare"].as_array_mut().unwrap().remove(0);
    f["inputs"].as_array_mut().unwrap().pop();
    assert!(inspect(&m.to_string()).is_err());
    m["components"][1]["features"][0]["install"] = json!({
        "to":"mods/vickimod/", "files":["real-car-logos-credits.txt"]
    });
    assert_eq!(
        preview(&m.to_string(), &[LOGOS]).unwrap()["requiresToolApproval"],
        false
    );
}

#[test]
fn only_selected_tools_must_match_the_host_and_the_game_must_match() {
    let linux = |choice: &str| {
        resolve(
            inspect(VEHICLES).unwrap(),
            &[choice.into()],
            "linux-x86_64",
            GAME,
        )
    };
    assert!(linux("vehicles").is_ok());
    assert!(linux(LOGOS).is_err());
    assert!(
        resolve(
            inspect(VEHICLES).unwrap(),
            &["vehicles".into()],
            WINDOWS,
            "1.0.0.0"
        )
        .is_err()
    );
    let required = change("/components/1/features/0/optional", json!(false));
    assert_eq!(
        preview(&required, &["vehicles"]).unwrap()["downloadBytes"],
        318848170
    );
    assert_eq!(preview(&required, &["core"]).unwrap()["downloadBytes"], 0);
}

#[test]
fn rejects_unknown_duplicate_or_empty_selections() {
    for items in [
        &[][..],
        &[""],
        &["core", "core"],
        &["other"],
        &["vehicles/"],
        &["vehicles/unknown"],
        &["core/real-car-logos"],
        &["vehicles/real-car-logos/bad"],
        &["vehicles/real-car-logos/names/extra"],
    ] {
        assert!(preview(VEHICLES, items).is_err(), "{items:?}");
    }
}

#[test]
fn dependencies_are_transitive_deduplicated_and_stably_ordered() {
    let component = |id: &str, requires: &[&str]| {
        json!({
            "id":id, "name":id, "requires":requires,
            "install":[{"from":format!("{id}.asi"),"to":format!("mods/{id}.asi")}]
        })
    };
    let doc = change(
        "/components",
        json!([
            component("top", &["b", "a"]),
            component("a", &["base"]),
            component("b", &["base"]),
            component("base", &[]),
            component("unrelated", &[])
        ]),
    );
    let p = preview(&doc, &["top", "base"]).unwrap();
    let ids: Vec<_> = p["manifest"]["components"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| &c["id"])
        .collect();
    assert_eq!(ids, ["base", "a", "b", "top"]);
}

#[test]
fn validates_the_whole_graph_including_unselected_components() {
    for deps in [
        json!(["missing"]),
        json!(["vehicles"]),
        json!(["core", "core"]),
    ] {
        assert!(preview(&change("/components/1/requires", deps), &["core"]).is_err());
    }
    let mut m = fixture();
    m["components"][0]["requires"] = json!(["vehicles"]);
    assert!(
        inspect(&m.to_string())
            .err()
            .unwrap()
            .to_string()
            .contains("cycle")
    );
    assert!(inspect(&change("/components/1/id", json!("core"))).is_err());
}

#[test]
fn same_input_digest_counts_once_across_features() {
    let mut m = fixture();
    let mut f = m["components"][1]["features"][0].clone();
    f["id"] = json!("extra");
    f["install"]["to"] = json!("mods/extra/");
    m["components"][1]["features"]
        .as_array_mut()
        .unwrap()
        .push(f);
    let p = preview(&m.to_string(), &[LOGOS, "vehicles/extra"]).unwrap();
    assert_eq!(p["downloadBytes"], 318848170);
    assert_eq!(p["estimatedOutputBytes"], 6618464602_u64);
    assert_eq!(p["downloads"].as_array().unwrap().len(), 1);
    let mut bad_size = m.clone();
    bad_size["components"][1]["features"][1]["inputs"][0]["bytes"] = json!(1);
    assert!(inspect(&bad_size.to_string()).is_err());
    m["components"][1]["features"][1]["inputs"][0]["sha256"] = json!("a".repeat(64));
    assert!(inspect(&m.to_string()).is_err());
}

#[test]
fn strict_versioned_json_and_bounded_sizes() {
    assert!(inspect(&change("/package", json!(["example.zip", "a".repeat(64)]))).is_err());
    assert!(
        inspect(&change(
            "/components/1/install/0",
            json!(["x.asi", "mods/x.asi"])
        ))
        .is_err()
    );
    assert!(
        inspect(&change(
            "/components/1/features/0/inputs/1/requiredOutputs",
            json!(["../outside"])
        ))
        .is_err()
    );
    assert!(inspect(&" ".repeat(MAX_MANIFEST_BYTES + 1)).is_err());
    assert!(
        inspect(&VEHICLES.replacen("\"schema\": 1", "\"schema\": 1, \"schema\": 1", 1)).is_err()
    );
    let mut extra = fixture();
    extra["components"][0]["script"] = json!("run");
    assert!(inspect(&extra.to_string()).is_err());
    for (pointer, value) in [
        ("/schema", json!(2)),
        ("/version", json!("latest")),
        ("/gameBuild", json!("1")),
        ("/package/sha256", json!("x".repeat(64))),
        ("/package/file", json!("../file.zip")),
        ("/components/1/features/0/dataFormat", json!(0)),
        ("/components/1/features/0/inputs/1/id", json!("logos")),
        ("/components/1/features/0/inputs/1/bytes", json!(0)),
        ("/components/1/features/0/inputs/1/bytes", json!(u64::MAX)),
        (
            "/components/1/features/0/estimatedOutputBytes",
            json!(9007199254740991_u64),
        ),
    ] {
        assert!(inspect(&change(pointer, value)).is_err(), "{pointer}");
    }
}

#[test]
fn rejects_unusable_sources_tools_or_ambiguous_arguments() {
    for url in [
        "file:///cache.zip",
        "http://example.org/file",
        "https://127.0.0.1/file",
        "https://localhost./file",
        "https://foo.localhost./file",
        "https://bad..domain/file",
        "https://user@example.org/file",
        "https://example.org/file#suffix",
        "https://example.org:9000/file",
    ] {
        assert!(
            inspect(&change("/components/1/features/0/inputs/0/url", json!(url))).is_err(),
            "{url}"
        );
    }
    for (field, value) in [
        ("0/type", json!("shell")),
        ("0/path", json!("scripts/setup.cmd")),
        ("0/sha256", json!("bad")),
        ("0/args/0", json!({"literal":"--offline && run"})),
        ("0/args/0", json!({"input":"logos","literal":"--extra"})),
        ("0/args/1", json!({"input":"other"})),
        ("0/args/2", json!({"path":"systemDir"})),
        ("0/args/3", json!({"path":"gameDir"})),
        ("0/args/4", json!({"input":"names"})),
        ("1/input", json!("names")),
        ("1/member", json!("../credits")),
        ("1/to", json!("other.txt")),
    ] {
        let doc = change(&format!("/components/1/features/0/prepare/{field}"), value);
        assert!(inspect(&doc).is_err(), "{field}");
    }
}

#[test]
fn rejects_unsafe_or_overlapping_destinations_on_every_host() {
    for to in [
        "x.asi",
        "/mods/x.asi",
        "mods/../a",
        "mods/dir\\x",
        "mods//file",
        "mods/C:/dll",
        "mods/COM1.ini",
        "mods/a. ",
        "mods/a:stream",
        "mods/VICKIMOD_CORE.dll",
        "mods/vickimod_core.dll/a",
        "mods/VICKIMOD",
        "mods/vickimod/VEHICLE-assets/x",
    ] {
        assert!(
            inspect(&change("/components/1/install/0/to", json!(to))).is_err(),
            "{to}"
        );
    }
    for (field, value) in [
        ("required/0", "outside.json"),
        ("cache/0", "vehicle-assets/"),
        ("cache/0", "vehicle-assets/tables.json/"),
        ("directories/0", "../"),
        ("to", "mods/"),
    ] {
        let doc = change(
            &format!("/components/1/features/0/install/{field}"),
            json!(value),
        );
        assert!(inspect(&doc).is_err(), "{field}");
    }
}

#[test]
fn preflight_requires_both_pinned_importers_regardless_of_host() -> Result<()> {
    let mut doc = dual_fixture();
    doc["components"][0]["install"] = json!([{"from":"mods/core.dll","to":"mods/core.dll"}]);
    let hash = |bytes: &[u8]| json!(format!("{:x}", Sha256::digest(bytes)));
    let windows = "tools/vickimod-logos.exe";
    let linux = "tools/vickimod-logos";
    let tool = doc.pointer_mut(IMPORTER).unwrap();
    tool["sha256"] = hash(windows.as_bytes());
    tool["linuxSha256"] = hash(linux.as_bytes());
    for missing in [Some(windows), Some(linux), None] {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for name in ["mods/core.dll", "optional/vickimod_vehicles.asi", windows, linux] {
            if Some(name) != missing {
                zip.start_file(name, zip::write::SimpleFileOptions::default())?;
                zip.write_all(name.as_bytes())?;
            }
        }
        let bytes = zip.finish()?.into_inner();
        doc["package"]["sha256"] = hash(&bytes);
        let verify = |doc: &Value| inspect(&doc.to_string())?.verify_package(&bytes);
        if let Some(path) = missing {
            assert!(verify(&doc).unwrap_err().to_string().contains(path));
        } else {
            verify(&doc)?;
            for (field, path) in [("sha256", windows), ("linuxSha256", linux)] {
                let mut bad = doc.clone();
                bad.pointer_mut(IMPORTER).unwrap()[field] = hash(b"wrong");
                assert!(verify(&bad).unwrap_err().to_string().contains(path));
            }
        }
    }
    Ok(())
}

#[test]
fn preflight_checks_archive_digest_declared_members_and_tool_bytes() {
    let mut fixture = fixture();
    let mut archive = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for name in [
        "mods/core.dll",
        "optional/vickimod_vehicles.asi",
        "tools/vickimod-logos.exe",
    ] {
        archive
            .start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        archive.write_all(b"fixture").unwrap();
    }
    let bytes = archive.finish().unwrap().into_inner();
    fixture["package"]["sha256"] = json!(format!("{:x}", Sha256::digest(&bytes)));
    fixture["components"][0]["install"] = json!([{"from":"mods/core.dll","to":"mods/core.dll"}]);
    let verify = |m: &Value| inspect(&m.to_string()).unwrap().verify_package(&bytes);
    assert!(
        verify(&fixture)
            .unwrap_err()
            .to_string()
            .contains("Tool SHA-256")
    );
    fixture["components"][1]["features"][0]["prepare"][0]["sha256"] =
        json!(format!("{:x}", Sha256::digest(b"fixture")));
    verify(&fixture).unwrap();
    assert!(
        inspect(&fixture.to_string())
            .unwrap()
            .verify_package(b"changed")
            .is_err()
    );
    fixture["components"][0]["install"][0]["from"] = json!("missing.dll");
    assert!(verify(&fixture).is_err());
}
