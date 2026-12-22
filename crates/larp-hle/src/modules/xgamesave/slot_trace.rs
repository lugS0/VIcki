//! Opt-in observations only. Storage and weather activity cannot confirm an
//! active slot. No paths, profile identifiers, payloads or blob names leave here.

use std::cell::Cell;
use std::hash::{BuildHasher, RandomState};
use std::path::Path;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

const LIMIT: u32 = 4096;
static ENABLED: LazyLock<bool> =
    LazyLock::new(|| std::env::var("VODKA_TRACE_SAVE_SLOTS").as_deref() == Ok("1"));
static COUNT: AtomicU32 = AtomicU32::new(0);

fn next() -> Option<u32> {
    COUNT
        .fetch_update(Relaxed, Relaxed, |n| (n < LIMIT).then_some(n + 1))
        .ok()
        .map(|n| n + 1)
}

/// Only the actual weather wrappers can report these boundaries.
pub enum Clock {
    BeforeLoad,
    AfterLoad,
    AfterSave,
}

/// Clock observations deliberately carry no inferred storage identity.
pub fn clock(event: Clock) {
    if *ENABLED && let Some(sequence) = next() {
        let observation = match event {
            Clock::BeforeLoad => "before_load",
            Clock::AfterLoad => "after_load",
            Clock::AfterSave => "after_save",
        };
        tracing::info!(sequence, observation, "save-slot trace");
    }
}

#[derive(Clone, Copy)]
pub(super) struct Slot {
    scope: u64,
    name: [u8; 8],
}

pub(super) fn slot(name: &str, dir: &Path) -> Option<Slot> {
    if !*ENABLED || COUNT.load(Relaxed) >= LIMIT {
        return None;
    }
    let name: [u8; 8] = name.as_bytes().try_into().ok()?;
    if !name.starts_with(b"SARC") || !name[4..].iter().all(u8::is_ascii_digit) {
        return None;
    }
    // Correlate equal provider roots in this process without retaining paths.
    // This random label is for diagnostics only, never for selecting a save.
    static STATE: LazyLock<RandomState> = LazyLock::new(RandomState::new);
    let scope = STATE.hash_one(dir.parent()?);
    Some(Slot { scope, name })
}

impl Slot {
    pub(super) fn record(self, observation: &'static str) {
        if let Some(sequence) = next() {
            let slot = std::str::from_utf8(&self.name).expect("validated ASCII slot");
            tracing::info!(
                sequence,
                observation,
                scope = self.scope,
                slot,
                "save-slot trace"
            );
        }
    }

    pub(super) fn copied(self) {
        COPIED.set(Some(self));
    }
}

thread_local! {
    static COPIED: Cell<Option<Slot>> = const { Cell::new(None) };
}

/// The result provider copies synchronously on the consuming thread, which
/// may differ from the requesting thread. Carry the label only across this
/// call so failed pointer fixups or count writes produce no observation.
/// A block address can already belong to a new request by the time we return.
pub(super) fn capture<T>(take: impl FnOnce() -> T) -> (T, Option<Slot>) {
    if !*ENABLED {
        return (take(), None);
    }
    let previous = COPIED.take();
    let result = take();
    (result, COPIED.replace(previous))
}

#[cfg(test)]
mod tests {
    use super::super::*;
    use super::*;
    use std::ptr::{null, null_mut};

