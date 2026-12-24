//! Opt-in observations only. Storage and weather activity cannot confirm an
//! active slot. No paths, profile identifiers, payloads or blob names leave here.

mod detector;
pub mod events;
use super::mod_saves::{self, Image};
use detector::{Detector, Parts, Snapshot};
use std::cell::Cell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::Instant;

const LIMIT: u64 = 4096;
static TRACE: LazyLock<bool> =
    LazyLock::new(|| std::env::var("VICKI_TRACE_SAVE_SLOTS").as_deref() == Ok("1"));
static EVENTS: LazyLock<bool> =
    LazyLock::new(|| std::env::var("VICKI_EXPERIMENTAL_SAVE_EVENTS").as_deref() == Ok("1"));
static COUNT: AtomicU64 = AtomicU64::new(0);
// A result may be consumed after deletion and even recreation of its slot.
// Conservatively discard in-flight read evidence across any deletion.
// Reject queued captures across a world change. Deleting a running
// save keeps the world alive so it deliberately does not advance this epoch.
static WORLD: AtomicU64 = AtomicU64::new(0);

pub(super) fn world() -> u64 {
    WORLD.load(Relaxed)
}

pub(super) fn same_world(origin: u64, slot: Slot) -> bool {
    let t = TRACKER.lock().unwrap_or_else(|e| e.into_inner());
    world() == origin && t.detector.same_scope(slot)
}

static DELETIONS: AtomicU64 = AtomicU64::new(0);

pub(super) fn deletion_epoch() -> u64 {
    DELETIONS.load(Relaxed)
}

fn next() -> Option<u64> {
    COUNT
        .fetch_update(Relaxed, Relaxed, |n| {
            (n < LIMIT || events_enabled()).then(|| n + 1)
        })
        .ok()
        .map(|n| n + 1)
}

#[derive(Default)]
struct Tracker {
    detector: Detector,
    history: events::History,
    candidate: Option<(u64, Image)>,
    pending: Option<(u64, Image)>,
    loaded: Image,
}

impl Tracker {
    fn record(&mut self, sequence: u64) -> Snapshot {
        let state = self.detector.snapshot();
        if events_enabled() {
            let destination = state
                .destination
                .filter(|_| state.commit_seq == Some(sequence));
            self.history
                .record(state.generation, state.loaded, destination);
            self.history.publish();
        }
        state
    }
}

static TRACKER: LazyLock<Mutex<Tracker>> = LazyLock::new(Default::default);

pub(super) fn loaded_image(slot: Slot, generation: u64) -> Option<Image> {
    let t = TRACKER.lock().unwrap_or_else(|e| e.into_inner());
    let s = t.detector.snapshot();
    (s.loaded == Some(slot) && s.generation == generation).then(|| t.loaded.clone())
}

pub fn events_enabled() -> bool {
    *EVENTS
}

pub fn trace_enabled() -> bool {
    *TRACE
}

pub fn enabled() -> bool {
    trace_enabled() || events_enabled()
}

fn logging(sequence: u64) -> bool {
    trace_enabled() && sequence <= LIMIT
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
    observe(event, "vicki");
}

