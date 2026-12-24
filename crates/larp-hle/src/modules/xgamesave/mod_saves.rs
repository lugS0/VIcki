//! Host-private data follows the title's directory rename and deletion.
//! Only a nonempty replacement of Save Game Data requests new snapshots.
use super::{Version, linked, slot_trace};
use std::{
    fs,
    io::{self, Read},
    path::Path,
    sync::{Arc, LazyLock, Mutex, mpsc},
    time::{Duration, Instant},
};

pub const MAX_BYTES: usize = 1024 * 1024;
const LIMIT: usize = 16;
const MAX_FILE: usize = LIMIT * (MAX_BYTES + 160) + 40;
const MAGIC: &[u8] = b"VICKIMS1";
const FILE: &str = "vicki.mods";
static ENABLED: LazyLock<bool> = LazyLock::new(|| {
    std::env::var("VICKI_MOD_SAVES").as_deref() == Ok("1") && slot_trace::events_enabled()
});
static STRICT: LazyLock<bool> =
    LazyLock::new(|| enabled() && std::env::var("VICKI_STRICT_MOD_SAVES").as_deref() == Ok("1"));
pub fn enabled() -> bool {
    *ENABLED
}

struct Request {
    slot: [u8; 8],
    reply: mpsc::SyncSender<Option<Vec<u8>>>,
}
struct Provider {
    id: String,
    schema: u32,
    tx: mpsc::SyncSender<Request>,
}

impl Provider {
    fn new(
        id: String,
        schema: u32,
        capture: impl Fn([u8; 8]) -> Option<Vec<u8>> + Send + 'static,
    ) -> io::Result<Self> {
        let (tx, rx) = mpsc::sync_channel::<Request>(1);
        std::thread::Builder::new()
            .name("mod-save".into())
            .spawn(move || {
                while let Ok(job) = rx.recv() {
                    let _ = job.reply.send(capture(job.slot));
                }
            })?;
        Ok(Self { id, schema, tx })
    }
}
static REGISTRY: Mutex<Option<Vec<Provider>>> = Mutex::new(None);
pub fn start() {
    if enabled() {
        *REGISTRY.lock().unwrap() = Some(Vec::new());
    }
}
pub fn stop() {
    *REGISTRY.lock().unwrap() = None;
}

pub fn register(
    id: &str,
    schema: u32,
    capture: impl Fn([u8; 8]) -> Option<Vec<u8>> + Send + 'static,
) -> bool {
    let mut guard = REGISTRY.lock().unwrap();
    let Some(list) = guard.as_mut() else {
        return false;
    };
    if schema == 0
        || id.is_empty()
        || id.len() > 96
        || list.len() >= LIMIT
        || list.iter().any(|p| p.id == id)
    {
        return false;
    }
    let Ok(provider) = Provider::new(id.to_owned(), schema, capture) else {
        return false;
    };
    list.push(provider);
    true
}

fn warning(id: &str, strict: bool) {
    let marker = if strict {
        "VICKI_MOD_SAVE_BLOCKED"
    } else {
        "VICKI_MOD_SAVE_WARNING"
    };
    tracing::warn!(plugin = id, "{marker}");
    eprintln!("{marker} {id}");
}

fn collect(
    providers: &[Provider],
    slot: [u8; 8],
    strict: bool,
    budget: Duration,
) -> Result<Vec<u8>, ()> {
    let deadline = Instant::now() + budget;
    let pending: Vec<_> = providers
        .iter()
        .map(|p| {
            let (reply, rx) = mpsc::sync_channel(1);
            let _ = p.tx.try_send(Request { slot, reply });
            (p, rx)
        })
        .collect();
    let mut bytes = MAGIC.to_vec();
    bytes.push(providers.len() as u8);
    for (p, rx) in pending {
        let data = rx
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .ok()
            .flatten()
            .filter(|v| !v.is_empty() && v.len() <= MAX_BYTES);
        if data.is_none() {
            warning(&p.id, strict);
            if strict {
                return Err(());
            }
        }
        let data = data.unwrap_or_default();
        bytes.push(p.id.len() as u8);
        bytes.extend(p.id.as_bytes());
        bytes.extend(p.schema.to_le_bytes());
        bytes.extend((data.len() as u32).to_le_bytes());
        bytes.extend(checksum(p.id.as_bytes(), p.schema, &data).as_bytes());
        bytes.extend(data);
    }
    Ok(bytes)
}

fn checksum(id: &[u8], schema: u32, data: &[u8]) -> blake3::Hash {
    blake3::Hasher::new()
        .update(id)
        .update(&schema.to_le_bytes())
        .update(data)
        .finalize()
}

