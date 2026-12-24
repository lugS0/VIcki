//! Read-only validation of the VIckiMOD SDK v1 interior catalog before installation.

use std::{collections::HashSet, fmt};

use anyhow::{Result, anyhow, ensure};
use serde::{
    Deserialize, Deserializer,
    de::{Error, MapAccess, Visitor, value::MapAccessDeserializer},
};

pub(crate) const MAX_BYTES: usize = 32 * 1024 * 1024;

pub(crate) fn validate(bytes: &[u8]) -> Result<usize> {
    ensure!(
        !bytes.is_empty() && bytes.len() <= MAX_BYTES,
        "The interior catalog must be nonempty and at most 32 MiB."
    );
    // The SDK reads the entire file as UTF-8, including any ignored metadata.
    let json =
        std::str::from_utf8(bytes).map_err(|_| anyhow!("The interior catalog must be UTF-8."))?;
    // Never include serde's input excerpts (including user-edited strings) in errors.
    let Object(catalog) = serde_json::from_str::<Object<Catalog>>(json).map_err(|e| {
        anyhow!(
            "Invalid interior catalog at line {}, column {}.",
            e.line(),
            e.column()
        )
    })?;
    ensure!(
        catalog.schema_version == 1,
        "Unsupported interior catalog schema."
    );
    ensure!(
        catalog.game_build == env!("VICKI_GAME_VERSION"),
        "Interior catalog is for a different game build."
    );
    ensure!(
        !catalog.interiors.is_empty(),
        "The interior catalog contains no placements."
    );
    let mut ids = HashSet::with_capacity(catalog.interiors.len());
    for Object(profile) in catalog.interiors {
        ensure!(
            ids.insert(profile.placement_id),
            "Duplicate interior placement ID."
        );
    }
    Ok(ids.len())
}

// Derived struct deserializers reject duplicate fields, but would also accept
// arrays of positional values. Require JSON objects throughout the schema.
struct Object<T>(T);

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Object<T> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct Fields<T>(std::marker::PhantomData<T>);
        impl<'de, T: Deserialize<'de>> Visitor<'de> for Fields<T> {
            type Value = Object<T>;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a catalog object")
            }
            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
                T::deserialize(MapAccessDeserializer::new(map)).map(Object)
            }
        }
        d.deserialize_map(Fields(std::marker::PhantomData))
    }
}

// A finite JSON number can still overflow when converted to an SDK float.
struct Scalar;

impl<'de> Deserialize<'de> for Scalar {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        if f32::deserialize(d)?.is_finite() {
            Ok(Self)
        } else {
            Err(D::Error::custom("invalid coordinate"))
        }
    }
}

macro_rules! choices {
    ($name:ident: $($value:literal)|+) => {
        struct $name;
        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                match String::deserialize(d)?.as_str() {
                    $($value)|+ => Ok(Self),
                    _ => Err(D::Error::custom("invalid catalog enum")),
                }
            }
        }
    };
}

choices!(Category: "native_business" | "public_commercial" | "private_residence" |
    "high_security_bank" | "gang_compound" | "illegal_shop_front" | "keypad_garage" |
    "penthouse_high_rise" | "industrial_warehouse" | "unknown_unlisted");
choices!(Priority: "physical_stairs_or_balcony" | "native_moving_cab" | "synthetic_fallback");
choices!(Interaction: "sit" | "sleep_bed" | "wardrobe_mirror" | "radio_toggle");
choices!(Loot: "loose_cash" | "ammo" | "medical_snack" | "drug_brick" | "jewelry" | "safe");
choices!(Role: "clerk" | "patron" | "resident" | "janitor" | "armed_guard" | "gang_member");

#[derive(Deserialize)]
struct Catalog {
    schema_version: u32,
    game_build: String,
    interiors: Vec<Object<Profile>>,
}

// Mirror vickimod-sdk's catalog.rs and math.rs. Only placement_id is consumed
// after parsing. Preserve optional fields and allow additional metadata.
#[allow(dead_code)]
#[derive(Deserialize)]
struct Profile {
    placement_id: u32,
    archetype_hash: u32,
    display_name: String,
    is_unlisted_mlo: bool,
    category: Category,
    transform: Object<Transform>,
    world_aabb: Object<Aabb>,
    entry_pos: Option<Object<Vec3>>,
    #[serde(default)]
    is_fence_or_pawn: bool,
    open_hour: u8,
    close_hour: u8,
    preserve_native_keypad: bool,
    has_commercial_alarm: bool,
    has_balcony_or_roof_entry: bool,
    elevator_priority: Priority,
    #[serde(default)]
    elevator_stops: Vec<Object<Stop>>,
    #[serde(default)]
    entity_sets: Vec<u32>,
    #[serde(default)]
    conflicting_entity_sets: Vec<u32>,
    #[serde(default)]
    rooms: Vec<Object<Room>>,
    #[serde(default)]
    prop_anchors: Vec<Object<Anchor>>,
    #[serde(default)]
    loot_spawns: Vec<Object<Spawn>>,
    #[serde(default)]
    npc_schedules: Vec<Object<Schedule>>,
}

#[allow(dead_code)]
#[derive(Deserialize)]
struct Transform {
    pos: Object<Vec3>,
    rot: Object<Quat>,
    scale_xy: Scalar,
    scale_z: Scalar,
}

#[allow(dead_code)]
#[derive(Deserialize)]
struct Vec3 {
    x: Scalar,
    y: Scalar,
    z: Scalar,
}

#[allow(dead_code)]
#[derive(Deserialize)]
struct Quat {
    x: Scalar,
    y: Scalar,
    z: Scalar,
    w: Scalar,
}

#[allow(dead_code)]
#[derive(Deserialize)]
struct Aabb {
    min: Object<Vec3>,
    max: Object<Vec3>,
}

#[allow(dead_code)]
#[derive(Deserialize)]
struct Room {
    name_hash: u32,
    room_key_hash: u32,
    local_aabb: Object<Aabb>,
    restricted: bool,
}

#[allow(dead_code)]
#[derive(Deserialize)]
struct Stop {
    floor_label: String,
    target_placement_id: u32,
    arrival_pos: Object<Vec3>,
}

#[allow(dead_code)]
#[derive(Deserialize)]
struct Anchor {
    kind: Interaction,
    prop_hash: u32,
    pos: Object<Vec3>,
    heading_deg: Scalar,
}

#[allow(dead_code)]
#[derive(Deserialize)]
struct Spawn {
    slot_index: u8,
    kind: Loot,
    prop_hash: u32,
    pos: Object<Vec3>,
    base_value: u32,
}

#[allow(dead_code)]
#[derive(Deserialize)]
struct Schedule {
    role: Role,
    ped_model_hash: u32,
    start_hour: u8,
    end_hour: u8,
    spawn_pos: Object<Vec3>,
    scenario_hash: u32,
}

#[cfg(test)]
pub(in crate::mod_install) mod tests;
