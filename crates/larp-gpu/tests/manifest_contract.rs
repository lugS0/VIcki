//! Zero-GPU warm-manifest switch contract test.
//! Verifies that all Tier 1 and Tier 2 runtime-only switches are registered in
//! `pipeline/manifest.rs::RUNTIME_ONLY` without duplicates, and that
//! shader/PSO-affecting switches are NOT listed as runtime-only.

use std::collections::HashSet;

fn parse_runtime_only(src: &str) -> Vec<String> {
    let start = src
        .find("const RUNTIME_ONLY: &[&str] = &[")
        .expect("RUNTIME_ONLY slice not found");
    let rest = &src[start..];
    let end = rest.find("];").expect("RUNTIME_ONLY closing bracket not found");
    let block = &rest[..end];
    let mut keys = Vec::new();
    for line in block.lines() {
        let trimmed = line.trim();
        if let Some(after_quote) = trimmed.strip_prefix('"')
            && let Some((key, _)) = after_quote.split_once('"')
        {
            keys.push(key.to_owned());
        }
    }
    keys
}

#[test]
fn runtime_only_has_no_duplicates_and_contains_all_tier_switches() {
    let manifest_src = include_str!("../src/pipeline/manifest.rs");
    let keys = parse_runtime_only(manifest_src);
    assert!(!keys.is_empty(), "RUNTIME_ONLY should not be empty");

    let mut seen = HashSet::new();
    let mut dupes = Vec::new();
    for key in &keys {
        if !seen.insert(key.as_str()) {
            dupes.push(key.as_str());
        }
    }
    assert!(dupes.is_empty(), "duplicate RUNTIME_ONLY entries: {dupes:?}");

    const EXPECTED_RUNTIME_ONLY: &[&str] = &[
        // Tier 1 + initial shortlist
        "LARP_IDLE_BACKOFF",
        "LARP_EMPTY_LIST_FAST",
        "LARP_RETIRE_HOLD",
        "LARP_CARD_WAIT_RESUME_S",
        "LARP_SWAPCHAIN_RETRY_MAX",
        "LARP_HIRES_SLEEP",
        "LARP_JOIN_WAKE",
        "LARP_WATER_DISTURBER_ORDER",
        "LARP_CHILD_GUARD",
        "LARP_RECSET_GUARD",
        // Tier 2
        "LARP_RT_PREBUILD_MEMO",
        "LARP_FAST_HEAP_TABLES",
        "LARP_PLANE_MAIN_HEAP",
        "LARP_RT_LIVE_CHUNKED",
        "LARP_CARD_HEAP_AHEAD",
        "LARP_TEX_KEEP_HOT",
        "LARP_KEPT_GHOSTS",
        "LARP_LARGE_PAGES",
        "LARP_GUEST_LARGE_PAGES",
        "LARP_GPU_SPAN",
        "LARP_FRAME_CSV",
        "LARP_FRAME_BREAKDOWN",
        // Tier 3
        "LARP_BIND_PLAN",
        "LARP_HAIR_TILE_SHADOWS",
        "LARP_GLASS_SCENE_FIX",
        "LARP_JOB_WORKER_IDLE_FIX",
        "LARP_CULL_AREA_F64",
        "LARP_PHONE_EXPOSURE_FIX",
        "LARP_TUPDATE_PATCHES",
        "LARP_SPIN_FIXES",
        "LARP_DEFER_LOADING_DRAW",
        "LARP_ENTITY_COMPONENT_GUARDS",
        "LARP_X3D_FIXES",
        "LARP_RT_LOCAL_SHADOWS_COMPOSITE",
        "LARP_FSR_FG_PROXY",
        "LARP_FSR_FG_PROXY_HUDLESS",
        "LARP_FSR_FG_PACING_TUNING",
        "LARP_FSR_HUDLESS",
        "LARP_PATCH_INSERTQ",
    ];
    for &key in EXPECTED_RUNTIME_ONLY {
        assert!(
            seen.contains(key),
            "expected runtime-only switch {key} missing from pipeline/manifest.rs::RUNTIME_ONLY"
        );
    }

    const MUST_NOT_BE_RUNTIME_ONLY: &[&str] = &[
        "LARP_D16_BIAS",
        "LARP_MIP_BIAS_SANITIZE",
        "LARP_INLINE_COMPUTE_BIND",
        "LARP_INLINE_GRAPHICS_BIND",
    ];
    for &key in MUST_NOT_BE_RUNTIME_ONLY {
        assert!(
            !seen.contains(key),
            "shader/PSO-affecting switch {key} must NOT be in RUNTIME_ONLY"
        );
    }
}
