use super::*;
use serde_json::{Value, json};

pub(in crate::mod_install) fn catalog() -> Value {
    let pos = json!({"x":1.0,"y":-2,"z":3});
    json!({
        "schema_version": 1, "game_build": env!("VICKI_GAME_VERSION"),
        "interiors": [{
            "placement_id": 1, "archetype_hash": u32::MAX, "is_unlisted_mlo": true,
            "category": "unknown_unlisted", "display_name": "",
            "transform": {"pos":pos,"rot":{"x":0,"y":0,"z":0,"w":1},"scale_xy":1,"scale_z":1},
            "world_aabb":{"min":pos,"max":pos},
            "open_hour": 0, "close_hour": 24, "preserve_native_keypad": false,
            "has_commercial_alarm": false, "has_balcony_or_roof_entry": false,
            "elevator_priority": "physical_stairs_or_balcony"
        }]
    })
}

fn check(value: &Value) -> Result<usize> {
    validate(&serde_json::to_vec(value).unwrap())
}

#[test]
fn accepts_sdk_defaults_custom_names_and_shared_archetypes() {
    let mut value = catalog();
    assert_eq!(check(&value).unwrap(), 1);
    let mut second = value["interiors"][0].clone();
    second["placement_id"] = json!(2);
    second["display_name"] = json!("Custom name");
    second["category"] = json!("penthouse_high_rise");
    second["entry_pos"] = Value::Null;
    second["editor_notes"] = json!("additional metadata");
    second["rooms"] = json!([{
        "name_hash": 0, "room_key_hash": 8, "restricted": true,
        "local_aabb": {"min":{"x":5,"y":0,"z":0}, "max":{"x":1,"y":0,"z":0}}
    }]);
    value["interiors"].as_array_mut().unwrap().push(second);
    assert_eq!(check(&value).unwrap(), 2);
}

#[test]
fn rejects_duplicate_placements_and_duplicate_fields() {
    let mut value = catalog();
    let first = value["interiors"][0].clone();
    value["interiors"].as_array_mut().unwrap().push(first);
    assert!(check(&value).is_err());
    let json = catalog().to_string();
    for key in ["schema_version", "placement_id", "scale_z", "w"] {
        let field = format!("\"{key}\":1");
        let duplicated = json.replacen(&field, &format!("{field},{field}"), 1);
        assert_ne!(json, duplicated);
        assert!(validate(duplicated.as_bytes()).is_err());
    }
}

#[test]
fn rejects_empty_oversized_incompatible_and_malformed_catalogs() {
    assert!(validate(&[]).is_err());
    let mut invalid = catalog();
    invalid["editor_notes"] = json!("~");
    let mut bytes = serde_json::to_vec(&invalid).unwrap();
    *bytes.iter_mut().find(|b| **b == b'~').unwrap() = 0xff;
    assert!(validate(&bytes).is_err());
    let mut oversized = catalog().to_string().into_bytes();
    oversized.resize(MAX_BYTES + 1, b' ');
    assert!(validate(&oversized).is_err());
    for (field, bad) in [
        ("schema_version", json!(2)),
        ("game_build", json!("other")),
        ("interiors", json!([])),
        ("interiors", json!([{}])),
    ] {
        let mut value = catalog();
        value[field] = bad;
        assert!(check(&value).is_err());
    }
}

#[test]
fn rejects_invalid_sdk_types_without_echoing_input() {
    for (field, bad) in [
        ("placement_id", json!(1u64 << 32)),
        ("is_fence_or_pawn", json!(0)),
        ("category", json!("private-input")),
        ("open_hour", json!(256)),
        ("entry_pos", json!([0, 0, 0])),
        ("entity_sets", json!([-1])),
        ("rooms", Value::Null),
        (
            "rooms",
            json!([{"name_hash":1, "room_key_hash":2,"restricted":false,"local_aabb":{}}]),
        ),
        ("loot_spawns", json!([{}])),
        ("npc_schedules", json!([{}])),
        ("elevator_stops", json!([{}])),
        ("prop_anchors", json!([{}])),
    ] {
        let mut value = catalog();
        value["interiors"][0][field] = bad;
        let error = check(&value).expect_err(field);
        assert!(!format!("{error:#}").contains("private-input"));
    }
    let mut value = catalog();
    value["interiors"][0]["transform"]["rot"]["w"] = json!(1e100);
    assert!(check(&value).is_err());
}

#[test]
#[ignore = "requires VICKIMOD_TEST_CATALOG pointing to a local prepared catalog"]
fn local_catalog() {
    let path = std::env::var_os("VICKIMOD_TEST_CATALOG").expect("Set VICKIMOD_TEST_CATALOG");
    let bytes = std::fs::read(path).expect("Read test catalog");
    let count = validate(&bytes).unwrap();
    println!("Validated {count} interior placements");
    assert!(count > 0);
}

#[test]
fn selecting_a_local_catalog_never_starts_a_scan_or_silently_reuses_changed_bytes() -> Result<()> {
    use crate::mod_install::{interiors::preview, trust::VICKIMOD};
    use larp_launcher::mod_plan::plan;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("interiors_catalog.json");
    let data = serde_json::to_vec(&catalog())?;
    std::fs::write(&path, &data)?;
    let selected = plan(VICKIMOD, &["interiors/catalog/existing".into()])?;
    assert!(preview(&selected, None).is_err());
    for selection in ["core", "interiors"] {
        let other = plan(VICKIMOD, &[selection.into()])?;
        assert!(preview(&other, Some(&path)).is_err());
    }
    let reviewed = preview(&selected, Some(&path))?.unwrap();
    assert_eq!(reviewed.placements, Some(1));
    assert!(reviewed.generator_digest().is_none());
    assert_eq!(reviewed.read_existing()?, data);
    let mut changed = catalog();
    changed["interiors"][0]["display_name"] = json!("edited");
    std::fs::write(&path, serde_json::to_vec(&changed)?)?;
    assert!(reviewed.read_existing().is_err());
    assert_ne!(reviewed, preview(&selected, Some(&path))?.unwrap());
    Ok(())
}
