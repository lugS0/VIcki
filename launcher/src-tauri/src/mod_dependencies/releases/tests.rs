use super::*;
use crate::mod_dependencies::Batches;

#[test]
fn browsing_never_offers_a_downgrade() {
    assert!(check_version("1.0.0", Some("1.1.0-rc.1")).is_err());
    assert!(check_version("1.1.0-rc.2", Some("1.1.0")).is_err());
    assert!(check_version("1.1.0", Some("1.1.0-rc.2")).is_ok());
    assert!(check_version("1.1.0", Some("1.1.0")).is_ok());
    assert!(check_version("0.1.0", None).is_ok());
}

fn item(id: &str, cached: bool) -> Item {
    Item {
        id: id.into(),
        file: format!("vickimod-{id}-win64.zip"),
        bytes: 4,
        sha256: format!("{:x}", Sha256::digest(id)),
        cached,
    }
}

#[test]
fn cache_paths_and_download_authorizations_are_exact() -> Result<()> {
    let root = tempfile::tempdir()?;
    for key in ["", "../mods", "D:\\cache", &"A".repeat(64), &"0".repeat(65)] {
        assert!(directory(root.path(), key).is_err());
    }
    let core = item("core", true);
    let gps = item("gps", false);
    let story = item("story", false);
    let url = input("1.2.3-rc.2", &gps).url;
    assert_eq!(
        url,
        "https://github.com/lugS0/VIckiMOD/releases/download/v1.2.3-rc.2/vickimod-gps-win64.zip"
    );
    assert!(transfer::automatic(&url));
    let pins = [gps.sha256.clone(), story.sha256.clone()];
    let extra = core.sha256.clone();
    let plan = Selection {
        packages: vec![core, gps, story],
        download_bytes: 8,
    };
    approved(&plan, &pins)?;
    for wrong in [
        vec![],
        vec![pins[0].clone()],
        vec![pins[0].clone(); 2],
        vec![pins[0].clone(), extra],
    ] {
        assert!(approved(&plan, &wrong).is_err());
    }
    Ok(())
}

#[test]
fn unauthenticated_metadata_never_enters_the_cache() -> Result<()> {
    let root = tempfile::tempdir()?;
    let meta = Metadata {
        notes: String::new(),
        version: "0.1.0".into(),
        index: b"{}".to_vec(),
        index_sig: vec![],
        manifest: include_bytes!("../../../../../docs/examples/vickimod/vicki-mod.json").to_vec(),
        manifest_sig: b"invalid".to_vec(),
    };
    assert!(cache_metadata(root.path(), meta, &CancellationToken::new()).is_err());
    assert_eq!(fs::read_dir(root.path())?.count(), 0);
    Ok(())
}

#[test]
#[ignore = "Queries the public VIckiMOD releases API and checks available sidecars"]
fn public_vickimod_discovery() -> Result<()> {
    let cancel = CancellationToken::new();
    if let Some(meta) = github::discover(&cancel)? {
        let root = tempfile::tempdir()?;
        let release = cache_metadata(root.path(), meta, &cancel)?;
        eprintln!("Verified VIckiMOD {}", release.review.catalog.version());
    } else {
        eprintln!("No compatible published VIckiMOD release");
    }
    Ok(())
}

pub(super) fn metadata(source: &Path) -> Result<Metadata> {
    let manifest = fs::read(source.join(MANIFEST))?;
    let version = mod_plan::inspect(std::str::from_utf8(&manifest)?)?
        .version()
        .to_owned();
    Ok(Metadata {
        notes: String::new(),
        version,
        manifest,
        manifest_sig: fs::read(source.join("vicki-mod.json.sig"))?,
        index: fs::read(source.join(INDEX))?,
        index_sig: fs::read(source.join("vickimod-index.json.sig"))?,
    })
}

#[test]
#[ignore = "Set VICKI_TEST_SPLIT_RELEASE to a signed release folder for offline transfers"]
fn offline_release_downloads() -> Result<()> {
    let source = PathBuf::from(
        std::env::var_os("VICKI_TEST_SPLIT_RELEASE").context("Missing release folder")?,
    );
    let root = tempfile::tempdir()?;
    let cancel = CancellationToken::new();
    let mut wrong = metadata(&source)?;
    wrong.version = "0.0.0-wrong".into();
    assert!(cache_metadata(root.path(), wrong, &cancel).is_err());
    assert_eq!(fs::read_dir(root.path())?.count(), 0);
    let release = cache_metadata(root.path(), metadata(&source)?, &cancel)?;
    let hash = release.review.index_sha256.as_deref().unwrap();
    let dir = directory(root.path(), hash)?;
    assert_eq!(release.package_path, dir.join(INDEX));
    assert_eq!(release.manifest_path, dir.join(MANIFEST));
    let choices = vec!["vehicles/real-car-logos/names".into(), "gps".into()];
    let check = || selection(&dir, hash, &choices, &cancel).map(|(_, s)| s);
    let plan = check()?;
    let pins: Vec<_> = plan.packages.iter().map(|p| p.sha256.clone()).collect();
    let files: Vec<_> = plan.packages.iter().map(|p| source.join(&p.file)).collect();
    assert_eq!(
        plan.packages
            .iter()
            .map(|p| p.id.as_str())
            .collect::<Vec<_>>(),
        ["core", "gps", "vehicles"]
    );
    assert_eq!(
        plan.download_bytes,
        plan.packages.iter().map(|p| p.bytes).sum::<u64>()
    );
    let local = |name: &str| Source::Local(files.iter().find(|p| p.ends_with(name)).unwrap());
    let batches = Batches::default();
    let aborted = batches.start(1)?;
    assert!(
        download(&dir, hash, &choices, &pins, &aborted, local, |p| {
            if p.stage == "download" {
                aborted.cancel.cancel();
            }
        })
        .is_err()
    );
    drop(aborted);
    assert_eq!(fs::read_dir(&dir)?.count(), 4);
    let mut verified = vec![];
    download(
        &dir,
        hash,
        &choices,
        &pins,
        &batches.start(2)?,
        local,
        |p| {
            if p.stage == "verified" {
                verified.push(p.sha256);
            }
        },
    )?;
    assert_eq!(verified, pins);
    assert_eq!(check()?.download_bytes, 0);
    assert!(!dir.join("vickimod-win64.zip").exists());
    assert_eq!(fs::read_dir(&dir)?.count(), 7);
    fs::write(dir.join(INDEX), b"tampered")?;
    assert!(check().is_err());
    cache_metadata(root.path(), metadata(&source)?, &cancel)?;
    assert_eq!(check()?.download_bytes, 0);
    fs::write(dir.join("vickimod-gps-win64.zip"), b"wrong")?;
    assert_eq!(check()?.download_bytes, plan.packages[1].bytes);
    assert!(
        download(
            &dir,
            hash,
            &choices,
            &pins,
            &batches.start(3)?,
            |_| panic!("stale approval"),
            |_| {}
        )
        .is_err()
    );
    assert!(
        download(
            &dir,
            hash,
            &choices,
            &pins[1..2],
            &batches.start(4)?,
            |_| Source::Local(&files[0]),
            |_| {}
        )
        .is_err()
    );
    download(
        &dir,
        hash,
        &choices,
        &pins[1..2],
        &batches.start(5)?,
        local,
        |_| {},
    )?;
    assert_eq!(check()?.download_bytes, 0);
    eprintln!(
        "Verified {} ZIP bytes, cache reuse, cancellation and selective repair",
        plan.download_bytes
    );
    Ok(())
}
