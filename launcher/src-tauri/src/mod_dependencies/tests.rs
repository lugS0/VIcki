use super::*;
use std::fs;

#[test]
#[ignore = "Set VICKI_TEST_MOD_ZIP to the reviewed combined ZIP for a live v1.7 download"]
fn vickimod_vehicles_download_and_offline_reuse() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let manifest = include_str!("../../../../docs/examples/vickimod/vicki-mod.json");
    let manifest_path = dir.path().join("vicki-mod.json");
    fs::write(&manifest_path, manifest)?;
    let package_path =
        PathBuf::from(std::env::var_os("VICKI_TEST_MOD_ZIP").context("Missing test package")?);
    let selections = vec![
        "vehicles/real-car-logos/names".to_owned(),
        "interiors".into(),
    ];
    let plan = mod_plan::plan(manifest, &selections)?;
    assert!(plan.tools_supported() && plan.catalog_generator().is_some());
    let expected = plan.downloads;
    assert_eq!(expected.len(), 2);
    let root = dir.path().join("cache");
    let request = |approved_downloads| cache::Request {
        manifest_path: manifest_path.clone(),
        package_path: package_path.clone(),
        manifest: manifest.to_string(),
        selections: selections.clone(),
        local_files: BTreeMap::new(),
        approved_downloads,
    };
    let batches = Batches::default();
    let approved = expected.iter().map(|d| d.sha256.clone()).collect();
    let report = |p: Progress| {
        if p.stage == "verified" || p.bytes == 0 {
            println!("{} / {} {} ({} bytes)", p.index, p.count, p.stage, p.total);
        }
    };
    let summary = cache::prepare(&root, request(approved), &batches.start(1)?, report)?;
    assert_eq!(summary.downloaded, 2);
    assert_eq!(
        cache::status(&root, manifest, &selections, &batches.scan()?)?
            .cached
            .len(),
        2
    );
    let cached = cache::prepare(&root, request(vec![]), &batches.start(2)?, report)?;
    assert_eq!(cached.reused, 2);
    assert_eq!(cached.downloaded, 0);
    assert_eq!(fs::read_dir(&root)?.count(), 2);
    Ok(())
}

use serde_json::json;
use sha2::{Digest, Sha256};
use std::io::Write;

