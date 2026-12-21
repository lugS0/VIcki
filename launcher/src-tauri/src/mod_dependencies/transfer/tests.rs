use super::*;
use std::{fs, io::BufRead, net::TcpListener};

const ASSET: &str = "https://github.com/robin00795/gta6-real-car-logos/releases/download/v1.7/Vrais-Logos-Voitures-1.7.zip";
const RAW: &str =
    "https://raw.githubusercontent.com/robin00795/gta6-real-car-logos/v1.7/docs/VEHICLES.md";

fn input(data: &[u8]) -> Download {
    Download {
        bytes: data.len() as u64,
        sha256: format!("{:x}", Sha256::digest(data)),
        url: "https://manual.example/data".into(),
    }
}

#[test]
fn automatic_sources_are_bounded_to_canonical_public_files() {
    assert!(automatic(ASSET));
    assert!(automatic(RAW));
    assert!(automatic(
        "https://raw.githubusercontent.com/owner/repo/abc/file"
    ));
    for bad in [
        ASSET.replace("https:", "http:"),
        ASSET.replace("github.com", "github.com.example"),
        ASSET.replace("github.com", "user:secret@github.com"),
        ASSET.replace("github.com", "github.com:443"),
        ASSET.replace("github.com", "github.com:8443"),
        ASSET.replace("github.com", "127.0.0.1"),
        ASSET.replace("/download/", "/download//"),
        ASSET.replace("/download/", "/latest/"),
        ASSET.replace("v1.7", "a%2fb"),
        ASSET.replace("v1.7", "a/../b"),
        format!("{ASSET}/other"),
        format!("{ASSET}?secret"),
        format!("{RAW}#fragment"),
        RAW.replace("v1.7/docs/VEHICLES.md", "v1.7"),
        RAW.replace("/docs/", "\\docs\\"),
        "https://objects.githubusercontent.com/file.zip".into(),
        "https://example.org/not-on-github".into(),
    ] {
        assert!(!automatic(&bad), "{bad}");
    }
    let temp = tempfile::tempdir().unwrap();
    let error = transfer(
        Source::Network,
        &input(b"abc"),
        &mut tempfile::tempfile_in(temp.path()).unwrap(),
        &CancellationToken::new(),
        |_| {},
    )
    .unwrap_err();
    assert!(error.to_string().contains("local file"));
}

#[test]
fn only_release_assets_may_redirect_once_to_the_github_cdn() {
    let url = |raw| Url::parse(raw).unwrap();
    let cdn = url("https://release-assets.githubusercontent.com/id?sig=test");
    assert!(redirect_allowed(&[url(ASSET)], &cdn));
    assert!(redirect_allowed(
        &[url(ASSET)],
        &url("https://objects.githubusercontent.com/id")
    ));
    assert!(!redirect_allowed(&[url(RAW)], &cdn));
    assert!(!redirect_allowed(&[url(ASSET), cdn.clone()], &cdn));
    for target in [
        RAW,
        ASSET,
        "https://localhost/asset",
        "http://objects.githubusercontent.com/asset",
        "https://user@objects.githubusercontent.com/asset",
        "https://objects.githubusercontent.com:8443/asset",
        "https://release-assets.githubusercontent.com.evil.example/asset",
    ] {
        assert!(!redirect_allowed(&[url(ASSET)], &url(target)), "{target}");
    }
}