    #[test]
    fn trace_only_successful_transfers_in_the_right_scope() {
        // The switch and sequence live for a process. No global environment
        // changes or log subscribers leak to other tests.
        const CHILD: &str = "VODKA_TEST_SLOT_TRACE";
        if std::env::var_os(CHILD).is_none() {
            let test = format!(
                "{}::trace_only_successful_transfers_in_the_right_scope",
                module_path!().split_once("::").unwrap().1
            );
            for mode in ["0", "1"] {
                let result = std::process::Command::new(std::env::current_exe().unwrap())
                    .args(["--exact", &test])
                    .env(CHILD, "1")
                    .env("VODKA_TRACE_SAVE_SLOTS", mode)
                    .output()
                    .unwrap();
                let out = String::from_utf8_lossy(&result.stdout);
                assert!(
                    result.status.success() && out.contains("1 passed"),
                    "{out} {}",
                    String::from_utf8_lossy(&result.stderr)
                );
            }
            return;
        }

        let fixture = legacy_tests::Fixture::new();
        let log = legacy_tests::Warnings::default();
        let _guard = tracing::subscriber::set_default(log.clone());
        let a = Provider::open(&fixture.0, Some("private_a"))
            .unwrap()
            .container("SARC0000");
        let b = Provider::open(&fixture.0, Some("private_b"))
            .unwrap()
            .container("SARC0000");
        for container in [&a, &b] {
            let update = Update {
                dir: container.dir.clone(),
                name: container.name.clone(),
                display: Some("private_title".into()),
                changes: vec![("private_blob".into(), Some(b"private_bytes".to_vec()))],
            };
            assert_eq!(update.submit(), S_OK);
        }
        let mut count = 0;
        let mut bytes = [0; 128];
        let out = bytes.as_mut_ptr();
        let mut block = async_tests::block();
        let mut size = 0;
        assert_eq!(
            read_blobs(null(), &a, null(), &mut count, 0, out),
            BUFFER_TOO_SMALL
        );
        assert_eq!(
            read_blobs(null(), &a, null(), &mut count, bytes.len(), out),
            S_OK
        );
        assert_eq!(read_async(null(), &a, null(), 0, &mut block), S_OK);
        // A competing registration cannot steal the label from the first result.
        assert_eq!(read_async(null(), &b, null(), 0, &mut block), E_INVALIDARG);
        assert_eq!(xasync::XAsyncGetResultSize(&mut block, &mut size), S_OK);
        assert_eq!(
            read_result(null(), &mut block, size - 1, out, &mut count),
            BUFFER_TOO_SMALL
        );
        clock(Clock::BeforeLoad);
        assert_eq!(read_result(null(), &mut block, size, out, &mut count), S_OK);
        clock(Clock::AfterLoad);
        assert_eq!(read_async(null(), &b, null(), 0, &mut block), S_OK);
        assert_eq!(
            read_result(null(), &mut block, size, out, null_mut()),
            E_INVALIDARG
        );
        assert_eq!(read_async(null(), &b, null(), 0, &mut block), S_OK);
        assert_eq!(read_result(null(), &mut block, size, out, &mut count), S_OK);
        clock(Clock::AfterSave);

        let lines = log.0.lock().unwrap();
        if std::env::var("VODKA_TRACE_SAVE_SLOTS").unwrap() == "0" {
            assert!(lines.is_empty());
            return;
        }
        for malformed in [
            "SARC000",
            "SARC00001",
            "sarc0000",
            "SARC000a",
            "SARC0000~id",
            "SARC00é",
        ] {
            assert!(slot(malformed, &a.dir).is_none());
        }
        let first = slot("SARC0000", &a.dir).unwrap().scope;
        let second = slot("SARC0000", &b.dir).unwrap().scope;
        assert_ne!(first, second);
        let expected = [
            ("commit", Some(first)),
            ("commit", Some(second)),
            ("sync_read", Some(first)),
            ("before_load", None),
            ("async_read", Some(first)),
            ("after_load", None),
            ("async_read", Some(second)),
            ("after_save", None),
        ];
        assert_eq!(lines.len(), expected.len(), "{lines:?}");
        for (i, (line, (observation, scope))) in lines.iter().zip(expected).enumerate() {
            assert!(
                line.contains(&format!("sequence={}", i + 1)) && line.contains(observation),
                "{line}"
            );
            assert!(!line.contains("private") && !line.contains("larp-legacy-"));
            assert_eq!(line.contains("SARC0000"), scope.is_some());
            assert_eq!(line.contains("scope="), scope.is_some());
            if let Some(scope) = scope {
                assert!(line.contains(&format!("scope={scope}")));
            }
        }
        COUNT.store(LIMIT - 1, Relaxed);
        assert_eq!(next(), Some(LIMIT));
        assert_eq!(next(), None);
    }
}