// Pair returns only with an entry on the same thread. A nested load drops
// the outer association rather than assigning its return to another slot.
thread_local! {
    static ENTRY: Cell<Option<(&'static str, u64)>> = const { Cell::new(None) };
}

fn observe(event: Clock, owner: &'static str) {
    if !enabled() {
        return;
    }
    let mut tracker = TRACKER.lock().unwrap_or_else(|e| e.into_inner());
    let Some(sequence) = next() else { return };
    if matches!(event, Clock::BeforeLoad | Clock::AfterLoad) {
        WORLD.fetch_add(1, Relaxed);
    }
    let (observation, entry, candidate_seq) = match event {
        Clock::BeforeLoad => {
            ENTRY.set(Some((owner, sequence)));
            (
                "before_load",
                Some(sequence),
                tracker.detector.before_load(sequence, Instant::now()),
            )
        }
        Clock::AfterLoad => {
            let entry = ENTRY
                .take()
                .filter(|(source, _)| *source == owner)
                .map(|(_, seq)| seq);
            tracker.detector.after_load(entry, Instant::now());
            ("after_load", entry, None)
        }
        Clock::AfterSave => ("after_save", None, None),
        Clock::Installed => ("clock_installed", None, None),
        Clock::Unavailable => ("clock_unavailable", None, None),
    };
    // Pin the image delivered with the actual title bytes. Never reopen a
    // path on restore, since a pending callback may outlive a slot overwrite.
    match event {
        Clock::BeforeLoad => {
            tracker.loaded = Image::Fault;
            tracker.pending = tracker.candidate.take()
                .filter(|(seq, _)| Some(*seq) == candidate_seq)
                .map(|(_, bytes)| (sequence, bytes));
        }
        Clock::AfterLoad if tracker.pending.as_ref().is_some_and(|(seq, _)| Some(*seq) == entry) => {
            if tracker.detector.snapshot().loaded.is_some() {
                tracker.loaded = tracker.pending.take().unwrap().1;
            }
        }
        _ => {}
    }
    if matches!(event, Clock::AfterSave) {
        tracker.detector.after_save();
    }
    let state = tracker.record(sequence);
    drop(tracker);
    if !logging(sequence) {
        return;
    }
    tracing::info!(
        sequence,
        observation,
        owner,
        entry,
        candidate_seq,
        generation = state.generation,
        loaded = state.loaded.as_ref().map(Slot::label),
        loaded_scope = state.loaded.map(|s| s.scope),
        destination = state.destination.as_ref().map(Slot::label),
        destination_scope = state.destination.map(|s| s.scope),
        commit_seq = state.commit_seq,
        "save-slot trace"
    );
}

#[derive(Clone)]
pub(super) struct Transfer {
    image: Image,
    epoch: u64,
    slot: Slot,
    parts: Parts,
}

pub use detector::Slot;
pub(super) fn slot(name: &str, dir: &Path) -> Option<Slot> {
    if !events_enabled() && (!trace_enabled() || COUNT.load(Relaxed) >= LIMIT) {
        return None;
    }
    let name: [u8; 8] = name.as_bytes().try_into().ok()?;
    if !name.starts_with(b"SARC") || !name[4..].iter().all(u8::is_ascii_digit) {
        return None;
    }
    // Compare exact provider roots. Only a process-local numeric label
    // leaves this table. Bound it even for requests that never complete.
    static SCOPES: LazyLock<Mutex<HashMap<PathBuf, u64>>> = LazyLock::new(Default::default);
    let root = dir.parent()?;
    let mut scopes = SCOPES.lock().unwrap_or_else(|e| e.into_inner());
    let scope = match scopes.get(root) {
        Some(&id) => id,
        None if scopes.len() < LIMIT as usize => {
            let id = scopes.len() as u64 + 1;
            scopes.insert(root.to_owned(), id);
            id
        }
        None => return None,
    };
    Some(Slot { scope, name })
}

impl Slot {
    fn label(&self) -> &str {
        std::str::from_utf8(&self.name).expect("validated ASCII slot")
    }

    pub(super) fn transfer(self, epoch: u64, blobs: &[(String, Vec<u8>)]) -> Transfer {
        let parts = Parts::classify(blobs);
        Transfer {
            image: Image::Fault,
            epoch,
            slot: self,
            parts,
        }
    }

    // Serialize mutations while the caller still owns the storage
    // lock. The caller releases that lock before invoking the log subscriber.
    pub(super) fn deleted(self) -> Option<Deletion> {
        let mut tracker = TRACKER.lock().unwrap_or_else(|e| e.into_inner());
        let sequence = next()?;
        DELETIONS.fetch_add(1, Relaxed);
        tracker.detector.deleted(self);
        let state = tracker.detector.snapshot();
        if events_enabled() {
            tracker
                .history
                .deleted(state.generation, state.loaded, self);
            tracker.history.publish();
        }
        logging(sequence).then_some(Deletion {
            sequence,
            slot: self,
            state,
        })
    }

    pub(super) fn committed(self, changes: &[(String, Option<Vec<u8>>)]) -> Option<Commit> {
        let writes_data = changes
            .iter()
            .rev()
            .find(|(name, _)| name == "Save Game Data")
            .is_some_and(|(_, data)| data.as_ref().is_some_and(|bytes| !bytes.is_empty()));
        let mut tracker = TRACKER.lock().unwrap_or_else(|e| e.into_inner());
        let sequence = next()?;
        tracker.detector.commit(sequence, self, writes_data);
        let state = tracker.record(sequence);
        logging(sequence).then_some(Commit {
            sequence,
            slot: self,
            writes_data,
            state,
        })
    }
}

pub(super) struct Deletion {
    sequence: u64,
    slot: Slot,
    state: Snapshot,
}

impl Deletion {
    pub(super) fn record(self) {
        tracing::info!(
            sequence = self.sequence,
            observation = "delete",
            scope = self.slot.scope,
            slot = self.slot.label(),
            generation = self.state.generation,
            loaded = self.state.loaded.as_ref().map(Slot::label),
            "save-slot trace"
        );
    }
}

pub(super) struct Commit {
    sequence: u64,
    slot: Slot,
    writes_data: bool,
    state: Snapshot,
}

impl Commit {
    pub(super) fn record(self) {
        let state = self.state;
        tracing::info!(
            sequence = self.sequence,
            observation = "commit",
            scope = self.slot.scope,
            slot = self.slot.label(),
            writes_data = self.writes_data,
            generation = state.generation,
            loaded = state.loaded.as_ref().map(Slot::label),
            destination = state.destination.as_ref().map(Slot::label),
            commit_seq = state.commit_seq,
            "save-slot trace"
        );
    }
}

impl Transfer {
    pub(super) fn with_image(mut self, dir: &Path) -> Self {
        if mod_saves::enabled() && self.parts.data {
            self.image = Image::load(dir);
        }
        self
    }

    pub(super) fn record(self, asynchronous: bool) {
        let mut tracker = TRACKER.lock().unwrap_or_else(|e| e.into_inner());
        let Some(sequence) = next() else { return };
        let stale = self.epoch != deletion_epoch();
        let (triple, candidate) = if stale {
            tracker.detector.after_save();
            (false, false)
        } else if asynchronous {
            tracker
                .detector
                .delivered(sequence, Instant::now(), self.slot, self.parts)
        } else {
            tracker.detector.sync_read(self.slot);
            (false, false)
        };
        tracker.candidate = candidate.then_some((sequence, self.image));
        let generation = tracker.record(sequence).generation;
        drop(tracker);
        if !logging(sequence) {
            return;
        }
        let observation = if stale {
            "stale_read"
        } else if asynchronous {
            "async_read"
        } else {
            "sync_read"
        };
        let slot = self.slot.label();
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
            generation,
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
    if !enabled() {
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
        const CHILD: &str = "VICKI_TEST_SLOT_TRACE";
        if std::env::var_os(CHILD).is_none() {
            let test = format!(
                "{}::trace_only_successful_transfers_in_the_right_scope",
                module_path!().split_once("::").unwrap().1
            );
            for (mode, experimental) in [("0", "0"), ("1", "0"), ("0", "1"), ("1", "1")] {
                let result = std::process::Command::new(std::env::current_exe().unwrap())
                    .args(["--exact", &test])
                    .env(CHILD, "1")
                    .env("VICKI_TRACE_SAVE_SLOTS", mode)
                    .env("VICKI_EXPERIMENTAL_SAVE_EVENTS", experimental)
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
        if std::env::var("VICKI_TRACE_SAVE_SLOTS").unwrap() == "0" {
            assert!(lines.is_empty());
            drop(lines);
            if events_enabled() {
                let index = events::latest();
                assert!(index > 1);
                let write = Update {
                    dir: b.dir.clone(),
                    name: b.name.clone(),
                    display: None,
                    changes: vec![("Save Game Data".into(), Some(vec![7]))],
                };
                assert_eq!(write.submit(), S_OK);
                assert_eq!(events::latest(), index + 1);
                let record = events::try_history().unwrap().get(index + 1).unwrap();
                assert!(record.loaded.is_none());
                assert_eq!(
                    record.mutation,
                    slot("SARC0000", &b.dir).map(events::Mutation::Committed)
                );
                // A legacy-only container produces one deletion even without trace logging.
                let root = b.dir.parent().unwrap();
                let legacy = root.join("SARC0014");
                std::fs::create_dir(&legacy).unwrap();
                std::fs::write(legacy.join("save"), b"old").unwrap();
                assert_eq!(delete(root, "SARC0014"), S_OK);
                assert_eq!(delete(root, "SARC0014"), S_OK);
                let deleted = events::try_history().unwrap();
                assert_eq!(deleted.last(), index + 2);
                assert_eq!(
                    deleted.get(index + 2).unwrap().mutation,
                    slot("SARC0014", &b.dir).map(events::Mutation::Deleted)
                );
                assert!(log.0.lock().unwrap().is_empty());
            } else {
                assert_eq!(COUNT.load(Relaxed), 0);
                assert!(events::try_history().is_none());
            }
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
        let names = [c"Save Game Header".as_ptr(), c"Save Game Data".as_ptr()];
        for n in [1, 1, 2] {
            assert_eq!(read_async(null(), &a, names.as_ptr(), n, &mut block), S_OK);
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
            "other=false",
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
        assert!(lines[8].contains("writes_data=true") && lines[8].contains("commit_seq=9"));
        assert!(lines[0].contains("writes_data=false") && !lines[0].contains("destination="));
        assert!(
            lines[13].contains("entry=13") && lines[13].contains("loaded=\"SARC0000\""),
            "{}",
            lines[13]
        );
        assert!(lines[13].contains(&format!("loaded_scope={first}")));
        assert!(!lines[15].contains("loaded="));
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
        drop(lines);

        // Exercise real storage commits while keeping a correlated load in
        // a different slot. Do not infer destinations from clock saves.
        for n in [1, 1, 2] {
            assert_eq!(read_async(null(), &a, names.as_ptr(), n, &mut block), S_OK);
            assert_eq!(
                read_result(
                    null(),
                    &mut block,
                    bytes.len(),
                    bytes.as_mut_ptr(),
                    &mut count
                ),
                S_OK
            );
        }
        clock(Clock::BeforeLoad);
        clock(Clock::AfterLoad);
        let target = Provider::open(&fixture.0, Some("private_a"))
            .unwrap()
            .container("SARC0002");
        let mut save = Update {
            dir: target.dir,
            name: target.name,
            display: None,
            changes: vec![("Save Game Data".into(), Some(vec![42]))],
        };
        clock(Clock::AfterSave);
        assert_eq!(save.submit(), S_OK);
        clock(Clock::AfterSave);
        let saved = TRACKER.lock().unwrap().detector.snapshot();
        assert_eq!(saved.loaded.unwrap().name, *b"SARC0000");
        assert_eq!(saved.destination.unwrap().name, *b"SARC0002");
        let seq = saved.commit_seq.unwrap();
        let committed = log.0.lock().unwrap()[(seq - 1) as usize].clone();
        for field in [
            "writes_data=true",
            "loaded=\"SARC0000\"",
            "destination=\"SARC0002\"",
        ] {
            assert!(committed.contains(field), "{committed}");
        }
        let wrong = Update {
            dir: a.dir.clone(),
            ..save.clone()
        };
        let before = COUNT.load(Relaxed);
        assert_eq!(wrong.submit(), NO_ACCESS);
        assert_eq!(COUNT.load(Relaxed), before);
        for changes in [
            vec![("Save Game Header".into(), Some(vec![1]))],
            vec![("Save Game Data".into(), Some(vec![]))],
            vec![
                ("Save Game Data".into(), Some(vec![42])),
                ("Save Game Data".into(), None),
            ],
        ] {
            save.changes = changes;
            assert_eq!(save.submit(), S_OK);
            let state = TRACKER.lock().unwrap().detector.snapshot();
            assert_eq!(state.commit_seq, Some(seq));
            assert_eq!(state.loaded, saved.loaded);
            assert_eq!(state.destination, saved.destination);
        }

        if events_enabled() {
            let history = events::try_history().unwrap();
            let last = history.last();
            let commit = history.get(last).unwrap();
            assert_eq!(
                commit.mutation,
                saved.destination.map(events::Mutation::Committed)
            );
            assert_eq!(commit.loaded, saved.loaded);
            assert_eq!(commit.generation, saved.generation);
            let load = history.get(last - 1).unwrap();
            assert_eq!(load.loaded, saved.loaded);
            assert!(load.mutation.is_none());
            assert!(history.get(last - 2).unwrap().loaded.is_none());
            let guard = TRACKER.lock().unwrap();
            assert!(events::try_history().is_none());
            drop(guard);
            let root = save.dir.parent().unwrap();
            // An invalid legacy path must not produce a deletion.
            let blocker = root.join(&save.name);
            std::fs::write(&blocker, b"keep").unwrap();
            assert_eq!(delete(root, &save.name), NO_ACCESS);
            assert_eq!(events::latest(), last);
            std::fs::remove_file(blocker).unwrap();
            assert_eq!(delete(root, &save.name), S_OK);
            assert_eq!(delete(root, &save.name), S_OK);
            assert_eq!(events::latest(), last + 1);
            let removed = events::try_history().unwrap().get(last + 1).unwrap();
            assert_eq!(removed.loaded, saved.loaded);
            assert_eq!(
                removed.mutation,
                saved.destination.map(events::Mutation::Deleted)
            );
            assert!(log.0.lock().unwrap().last().unwrap().contains("delete"));
            let mut delayed = [
                async_tests::block(),
                async_tests::block(),
                async_tests::block(),
            ];
            for (request, n) in delayed.iter_mut().zip([1, 1, 2]) {
                assert_eq!(read_async(null(), &a, names.as_ptr(), n, request), S_OK);
            }
            assert_eq!(delete(root, &a.name), S_OK);
            let history = events::try_history().unwrap();
            let last = history.last();
            let clear = history.get(last - 1).unwrap();
            assert!(clear.loaded.is_none() && clear.mutation.is_none());
            assert_eq!(clear.generation, saved.generation + 1);
            let deletion = history.get(last).unwrap();
            assert_eq!(deletion.generation, clear.generation);
            assert_eq!(
                deletion.mutation,
                saved.loaded.map(events::Mutation::Deleted)
            );
            // A reused name cannot turn pre-delete results into a new load.
            assert_eq!(update.submit(), S_OK);
            for request in &mut delayed {
                assert_eq!(
                    read_result(null(), request, bytes.len(), bytes.as_mut_ptr(), &mut count),
                    S_OK
                );
            }
            clock(Clock::BeforeLoad);
            clock(Clock::AfterLoad);
            assert!(TRACKER.lock().unwrap().detector.snapshot().loaded.is_none());
            let last = events::latest();
            COUNT.store(LIMIT, Relaxed);
            let logged = log.0.lock().unwrap().len();
            clock(Clock::BeforeLoad);
            assert_eq!(log.0.lock().unwrap().len(), logged);
            assert_eq!(events::latest(), last + 1);
            assert!(
                events::try_history()
                    .unwrap()
                    .get(last + 1)
                    .unwrap()
                    .loaded
                    .is_none()
            );
        } else {
            assert!(events::try_history().is_none());
            COUNT.store(LIMIT - 1, Relaxed);
            assert_eq!(next(), Some(LIMIT));
            assert_eq!(next(), None);
        }
    }
}
