use super::*;
use serde_json::{Value, json};

fn release(tag: &str) -> Value {
    let mut assets = vec![];
    for name in [
        INDEX,
        INDEX_SIG,
        MANIFEST,
        MANIFEST_SIG,
        "vickimod-win64.zip",
        "SHA256SUMS.txt",
    ]
    .into_iter()
    .map(String::from)
    .chain(PACKAGES.map(|id| format!("vickimod-{id}-win64.zip")))
    {
        assets.push(json!({
            "name":name,
            "size":100,
            "state":"uploaded",
            "browser_download_url":format!("{BASE}/{tag}/{name}")
        }));
    }
    json!({"tag_name":tag, "draft":false, "prerelease":tag.contains('-'), "assets":assets})
}

fn choose(releases: &[Value], rc: bool) -> Result<Option<Selected>> {
    select(&serde_json::to_vec(releases)?, rc)
}

#[test]
fn notes_are_bounded_and_belong_to_the_selected_release() -> Result<()> {
    let mut stable = release("v1.0.0");
    stable["body"] = Value::Null;
    let mut rc = release("v1.1.0-rc.1");
    rc["body"] = format!("Notes\r\n\0{}", "é".repeat(20_000)).into();
    let list = [rc, stable];
    assert!(choose(&list, false)?.unwrap().notes.is_empty());
    let notes = choose(&list, true)?.unwrap().notes;
    assert!(notes.starts_with("Notes\né"));
    assert_eq!(notes.chars().count(), 16_384);
    Ok(())
}

#[test]
fn stable_and_rc_channels_use_numeric_precedence() -> Result<()> {
    let mut draft = release("v2.0.0");
    draft["draft"] = true.into();
    let mut legacy = release("v3.0.0");
    legacy["assets"] = json!([legacy["assets"][4]]);
    let mut wrong = release("v4.0.0-rc.1");
    wrong["prerelease"] = false.into();
    let releases = [
        release("v1.10.0-rc.10"),
        release("v1.9.0"),
        release("v1.10.0-rc.2"),
        release("v1.8.0"),
        release("v5.0.0-beta.2"),
        release("v5.0.0-rc.01"),
        release("v5.0.0-rc.1.extra"),
        release("v5.0.0+build"),
        release("5.0.0"),
        draft,
        legacy,
        wrong,
    ];
    assert_eq!(
        choose(&releases, false)?.unwrap().version.to_string(),
        "1.9.0"
    );
    assert_eq!(
        choose(&releases, true)?.unwrap().version.to_string(),
        "1.10.0-rc.10"
    );
    assert!(choose(&releases[4..], true)?.is_none());
    let final_release = [release("v1.10.0-rc.1"), release("v1.10.0")];
    assert_eq!(
        choose(&final_release, true)?.unwrap().version.to_string(),
        "1.10.0"
    );
    Ok(())
}

#[test]
fn broken_latest_release_never_falls_back_or_echoes_urls() {
    let reject = |invalid: Value| {
        let Err(err) = choose(&[release("v1.0.0"), invalid], true) else {
            panic!("expected rejection")
        };
        assert_eq!(format!("{err:#}"), INVALID);
    };
    for (pointer, value) in [
        ("/assets/1/size", json!(MAX_SIGNATURE_BYTES + 1)),
        ("/assets/2/size", json!(MAX_MANIFEST_BYTES + 1)),
        ("/assets/3/size", json!(0)),
        ("/assets/6/size", json!(MAX_PACKAGE_BYTES + 1)),
        ("/assets/7/state", json!("starter")),
        ("/assets/8/name", json!("VICKIMOD-COOP-WIN64.ZIP")),
        (
            "/assets/9/browser_download_url",
            json!("https://example.org/?private=secret"),
        ),
        (
            "/assets/0/browser_download_url",
            json!(format!("{BASE}/v1.0.0/{INDEX}")),
        ),
    ] {
        let mut r = release("v2.0.0");
        *r.pointer_mut(pointer).unwrap() = value;
        reject(r);
    }
    for i in [0, 1, 2, 3, 6, 15] {
        let mut r = release("v2.0.0");
        r["assets"].as_array_mut().unwrap().remove(i);
        reject(r);
    }
    let mut duplicate = release("v2.0.0");
    let assets = duplicate["assets"].as_array_mut().unwrap();
    assets.push(assets[0].clone());
    reject(duplicate);
    assert!(choose(&[release("v2.0.0"), release("v2.0.0")], true).is_err());
}

#[test]
fn zip_sizes_must_match_the_index_and_cancellation_precedes_network() -> Result<()> {
    let release = choose(&[release("v1.0.0")], false)?.unwrap();
    let mut index = json!({"packages":PACKAGES.map(|id|json!({"file":format!("vickimod-{id}-win64.zip"),"bytes":100}))});
    release.check_sizes(&serde_json::to_vec(&index)?)?;
    index["packages"][9]["bytes"] = 101.into();
    assert!(release.check_sizes(&serde_json::to_vec(&index)?).is_err());
    let token = CancellationToken::new();
    token.cancel();
    assert_eq!(discover(&token).err().unwrap().to_string(), CANCELLED);
    Ok(())
}