// A missing file means the slot predates participation. An empty file is a
// failure sentinel. Neither an invalid entry nor an old schema means "new".
#[derive(Clone, Default)]
pub(super) enum Image {
    #[default]
    Fault,
    New,
    Bytes(Arc<Vec<u8>>),
}
impl Image {
    pub(super) fn load(dir: &Path) -> Self {
        let path = dir.join(FILE);
        match fs::symlink_metadata(&path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Self::New,
            Ok(m) if !linked(&m) && m.is_file() && m.len() <= MAX_FILE as u64 => (),
            _ => return Self::Fault,
        }
        let mut bytes = Vec::new();
        match fs::File::open(path).and_then(|f| f.take(MAX_FILE as u64 + 1).read_to_end(&mut bytes))
        {
            Ok(1..=MAX_FILE) => Self::Bytes(Arc::new(bytes)),
            _ => Self::Fault,
        }
    }
    fn get(&self, id: &str, schema: u32) -> Option<&[u8]> {
        let mut data = match self {
            Self::Fault => return None,
            Self::New => return Some(&[]),
            Self::Bytes(bytes) => bytes.strip_prefix(MAGIC)?,
        };
        let mut found = None;
        let (&count, rest) = data.split_first()?;
        if !(1..=LIMIT).contains(&(count as usize)) {
            return None;
        }
        data = rest;
        for _ in 0..count {
            let (&n, rest) = data.split_first()?;
            let (key, rest) = rest.split_at_checked(n as usize)?;
            let (head, rest) = rest.split_at_checked(40)?;
            let version = u32::from_le_bytes(head[..4].try_into().ok()?);
            let len = u32::from_le_bytes(head[4..8].try_into().ok()?) as usize;
            if !(1..=96).contains(&n) || version == 0 || len > MAX_BYTES {
                return None;
            }
            let (value, rest) = rest.split_at_checked(len)?;
            if head[8..] != checksum(key, version, value).as_bytes()[..] {
                return None;
            }
            if key == id.as_bytes() {
                if found.is_some() || version != schema || value.is_empty() {
                    return None;
                }
                found = Some(value);
            }
            data = rest;
        }
        data.is_empty().then_some(found.unwrap_or_default())
    }
}

pub fn restore(slot: slot_trace::Slot, generation: u64, id: &str, schema: u32) -> Option<Vec<u8>> {
    let image = slot_trace::loaded_image(slot, generation)?;
    let data = image.get(id, schema);
    if data.is_none() {
        warning(id, false)
    }
    data.map(<[u8]>::to_vec)
}

pub(super) fn prepare(
    origin: u64,
    dir: &Path,
    name: &str,
    current: Option<&Version>,
    changes: &[(String, Option<Vec<u8>>)],
) -> Result<Option<Vec<u8>>, ()> {
    let Ok(slot) = <[u8; 8]>::try_from(name.as_bytes()) else {
        return Ok(None);
    };
    if !slot.starts_with(b"SARC") || !slot[4..].iter().all(u8::is_ascii_digit) {
        return Ok(None);
    }
    let Some((_, change)) = changes.iter().rev().find(|(n, _)| n == "Save Game Data") else {
        return match current.map(|v| Image::load(&v.dir)) {
            Some(Image::Bytes(b)) => Ok(Some(Arc::unwrap_or_clone(b))),
            Some(Image::Fault) => {
                warning("storage", *STRICT);
                if *STRICT {
                    Err(())
                } else {
                    Ok(Some(Vec::new()))
                }
            }
            _ => Ok(None),
        };
    };
    if change.as_ref().is_none_or(Vec::is_empty) {
        return Ok(None);
    }
    let registry = REGISTRY.lock().unwrap();
    let Some(providers) = registry.as_ref().filter(|p| !p.is_empty()) else {
        return Ok(None);
    };
    let consistent =
        || slot_trace::slot(name, dir).is_some_and(|s| slot_trace::same_world(origin, s));
    if consistent() {
        let image = collect(providers, slot, *STRICT, Duration::from_millis(500))?;
        if consistent() {
            return Ok(Some(image));
        }
    }
    warning("world-changed", *STRICT);
    if *STRICT {
        Err(())
    } else {
        Ok(Some(Vec::new()))
    }
}

pub(super) fn stage(
    dir: &Path,
    bytes: &[u8],
    write: impl Fn(&[u8]) -> io::Result<()>,
) -> io::Result<()> {
    if let Err(err) = write(bytes) {
        warning("storage", *STRICT);
        if *STRICT {
            return Err(err);
        }
        // Truncate even a partially written payload before the version rename.
        if let Err(e) = fs::File::create(dir.join(FILE)).and_then(|f| f.sync_all()) {
            // Without a sentinel the game can still save if no file was created.
            if dir.join(FILE).try_exists()? {
                return Err(e);
            }
        }
    }
    Ok(())
}
pub(super) const FILENAME: &str = FILE;

