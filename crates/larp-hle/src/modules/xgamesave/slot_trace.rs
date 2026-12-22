//! Opt-in observations only. Storage and weather activity cannot confirm an
//! active slot. No paths, profile identifiers, payloads or blob names leave here.

mod detector;
use detector::{Detector, Parts};
use std::cell::Cell;
use std::hash::{BuildHasher, RandomState};
use std::path::Path;
use std::sync::LazyLock;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::time::Instant;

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

static DETECTOR: LazyLock<Mutex<Detector>> = LazyLock::new(Default::default);

pub fn enabled() -> bool {
    *ENABLED
}

#[derive(Clone, Copy)]
pub enum Clock {
    BeforeLoad,
    AfterLoad,
    AfterSave,
    Installed,
    Unavailable,
}

pub extern "system" fn core_clock(code: u32) {
    let event = match code {
        4 => Clock::AfterSave,
        5 => Clock::BeforeLoad,
        6 => Clock::AfterLoad,
        8 => Clock::Installed,
        9 => Clock::Unavailable,
        _ => return,
    };
    observe(event, "core");
}

pub fn clock(event: Clock) {
    observe(event, "vodka");
}

// Pair returns only with an entry on the same thread. A nested load drops
// the outer association rather than assigning its return to another slot.
thread_local! {
    static ENTRY: Cell<Option<u32>> = const { Cell::new(None) };
}

fn observe(event: Clock, owner: &'static str) {
    if !enabled() {
        return;
    }
    let mut detector = DETECTOR.lock().unwrap_or_else(|e| e.into_inner());
    let Some(sequence) = next() else { return };
    let (observation, entry, candidate_seq) = match event {
        Clock::BeforeLoad => {
            ENTRY.set(Some(sequence));
            (
                "before_load",
                Some(sequence),
                detector.before_load(Instant::now()),
            )
        }
        Clock::AfterLoad => ("after_load", ENTRY.take(), None),
        Clock::AfterSave => ("after_save", None, None),
        Clock::Installed => ("clock_installed", None, None),
        Clock::Unavailable => ("clock_unavailable", None, None),
    };
    if matches!(event, Clock::AfterLoad | Clock::AfterSave) {
        detector.reset();
    }
    drop(detector);
    tracing::info!(
        sequence,
        observation,
        owner,
        entry,
        candidate_seq,
        "save-slot trace"
    );
}

#[derive(Clone, Copy)]
pub(super) struct Transfer {
    slot: Slot,
    parts: Parts,
}

pub(super) use detector::Slot;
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
    pub(super) fn transfer(self, blobs: &[(String, Vec<u8>)]) -> Transfer {
        let parts = Parts::classify(blobs.iter().map(|(name, _)| name.as_str()));
        Transfer { slot: self, parts }
    }

    pub(super) fn committed(self) {
        let mut detector = DETECTOR.lock().unwrap_or_else(|e| e.into_inner());
        let Some(sequence) = next() else { return };
        detector.reset();
        drop(detector);
        let slot = std::str::from_utf8(&self.name).expect("validated ASCII slot");
        tracing::info!(
            sequence,
            observation = "commit",
            scope = self.scope,
            slot,
            "save-slot trace"
        );
    }
}

impl Transfer {
    pub(super) fn record(self, asynchronous: bool) {
        let mut detector = DETECTOR.lock().unwrap_or_else(|e| e.into_inner());
        let Some(sequence) = next() else { return };
        let (triple, candidate) = if asynchronous {
            detector.delivered(sequence, Instant::now(), self.slot, self.parts)
        } else {
            detector.reset();
            (false, false)
        };
        drop(detector);
        let observation = if asynchronous {
            "async_read"
        } else {
            "sync_read"
        };
        let slot = std::str::from_utf8(&self.slot.name).expect("validated ASCII slot");
        let Parts {
            header,
            data,
            other,
        } = self.parts;
        tracing::info!(
            sequence,
            observation,
            scope = self.slot.scope,
            slot,
            header,
            data,
            other,
            triple,
            candidate,
            "save-slot trace"
        );
    }

    pub(super) fn copied(self) {
        COPIED.set(Some(self));
    }
}

thread_local! {
    static COPIED: Cell<Option<Transfer>> = const { Cell::new(None) };
}

/// The result provider copies synchronously on the consuming thread, which
/// may differ from the requesting thread. Carry the label only across this
/// call so failed pointer fixups or count writes produce no observation.
/// A block address can already belong to a new request by the time we return.
pub(super) fn capture<T>(take: impl FnOnce() -> T) -> (T, Option<Transfer>) {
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
        drop(lines);
        let update = Update {
            dir: a.dir.clone(),
            name: a.name.clone(),
            display: None,
            changes: vec![
                ("Save Game Header".into(), Some(vec![1])),
                ("Save Game Data".into(), Some(vec![2])),
            ],
        };
        assert_eq!(update.submit(), S_OK);
        let mut bytes = [0; 512];
        for _ in 0..3 {
            assert_eq!(read_async(null(), &a, null(), 0, &mut block), S_OK);
            assert_eq!(xasync::XAsyncGetResultSize(&mut block, &mut size), S_OK);
            assert!(size <= bytes.len());
            assert_eq!(
                read_result(null(), &mut block, size, bytes.as_mut_ptr(), &mut count),
                S_OK
            );
        }
        core_clock(5);
        core_clock(6);
        core_clock(5);
        core_clock(6);
        core_clock(4);
        core_clock(8);
        core_clock(9);
        core_clock(88);
        let lines = log.0.lock().unwrap();
        assert_eq!(lines.len(), 19, "{lines:?}");
        for field in [
            "header=true",
            "data=true",
            "other=true",
            "triple=true",
            "candidate=true",
        ] {
            assert!(lines[11].contains(field), "{}", lines[11]);
        }
        assert!(
            lines[12].contains("candidate_seq=12") && lines[12].contains("entry=13"),
            "{}",
            lines[12]
        );
        assert!(lines[13].contains("entry=13"));
        assert!(!lines[14].contains("candidate_seq="));
        assert!(lines[15].contains("entry=15"));
        assert!(lines[16].contains("after_save"));
        assert!(lines[17].contains("clock_installed"));
        assert!(lines[18].contains("clock_unavailable"));
        assert!(lines[12..].iter().all(|s| s.contains("core")));
        assert!(
            lines
                .iter()
                .all(|s| !s.contains("private") && !s.contains("Save Game"))
        );
        COUNT.store(LIMIT - 1, Relaxed);
        assert_eq!(next(), Some(LIMIT));
        assert_eq!(next(), None);
    }
}
