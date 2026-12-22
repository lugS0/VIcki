//! Transfer one pinned input to caller-owned staging. No extraction or publication.

use anyhow::{Context, Result, anyhow, ensure};
use larp_launcher::mod_plan::Download;
use reqwest::{Client, RequestBuilder, StatusCode, Url, redirect::Policy};
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{self, Read, Seek, Write},
    path::Path,
    time::{Duration, Instant},
};
use tokio_util::sync::CancellationToken;

pub(super) const MAX_INPUT_BYTES: u64 = 2 * 1024 * 1024 * 1024;
const CANCELLED: &str = "Mod dependency transfer canceled.";
const WRONG_SIZE: &str = "The dependency size differs from the manifest.";

pub(super) enum Source<'a> {
    Network,
    Local(&'a Path),
}

fn secure(url: &Url) -> bool {
    url.scheme() == "https"
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && url.fragment().is_none()
}

/// Other sources remain available by explicit local file selection.
pub(super) fn automatic(raw: &str) -> bool {
    let Ok(url) = Url::parse(raw) else {
        return false;
    };
    if !secure(&url) || raw != url.as_str() || url.query().is_some() {
        return false;
    }
    let parts: Vec<_> = url.path()[1..].split('/').collect();
    if !parts.iter().all(|s| {
        !matches!(*s, "" | "." | "..")
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.+".contains(&b))
    }) {
        return false;
    }
    matches!(
        (url.host_str(), parts.as_slice()),
        (Some("github.com"), [_, _, "releases", "download", _, _])
            | (Some("raw.githubusercontent.com"), [_, _, _, _, ..])
    )
}

// One release-to-CDN hop. Only GitHub can supply a signed query string.
// Raw files must be served directly and CDN URLs cannot initiate downloads.
fn redirect_allowed(previous: &[Url], next: &Url) -> bool {
    let [origin] = previous else { return false };
    origin.host_str() == Some("github.com")
        && automatic(origin.as_str())
        && secure(next)
        && matches!(
            next.host_str(),
            Some("release-assets.githubusercontent.com" | "objects.githubusercontent.com")
        )
        && next.path() != "/"
}

pub(super) fn request(url: &str) -> Result<RequestBuilder> {
    ensure!(automatic(url), "Select a local file for this dependency.");
    let client = Client::builder()
        .https_only(true)
        .referer(false)
        .redirect(Policy::custom(|attempt| {
            if redirect_allowed(attempt.previous(), attempt.url()) {
                attempt.follow()
            } else {
                attempt.error("Unexpected mod dependency redirect")
            }
        }))
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(Duration::from_secs(60))
        .timeout(Duration::from_secs(1800))
        .user_agent(concat!("Six-VODKA-Launcher/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|_| anyhow!("Could not initialize mod dependency downloads."))?;
    Ok(client
        .get(url)
        .header(reqwest::header::ACCEPT_ENCODING, "identity"))
}

// Errors can embed signed URLs. Never pass a reqwest error chain to the webview.
fn network_error(error: reqwest::Error) -> anyhow::Error {
    if error.is_timeout() {
        anyhow!("Mod dependency download timed out.")
    } else if error.is_redirect() {
        anyhow!("Unexpected mod dependency redirect.")
    } else {
        anyhow!("Mod dependency download failed.")
    }
}

struct Transfer<'a> {
    output: &'a mut dyn Write,
    expected: &'a Download,
    cancel: &'a CancellationToken,
    progress: &'a mut dyn FnMut(u64),
    received: u64,
    last_report: Instant,
    digest: Sha256,
}

impl Transfer<'_> {
    fn push(&mut self, chunk: &[u8]) -> Result<()> {
        ensure!(!self.cancel.is_cancelled(), CANCELLED);
        ensure!(
            chunk.len() as u64 <= self.expected.bytes - self.received,
            WRONG_SIZE
        );
        self.output.write_all(chunk)?;
        self.digest.update(chunk);
        self.received += chunk.len() as u64;
        if self.received < self.expected.bytes
            && self.last_report.elapsed() >= Duration::from_millis(100)
        {
            (self.progress)(self.received);
            self.last_report = Instant::now();
        }
        Ok(())
    }

    fn local(&mut self, path: &Path) -> Result<()> {
        let mut file = super::regular_file(path)?;
        ensure!(file.metadata()?.len() == self.expected.bytes, WRONG_SIZE);
        let mut buf = [0u8; 64 * 1024];
        loop {
            ensure!(!self.cancel.is_cancelled(), CANCELLED);
            let len = file.read(&mut buf)?;
            if len == 0 {
                return Ok(());
            }
            self.push(&buf[..len])?;
        }
    }

    fn network(&mut self, request: RequestBuilder) -> Result<()> {
        let cancel = self.cancel;
        // The launcher calls this on a blocking worker. Dropping the future
        // interrupts a pending connection or read even if no more data arrives.
        let receive = async {
            let mut response = request.send().await.map_err(network_error)?;
            ensure!(
                response.status() == StatusCode::OK,
                "Mod dependency download failed (HTTP {}).",
                response.status().as_u16()
            );
            ensure!(
                response
                    .content_length()
                    .is_none_or(|n| n == self.expected.bytes),
                WRONG_SIZE
            );
            while let Some(chunk) = response.chunk().await.map_err(network_error)? {
                self.push(&chunk)?;
            }
            Ok(())
        };
        tauri::async_runtime::block_on(cancel.run_until_cancelled(receive)).context(CANCELLED)?
    }

    fn run(mut self, source: Source<'_>) -> Result<()> {
        ensure!(
            (1..=MAX_INPUT_BYTES).contains(&self.expected.bytes),
            "Invalid mod dependency size."
        );
        ensure!(!self.cancel.is_cancelled(), CANCELLED);
        (self.progress)(0);
        ensure!(!self.cancel.is_cancelled(), CANCELLED);
        match source {
            Source::Local(path) => self.local(path)?,
            Source::Network => self.network(request(&self.expected.url)?)?,
        }
        ensure!(!self.cancel.is_cancelled(), CANCELLED);
        ensure!(self.received == self.expected.bytes, WRONG_SIZE);
        ensure!(
            format!("{:x}", self.digest.finalize()) == self.expected.sha256,
            "Mod dependency SHA-256 mismatch."
        );
        (self.progress)(self.received);
        ensure!(!self.cancel.is_cancelled(), CANCELLED);
        Ok(())
    }
}

fn stream(
    source: Source<'_>,
    expected: &Download,
    output: &mut dyn Write,
    cancel: &CancellationToken,
    mut progress: impl FnMut(u64),
) -> Result<()> {
    Transfer {
        output,
        expected,
        cancel,
        progress: &mut progress,
        received: 0,
        last_report: Instant::now(),
        digest: Sha256::new(),
    }
    .run(source)
}

pub(super) fn transfer(
    source: Source<'_>,
    expected: &Download,
    output: &mut File,
    cancel: &CancellationToken,
    progress: impl FnMut(u64),
) -> Result<()> {
    ensure!(
        output.metadata()?.len() == 0 && output.stream_position()? == 0,
        "Expected an empty staging file."
    );
    stream(source, expected, output, cancel, progress)
}

pub(super) fn verify_cached(
    path: &Path,
    expected: &Download,
    cancel: &CancellationToken,
    progress: impl FnMut(u64),
) -> Result<()> {
    stream(
        Source::Local(path),
        expected,
        &mut io::sink(),
        cancel,
        progress,
    )
}

#[cfg(test)]
mod tests;