#[cfg(test)]
mod tests {
    use super::super::{
        NO_ACCESS, Provider as Game, S_OK, Update, current, delete, legacy_tests::Fixture, read,
    };
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};

    #[test]
    fn private_snapshots_follow_only_game_data() {
        let key = "VICKI_TEST_MOD_SAVE";
        if std::env::var_os(key).is_none() {
            for strict in ["0", "1"] {
                let name = format!(
                    "{}::private_snapshots_follow_only_game_data",
                    module_path!().split_once("::").unwrap().1
                );
                let result = std::process::Command::new(std::env::current_exe().unwrap())
                    .args(["--exact", &name])
                    .env(key, "1")
                    .env("VICKI_MOD_SAVES", "1")
                    .env("VICKI_EXPERIMENTAL_SAVE_EVENTS", "1")
                    .env("VICKI_STRICT_MOD_SAVES", strict)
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
        let fixture = Fixture::new();
        let c = Game::open(&fixture.0, Some("one"))
            .unwrap()
            .container("SARC0002");
        let mut update = Update {
            dir: c.dir.clone(),
            name: c.name.clone(),
            display: None,
            changes: vec![("Save Game Data".into(), Some(vec![7]))],
        };
        let image = || Image::load(&current(&c.dir).unwrap().unwrap().dir);
        assert_eq!(update.submit(), S_OK);
        assert_eq!(image().get("first", 1), Some([].as_slice()));
        start();
        let calls = Arc::new(AtomicUsize::default());
        let count = calls.clone();
        assert!(register("first", 1, move |slot| {
            assert_eq!(&slot, b"SARC0002");
            Some(vec![count.fetch_add(1, SeqCst) as u8])
        }));
        assert!(!register("first", 1, |_| None));
        assert!(!register("bad", 0, |_| None));
        assert!(register("second", 2, |_| Some(vec![8])));
        assert_eq!(update.submit(), S_OK);
        let first = image();
        assert_eq!(first.get("first", 1), Some([0].as_slice()));
        assert_eq!(first.get("second", 2), Some([8].as_slice()));
        assert_eq!(first.get("second", 1), None);
        assert_eq!(
            read(&c, None).unwrap(),
            [("Save Game Data".into(), vec![7])]
        );
        update.changes = vec![("Save Game Header".into(), Some(vec![3]))];
        assert_eq!(update.submit(), S_OK);
        assert_eq!(calls.load(SeqCst), 1);
        assert_eq!(image().get("first", 1), Some([0].as_slice()));
        assert!(register("failed", 1, |_| None));
        update.changes = vec![("Save Game Data".into(), Some(vec![9]))];
        let before = current(&c.dir).unwrap().unwrap().dir;
        let slot = slot_trace::slot(&c.name, &c.dir).unwrap();
        let transfer = |full: bool| {
            let mut blobs = vec![("Save Game Header".to_owned(), vec![3])];
            if full {
                blobs.push(("Save Game Data".to_owned(), vec![7]))
            }
            slot.transfer(slot_trace::deletion_epoch(), &blobs)
                .with_image(&before)
                .record(true);
        };
        transfer(false);
        transfer(false);
        transfer(true);
        slot_trace::clock(slot_trace::Clock::BeforeLoad);
        slot_trace::clock(slot_trace::Clock::AfterLoad);
        let generation = slot_trace::events::try_history()
            .unwrap()
            .get(slot_trace::events::latest())
            .unwrap()
            .generation;
        if *STRICT {
            assert_eq!(update.submit(), NO_ACCESS);
            assert_eq!(current(&c.dir).unwrap().unwrap().dir, before);
            assert_eq!(read(&c, None).unwrap()[0].1, [7]);
        } else {
            assert_eq!(update.submit(), S_OK);
            assert_eq!(read(&c, None).unwrap()[0].1, [9]);
            assert_eq!(image().get("first", 1), Some([1].as_slice()));
            assert_eq!(image().get("failed", 1), None);
        }
        assert_eq!(restore(slot, generation, "first", 1), Some(vec![0]));
        assert_eq!(restore(slot, generation + 1, "first", 1), None);
        let old = current(&c.dir).unwrap().unwrap().dir;
        assert_eq!(delete(c.dir.parent().unwrap(), &c.name), S_OK);
        assert!(!old.join(FILE).exists());
        assert_eq!(restore(slot, generation, "first", 1), None);
        stop();
        assert_eq!(update.submit(), S_OK);
        assert_eq!(image().get("first", 1), Some([].as_slice()));
    }

    #[test]
    fn timeout_and_invalid_frames_do_not_reuse_data() {
        let (release, wait) = mpsc::channel();
        let p = Provider::new("slow".into(), 1, move |_| wait.recv().ok()).unwrap();
        let bytes = collect(&[p], *b"SARC0000", false, Duration::from_millis(5)).unwrap();
        let _ = release.send(vec![42]);
        assert!(Image::Bytes(Arc::new(bytes)).get("slow", 1).is_none());
        let ok = Provider::new("ok".into(), 1, |_| Some(vec![1, 2])).unwrap();
        let mut good = collect(&[ok], *b"SARC0001", true, Duration::from_secs(2)).unwrap();
        for n in 0..good.len() {
            assert!(
                Image::Bytes(Arc::new(good[..n].to_vec()))
                    .get("ok", 1)
                    .is_none()
            );
        }
        *good.last_mut().unwrap() ^= 1;
        assert!(Image::Bytes(Arc::new(good)).get("ok", 1).is_none());
    }
}
