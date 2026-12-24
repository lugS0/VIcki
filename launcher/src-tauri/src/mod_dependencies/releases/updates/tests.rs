use super::*;
use crate::mod_dependencies::Batches;

#[test]
fn updates_distinguish_rebuilds_and_legacy_receipts() -> Result<()> {
    let mut installed = InstalledRelease {
        version: "1.0.0-rc.2".into(),
        package_sha256: "old".into(),
        receipt_sha256: "receipt".into(),
        selections: vec![
            "core".into(),
            "vehicles".into(),
            "vehicles/real-car-logos/names".into(),
        ],
        package_pins: BTreeMap::from([
            ("core".into(), "a".into()),
            ("vehicles".into(), "b".into()),
        ]),
    };
    let pins = BTreeMap::from([("core".into(), "c".into()), ("vehicles".into(), "b".into())]);
    let check =
        |i: &InstalledRelease, v| compare(i, v, "index", "combined", &pins, &i.package_pins);
    assert!(check(&installed, "1.0.0-rc.1").is_err());
    assert_eq!(check(&installed, &installed.version)?.state, State::Rebuild);
    let update = check(&installed, "1.0.0-rc.10")?;
    assert_eq!(update.state, State::Update);
    assert_eq!(update.packages.len(), 2);
    assert_eq!(update.packages["core"], Change::Changed);
    assert_eq!(update.packages["vehicles"], Change::Unchanged);
    installed.package_pins.clear();
    installed.package_sha256 = "combined".into();
    let combined = check(&installed, &installed.version)?;
    assert_eq!(combined.state, State::Current);
    assert_eq!(combined.packages["core"], Change::Unknown);
    installed.package_sha256 = "index".into();
    let same = check(&installed, &installed.version)?;
    assert_eq!(same.state, State::Current);
    assert_eq!(same.packages["core"], Change::Unchanged);
    installed.selections.push("unknown".into());
    assert!(check(&installed, "1.0.0").is_err());
    Ok(())
}

#[test]
fn old_zip_requires_new_pin_and_is_copied_independently() -> Result<()> {
    let root = tempfile::tempdir()?;
    let old = root.path().join("old.zip");
    let new = root.path().join("new.zip");
    let cancel = CancellationToken::new();
    let pin = Download {
        bytes: 4,
        sha256: format!("{:x}", Sha256::digest(b"good")),
        url: String::new(),
    };
    reuse_zip(&old, &new, &pin, &cancel)?;
    assert!(!new.exists());
    fs::write(&old, b"evil")?;
    reuse_zip(&old, &new, &pin, &cancel)?;
    assert!(!new.exists());
    fs::write(&old, b"good")?;
    fs::write(&new, b"evil")?;
    reuse_zip(&old, &new, &pin, &cancel)?;
    fs::write(&old, b"evil")?;
    assert_eq!(fs::read(&new)?, b"good");
    cancel.cancel();
    assert!(reuse_zip(&old, &new, &pin, &cancel).is_err());
    Ok(())
}

#[test]
#[ignore = "Set VICKI_TEST_SPLIT_RELEASE and VICKI_TEST_SPLIT_UPDATE to two signed releases with some unchanged ZIPs"]
fn offline_release_update() -> Result<()> {
    let source =
        PathBuf::from(std::env::var_os("VICKI_TEST_SPLIT_RELEASE").context("Missing old release")?);
    let target =
        PathBuf::from(std::env::var_os("VICKI_TEST_SPLIT_UPDATE").context("Missing update")?);
    let root = tempfile::tempdir()?;
    let cancel = CancellationToken::new();
    let first = prepare(
        root.path(),
        super::super::tests::metadata(&source)?,
        None,
        &cancel,
    )?;
    let old = first.review.package_pins();
    let choices = mod_plan::index::PACKAGES.map(str::to_owned);
    for id in &choices {
        let file = format!("vickimod-{id}-win64.zip");
        fs::copy(source.join(&file), first.package_path.with_file_name(&file))?;
    }
    // Legacy receipts only include the verified index digest.
    let installed = InstalledRelease {
        version: first.review.catalog.version().into(),
        package_sha256: first.review.index_sha256.unwrap(),
        receipt_sha256: "a".repeat(64),
        selections: choices.to_vec(),
        package_pins: BTreeMap::new(),
    };
    let next = prepare(
        root.path(),
        super::super::tests::metadata(&target)?,
        Some(&installed),
        &cancel,
    )?;
    let update = next.update.unwrap();
    assert_eq!(update.state, State::Update);
    let hash = next.review.index_sha256.unwrap();
    let dir = directory(root.path(), &hash)?;
    let plan = selection(&dir, &hash, &choices, &cancel)?.1;
    let mut files = vec![];
    let mut pins = vec![];
    let mut bytes = 0;
    for p in &plan.packages {
        let same = old[&p.id] == p.sha256;
        assert_eq!(
            update.packages[&p.id],
            if same {
                Change::Unchanged
            } else {
                Change::Changed
            }
        );
        assert_eq!(p.cached, same);
        if !same {
            files.push(target.join(&p.file));
            pins.push(p.sha256.clone());
            bytes += p.bytes;
        }
    }
    assert!(!pins.is_empty() && pins.len() < choices.len());
    assert_eq!(plan.download_bytes, bytes);
    let batch = Batches::default().start(1)?;
    download(
        &dir,
        &hash,
        &choices,
        &pins,
        &batch,
        |name| Source::Local(files.iter().find(|p| p.ends_with(name)).unwrap()),
        |_| {},
    )?;
    assert_eq!(
        selection(&dir, &hash, &choices, &cancel)?.1.download_bytes,
        0
    );
    let mut unavailable = installed;
    unavailable.package_sha256 = "b".repeat(64);
    fs::write(
        directory(root.path(), &unavailable.package_sha256)?,
        b"not a directory",
    )?;
    let retry = prepare(
        root.path(),
        super::super::tests::metadata(&target)?,
        Some(&unavailable),
        &cancel,
    )?;
    assert!(
        retry
            .update
            .unwrap()
            .packages
            .values()
            .all(|c| *c == Change::Unknown)
    );
    eprintln!(
        "Reused {} ZIPs and downloaded {} ZIPs ({} bytes)",
        choices.len() - pins.len(),
        pins.len(),
        bytes
    );
    Ok(())
}
