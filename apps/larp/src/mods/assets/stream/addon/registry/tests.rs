use super::*;
use vodka_mod_api::native_assets::Emit;

fn row() -> AssetV1 {
    AssetV1::new("example", "example_prop", [1; 32], [2; 32]).unwrap()
}

#[test]
fn overflow_and_null_rows_poison_the_entire_offer() {
    let mut batch = Batch::default();
    let ctx = (&raw mut batch).cast();
    for _ in 0..MAX_PER_PROVIDER {
        assert!(unsafe { emit(ctx, &row()) });
    }
    assert!(!unsafe { emit(ctx, &row()) });
    assert!(batch.invalid);
    assert_eq!(batch.assets.len(), MAX_PER_PROVIDER);
    let mut batch = Batch::default();
    let ctx = (&raw mut batch).cast();
    assert!(!unsafe { emit(ctx, std::ptr::null()) });
    assert!(!unsafe { emit(ctx, &row()) });
    assert!(batch.invalid && batch.assets.is_empty());
}

#[test]
fn declined_or_malformed_batches_never_publish_models() {
    unsafe extern "system" fn decline(ctx: *mut c_void, emit: Emit) -> bool {
        let _ = unsafe { emit(ctx, &row()) };
        false
    }
    unsafe extern "system" fn malformed(ctx: *mut c_void, emit: Emit) -> bool {
        unsafe {
            emit(ctx, &row());
            emit(ctx, std::ptr::null());
        }
        true
    }
    for query in [decline as Query, malformed] {
        let mut catalog = Catalog::default();
        catalog.offer("example", Path::new("."), query);
        assert!(catalog.batches.is_empty());
        assert_eq!(catalog.status(row().model), REJECTED);
        assert_eq!(catalog.status(0), 0);
    }
}

#[test]
fn invalid_provider_or_relative_root_is_rejected() {
    for provider in ["", ".", "..", "a/b", "a\\b", "c:", "x.bin", "a.."] {
        assert!(folder(Path::new(r"C:\mods"), provider).is_none());
    }
    assert!(folder(Path::new("mods"), "example").is_none());
}

#[test]
#[ignore = "requires two locally generated, independently named test pairs in an isolated process"]
fn local_native_batch() {
    // Fixture list beside the provider directory, one line for each model
    // with the stem, full name, drawable SHA-256 and archetype SHA-256.
    let path = PathBuf::from(env::var_os("VODKA_TEST_NATIVE_MODELS").unwrap());
    let root = path.parent().unwrap();
    let data = std::fs::read_to_string(&path).unwrap();
    let provider = data.split_whitespace().next().unwrap();
    let assets = data
        .lines()
        .map(|line| {
            let parts: Vec<_> = line.split_whitespace().collect();
            assert_eq!(parts[0], provider);
            AssetV1::new(
                provider,
                parts[1],
                digest(parts[2]).unwrap(),
                digest(parts[3]).unwrap(),
            )
            .unwrap()
        })
        .collect::<Vec<_>>();
    assert_eq!(assets.len(), 2);
    assert!(STREAMS.set(Default::default()).is_ok());
    let mut catalog = Catalog::default();
    let mut swapped = assets.clone();
    swapped[1].archetype = assets[0].archetype;
    assert!(catalog.stage(provider, root, &swapped).is_none());
    assert!(catalog.stage(provider, root, &[assets[0]; 2]).is_none());
    let batch = catalog.stage(provider, root, &assets).unwrap();
    catalog.batches.push(batch);
    assert!(catalog.stage(provider, root, &assets).is_none());
    for asset in &assets {
        assert_eq!(catalog.status(asset.model), ARMED);
        assert!(!catalog.available(&[], "other", asset.short, 1));
        assert!(!catalog.available(&[], "other", 1, asset.model));
    }
    // Simulate a successful first registration followed by a timeout.
    // Neither slot may be replayed, even if the title thread ticks again.
    catalog.batches[0][0].index.store(42, super::super::Release);
    assert!(CATALOG.set(catalog).is_ok());
    super::super::PENDING.store(true, super::super::Release);
    for sequence in [2410, 2420] {
        super::super::tick(sequence);
        assert!(!super::super::pending());
        for asset in &assets {
            assert_eq!(
                super::super::vodka_native_asset_status_v1(asset.model),
                REJECTED
            );
        }
    }
}