#[test]
fn imports_and_cache_hits_check_length_and_digest_on_the_bytes_read() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("local.zip");
    let data = vec![42; 150_000];
    fs::write(&file, &data).unwrap();
    let expected = input(&data);
    let cancel = CancellationToken::new();
    let mut out = tempfile::tempfile_in(dir.path()).unwrap();
    let mut progress = Vec::new();
    transfer(Source::Local(&file), &expected, &mut out, &cancel, |n| {
        progress.push(n)
    })
    .unwrap();
    assert_eq!(progress.first(), Some(&0));
    assert_eq!(progress.last(), Some(&expected.bytes));
    assert!(progress.windows(2).all(|p| p[0] < p[1]));
    out.rewind().unwrap();
    let mut actual = Vec::new();
    out.read_to_end(&mut actual).unwrap();
    assert_eq!(actual, data);
    verify_cached(&file, &expected, &cancel, |_| {}).unwrap();
    assert!(verify_cached(dir.path(), &expected, &cancel, |_| {}).is_err());
    for invalid in [vec![9; data.len()], vec![9; data.len() + 1], vec![]] {
        fs::write(&file, &invalid).unwrap();
        assert!(verify_cached(&file, &expected, &cancel, |_| {}).is_err());
        let mut out = tempfile::tempfile_in(dir.path()).unwrap();
        assert!(
            transfer(
                Source::Local(&file),
                &expected,
                &mut out,
                &cancel,
                |n| assert_ne!(n, expected.bytes)
            )
            .is_err()
        );
        assert_eq!(fs::read(&file).unwrap(), invalid);
    }
}

#[test]
fn pre_cancelled_or_oversized_requests_never_write() {
    let mut out = tempfile::tempfile().unwrap();
    let cancel = CancellationToken::new();
    for size in [0, MAX_INPUT_BYTES + 1] {
        let invalid = Download {
            bytes: size,
            ..input(b"x")
        };
        assert!(transfer(Source::Network, &invalid, &mut out, &cancel, |_| panic!()).is_err());
    }
    let error = transfer(Source::Network, &input(b"x"), &mut out, &cancel, |_| {
        cancel.cancel()
    })
    .unwrap_err();
    assert_eq!(error.to_string(), CANCELLED);
    let error = transfer(
        Source::Network,
        &input(b"x"),
        &mut out,
        &cancel,
        |_| panic!(),
    )
    .unwrap_err();
    assert_eq!(error.to_string(), CANCELLED);
    assert_eq!(out.metadata().unwrap().len(), 0);
}

// Exercise the body reader against a loopback-only transport. Production URLs
// go through request(), which rejects all loopback and non-HTTPS origins.
fn receive(reply: &'static [u8], stall: bool) -> (Result<()>, Vec<u8>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/test?sig=secret", listener.local_addr().unwrap());
    let cancel = CancellationToken::new();
    let server_cancel = cancel.clone();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        for line in io::BufReader::new(&stream).lines() {
            if line.unwrap().is_empty() {
                break;
            }
        }
        stream.write_all(reply).unwrap();
        if stall {
            server_cancel.cancel();
            let _ = stream.read(&mut [0u8; 1]);
        }
    });
    let request = Client::builder()
        .no_proxy()
        .redirect(Policy::none())
        .timeout(Duration::from_secs(5))
        .build()
        .unwrap()
        .get(url);
    let mut data = Vec::new();
    let result = Transfer {
        output: &mut data,
        expected: &input(b"xyz"),
        cancel: &cancel,
        progress: &mut |_| {},
        received: 0,
        last_report: Instant::now(),
        digest: Sha256::new(),
    }
    .network(request);
    server.join().unwrap();
    (result, data)
}

#[test]
fn remote_reader_checks_status_and_declared_or_streaming_limits() {
    let (ok, data) = receive(b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\n\r\nxyz", false);
    ok.unwrap();
    assert_eq!(data, b"xyz");
    for reply in [
        &b"HTTP/1.1 404 Not Found\r\nContent-Length: 3\r\n\r\nxyz"[..],
        b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\nxyzw",
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n4\r\nxyzw\r\n0\r\n\r\n",
        b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\n\r\nx",
    ] {
        let (error, data) = receive(reply, false);
        assert!(!format!("{:#}", error.unwrap_err()).contains("secret"));
        assert!(data.len() <= 3);
    }
}

#[test]
fn cancel_interrupts_a_stalled_http_response() {
    let (result, _) = receive(b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\n\r\n", true);
    assert_eq!(result.unwrap_err().to_string(), CANCELLED);
}