fn hash(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

// A transfer fixture must never require executing the helper or extracting an input.
struct Fixture {
    _temp: tempfile::TempDir,
    root: PathBuf,
    paths: (PathBuf, PathBuf),
    source: PathBuf,
    text: String,
    key: String,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("private cache");
        let paths = (
            dir.path().join("vicki-mod.json"),
            dir.path().join("sample.zip"),
        );
        let source = dir.path().join("local input");
        fs::write(&source, b"data").unwrap();
        let key = hash(b"data");
        let mut zip = zip::ZipWriter::new(File::create(&paths.1).unwrap());
        zip.start_file("demo.asi", zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(b"fixture").unwrap();
        drop(zip.finish().unwrap());
        let text = json!({
            "schema":1, "id":"demo", "version":"1.0.0", "gameBuild":env!("VICKI_GAME_VERSION"),
            "package":{"file":"sample.zip","sha256":hash(&fs::read(&paths.1).unwrap())},
            "components":[{
                "id":"demo","name":"Demo",
                "install":[{"from":"demo.asi","to":"mods/demo.asi"}],
                "features":[{
                    "id":"art","name":"Art","dataFormat":1,"dataVersion":"1.0.0",
                    "estimatedOutputBytes":8,
                    "inputs":[{"id":"pack","version":"1","bytes":4,"sha256":key,"url":"https://example.org/file.zip"}],
                    "prepare":[{"type":"copy-zip-member","input":"pack","member":"credits.txt","to":"credits.txt"}],
                    "install":{"to":"mods/demo/","files":["credits.txt"]}
                }]
            }]
        }).to_string();
        fs::write(&paths.0, &text).unwrap();
        Self {
            _temp: dir,
            root,
            paths,
            source,
            text,
            key,
        }
    }
    fn request(&self, local: bool) -> cache::Request {
        let mut r = cache::Request {
            manifest_path: self.paths.0.clone(),
            package_path: self.paths.1.clone(),
            manifest: self.text.clone(),
            selections: vec!["demo".into()],
            local_files: BTreeMap::new(),
            approved_downloads: vec![],
        };
        if local {
            r.local_files.insert(self.key.clone(), self.source.clone());
        }
        r
    }
    fn run(&self, request: cache::Request) -> Result<cache::Summary> {
        cache::prepare(&self.root, request, &Batches::default().start(1)?, |_| {})
    }
    fn status(&self) -> cache::Status {
        cache::status(
            &self.root,
            &self.text,
            &["demo".into()],
            &CancellationToken::new(),
        )
        .unwrap()
    }
}

#[test]
fn review_and_status_do_not_write_and_both_inputs_are_rechecked_on_use() {
    let f = Fixture::new();
    let checked = review(&f.paths.0, &f.paths.1, None).unwrap();
    assert_eq!(checked.manifest, f.text);
    assert_eq!(f.status().manual, [f.key.as_str()]);
    assert!(f.status().cached.is_empty());
    assert!(!f.root.exists());
    fs::write(&f.paths.0, format!("{} ", f.text)).unwrap();
    assert!(
        f.run(f.request(true))
            .unwrap_err()
            .to_string()
            .contains("Manifest changed")
    );
    fs::write(&f.paths.0, &f.text).unwrap();
    fs::write(&f.paths.1, "swapped").unwrap();
    assert!(
        f.run(f.request(true))
            .unwrap_err()
            .to_string()
            .contains("SHA-256")
    );
    assert!(!f.root.exists());
}

#[test]
fn imports_reuse_and_corrupt_cache_repair_are_content_addressed() {
    let f = Fixture::new();
    let mut stages = vec![];
    let summary = cache::prepare(
        &f.root,
        f.request(true),
        &Batches::default().start(42).unwrap(),
        |p| {
            assert_eq!(p.batch, 42);
            assert_eq!(p.count, 1);
            stages.push((p.stage, p.bytes));
        },
    )
    .unwrap();
    assert_eq!(
        (summary.verified, summary.imported, summary.downloaded),
        (1, 1, 0)
    );
    assert_eq!(stages.first(), Some(&("package", 0)));
    assert!(stages.contains(&("import", 0)));
    assert_eq!(stages.last(), Some(&("verified", 4)));
    let cached = f.root.join(&f.key);
    assert_eq!(fs::read(&cached).unwrap(), b"data");
    assert_eq!(f.status().cached, [f.key.as_str()]);
    assert_eq!(f.run(f.request(false)).unwrap().reused, 1);
    fs::write(&cached, b"fake").unwrap();
    assert!(f.status().cached.is_empty());
    assert!(f.run(f.request(false)).is_err());
    assert_eq!(f.run(f.request(true)).unwrap().imported, 1);
    assert_eq!(fs::read(&cached).unwrap(), b"data");
    assert_eq!(fs::read(&f.source).unwrap(), b"data");
    assert!(!f.root.parent().unwrap().join("mods").exists());
}

#[test]
fn bad_local_choice_does_not_overwrite_a_good_cache_or_fall_back_to_download() {
    let f = Fixture::new();
    f.run(f.request(true)).unwrap();
    fs::write(&f.source, b"nope").unwrap();
    assert!(
        f.run(f.request(true))
            .unwrap_err()
            .to_string()
            .contains("SHA-256")
    );
    assert_eq!(fs::read_dir(&f.root).unwrap().count(), 1);
    assert_eq!(fs::read(f.root.join(&f.key)).unwrap(), b"data");
    let mut r = f.request(true);
    r.local_files
        .insert("unexpected".to_owned(), f.source.clone());
    assert!(f.run(r).is_err());
    let mut r = f.request(false);
    r.approved_downloads.push(f.key.clone());
    assert!(f.run(r).is_err()); // Manual-only host, even when marked approved.
}

#[test]
fn automatic_source_without_approval_or_cache_never_connects() {
    let f = Fixture::new();
    let mut r = f.request(false);
    r.manifest = r.manifest.replace(
        "example.org/file.zip",
        "github.com/owner/repo/releases/download/v1/file.zip",
    );
    fs::write(&f.paths.0, &r.manifest).unwrap();
    assert!(
        f.run(r)
            .unwrap_err()
            .to_string()
            .contains("Review the dependencies")
    );
    assert!(!f.root.join(&f.key).exists());
}

#[test]
fn reviewing_a_new_selection_stops_stale_hashing_without_stopping_transfers() {
    let f = Fixture::new();
    let batches = Batches::default();
    let old = batches.scan().unwrap();
    let new = batches.scan().unwrap();
    assert!(cache::status(&f.root, &f.text, &["demo".into()], &old).is_err());
    assert!(!new.is_cancelled());
    batches.cancel_scan();
    assert!(new.is_cancelled());
    let scan = batches.scan().unwrap();
    let active = batches.start(7).unwrap();
    assert!(scan.is_cancelled());
    assert!(batches.scan().is_err());
    batches.cancel_scan();
    assert!(!active.cancel.is_cancelled());
}

#[test]
fn cancellation_is_batch_specific_and_removes_unpublished_files() {
    let f = Fixture::new();
    let batches = Batches::default();
    batches.cancel(4);
    assert!(batches.start(4).is_err());
    let active = batches.start(5).unwrap();
    assert!(batches.start(6).is_err());
    batches.cancel(4);
    assert!(!active.cancel.is_cancelled());
    let result = cache::prepare(&f.root, f.request(true), &active, |p| {
        if p.stage == "import" && p.bytes == p.total {
            batches.cancel(5);
        }
    });
    assert!(result.is_err());
    assert!(active.cancel.is_cancelled());
    assert_eq!(fs::read_dir(&f.root).unwrap().count(), 0);
    drop(active);
    let retry = batches.start(6).unwrap();
    batches.cancel(5);
    assert!(!retry.cancel.is_cancelled());
    assert!(batches.begin_close(|| true));
    assert!(retry.cancel.is_cancelled());
}

#[test]
fn no_folder_traversal_or_non_file_inputs() {
    let f = Fixture::new();
    assert!(regular_file(&f.root.parent().unwrap().join("other/../sample.zip")).is_err());
    assert!(regular_file(f.root.parent().unwrap()).is_err());
    assert!(read_selected(&f.paths.1, "json", 1024).is_err());
    assert!(read_selected(&f.paths.0, "json", 1).is_err());
    fs::create_dir_all(f.root.join(&f.key)).unwrap();
    assert!(f.run(f.request(true)).is_err());
    assert!(f.root.join(&f.key).is_dir());
}

#[cfg(unix)]
#[test]
fn linked_input_or_cache_never_redirects_access() {
    let f = Fixture::new();
    let mut req = f.request(true);
    let link = f.root.parent().unwrap().join("link");
    std::os::unix::fs::symlink(&f.source, &link).unwrap();
    req.local_files.insert(f.key.clone(), link);
    assert!(f.run(req).is_err());
    std::os::unix::fs::symlink(f.paths.0.clone(), f.root.join(&f.key)).unwrap();
    assert!(f.run(f.request(true)).is_err());
    assert_eq!(fs::read_to_string(&f.paths.0).unwrap(), f.text);
}
