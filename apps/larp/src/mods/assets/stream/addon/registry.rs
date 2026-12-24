use super::{ARMED, INVALID, LONG, NAME, Pinned, REJECTED, SHORT, STREAMS, pin};
use std::{
    collections::BTreeSet,
    env,
    ffi::c_void,
    path::{Path, PathBuf},
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicU32, Ordering::Acquire},
    },
};
use vicki_mod_api::native_assets::{AssetV1, MAX_ASSETS, MAX_PER_PROVIDER, Query};

type Provider = (String, PathBuf, Query);
static PROVIDERS: Mutex<Vec<Provider>> = Mutex::new(Vec::new());
pub(super) static CATALOG: OnceLock<Catalog> = OnceLock::new();

pub(in crate::mods::assets) fn discover(name: String, folder: PathBuf, query: Query) {
    let mut providers = PROVIDERS.lock().unwrap_or_else(|e| e.into_inner());
    if providers.len() < MAX_ASSETS {
        providers.push((name, folder, query));
    } else {
        tracing::warn!(provider = %name, "mods: native asset provider limit");
    }
}

fn general() -> bool {
    env::var("VICKI_NATIVE_ASSETS").as_deref() == Ok("1")
}

fn legacy() -> bool {
    cfg!(feature = "playground-camera")
        && env::var("VICKI_PLAYGROUND_NATIVE_CRATE").as_deref() == Ok("1")
        && env::var("VICKIMOD_PLAYGROUND_AUTOMATION").as_deref() == Ok("1")
        && env::var("VICKIMOD_CORE_SAVE_PROFILE").as_deref() == Ok("7d")
        && env::var("VICKIMOD_PLAYGROUND_SESSION")
            .is_ok_and(|s| s.len() == 32 && s.bytes().all(|v| v.is_ascii_hexdigit()))
        && env::current_exe()
            .is_ok_and(|p| p.file_name().is_some_and(|n| n == "vicki-playground.exe"))
}

pub(in crate::mods::assets) fn enabled() -> bool {
    legacy()
        || (general()
            && !PROVIDERS
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .is_empty())
}

pub(super) struct Model {
    pub name: String,
    pub short: u32,
    pub key: u64,
    pub files: [Pinned; 2],
    pub state: AtomicU32,
    pub index: AtomicU32,
}

#[derive(Default)]
pub(super) struct Catalog {
    pub batches: Vec<Vec<Model>>,
    pub legacy: bool,
    rejected: BTreeSet<u64>,
}

impl Catalog {
    pub fn status(&self, key: u64) -> u32 {
        self.batches
            .iter()
            .flatten()
            .find(|m| m.key == key)
            .map(|m| m.state.load(Acquire))
            .unwrap_or_else(|| {
                if self.rejected.contains(&key) {
                    REJECTED
                } else {
                    0
                }
            })
    }

    fn available(&self, batch: &[Model], name: &str, short: u32, key: u64) -> bool {
        let Some(streams) = STREAMS.get() else {
            return false;
        };
        streams.lookup(short, 0).is_none()
            && streams.lookup(0, key).is_none()
            && !self
                .batches
                .iter()
                .flatten()
                .chain(batch)
                .any(|m| m.short == short || m.key == key || m.name == name)
    }

    fn stage(&self, provider: &str, root: &Path, assets: &[AssetV1]) -> Option<Vec<Model>> {
        if assets.is_empty()
            || self.batches.iter().map(Vec::len).sum::<usize>() + assets.len() > MAX_ASSETS
        {
            return None;
        }
        let folder = folder(root, provider)?;
        let mut batch = Vec::with_capacity(assets.len());
        for asset in assets {
            let name = asset.validate(provider)?;
            if (self.legacy && asset.model == LONG)
                || !self.available(&batch, name, asset.short, asset.model)
            {
                return None;
            }
            batch.push(model(
                &folder,
                name,
                asset.short,
                asset.model,
                asset.drawable,
                asset.archetype,
                true,
            )?);
        }
        Some(batch)
    }

    fn offer(&mut self, provider: &str, root: &Path, query: Query) {
        let mut batch = Batch::default();
        // SAFETY: directly loaded resident providers emit only synchronously.
        let offered = unsafe { query((&raw mut batch).cast(), emit) };
        if offered
            && !batch.invalid
            && let Some(models) = self.stage(provider, root, &batch.assets)
        {
            tracing::info!(
                provider,
                count = models.len(),
                "mods: native asset batch validated"
            );
            self.batches.push(models);
        } else {
            self.rejected
                .extend(batch.assets.iter().map(|a| a.model).filter(|k| *k != 0));
            tracing::warn!(provider, "mods: native asset batch rejected");
        }
    }
}

#[derive(Default)]
struct Batch {
    assets: Vec<AssetV1>,
    invalid: bool,
}

unsafe extern "system" fn emit(ctx: *mut c_void, asset: *const AssetV1) -> bool {
    // SAFETY: the synchronous provider returns the host-issued context unchanged.
    let Some(batch) = (unsafe { ctx.cast::<Batch>().as_mut() }) else {
        return false;
    };
    batch.invalid |= asset.is_null() || batch.assets.len() >= MAX_PER_PROVIDER;
    if !batch.invalid {
        // SAFETY: trusted provider supplies one readable v1 record for this call.
        batch.assets.push(unsafe { asset.read_unaligned() });
    }
    !batch.invalid
}

fn folder(mods: &Path, provider: &str) -> Option<PathBuf> {
    if provider.is_empty()
        || !provider
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
    {
        return None;
    }
    if !mods.is_absolute()
        || mods
            .components()
            .any(|c| c == std::path::Component::ParentDir)
    {
        return None;
    }
    let folder = mods.join(provider).join("native");
    for p in folder.ancestors() {
        super::regular(p, true)?;
    }
    Some(folder)
}

fn model(
    folder: &Path,
    name: &str,
    short: u32,
    key: u64,
    drawable: [u8; 32],
    archetype: [u8; 32],
    check: bool,
) -> Option<Model> {
    Some(Model {
        name: name.to_owned(),
        short,
        key,
        files: [
            pin(folder, name, "zdr", &drawable, (short, key), false)?,
            pin(folder, name, "ztyp", &archetype, (short, key), check)?,
        ],
        state: AtomicU32::new(ARMED),
        index: AtomicU32::new(INVALID),
    })
}

fn legacy_model(catalog: &Catalog) -> Option<Model> {
    let path = |k| env::var_os(k).map(PathBuf::from);
    let mods = path("LARP_MODS_DIR")?;
    let root = mods.parent()?;
    if root.file_name()? != "validation-7d"
        || mods.file_name()? != "mods"
        || path("VICKI_VALIDATION_MODS_DIR")? != mods
        || path("LARP_DATA_DIR")? != root.join("data")
        || path("VICKI_VALIDATION_DATA_DIR")? != root.join("data")
        || !catalog.available(&[], NAME, SHORT, LONG)
    {
        return None;
    }
    model(
        &folder(&mods, "vickimod")?,
        NAME,
        SHORT,
        LONG,
        digest(&env::var("VICKI_PLAYGROUND_CRATE_ZDR_SHA256").ok()?)?,
        digest(&env::var("VICKI_PLAYGROUND_CRATE_ZTYP_SHA256").ok()?)?,
        false,
    )
}

pub(super) fn digest(hex: &str) -> Option<[u8; 32]> {
    if hex.len() != 64 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut value = [0; 32];
    for (i, b) in value.iter_mut().enumerate() {
        *b = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(value)
}

pub(in crate::mods::assets) fn prepare() {
    let providers = std::mem::take(&mut *PROVIDERS.lock().unwrap_or_else(|e| e.into_inner()));
    let mut catalog = Catalog {
        legacy: legacy(),
        ..Catalog::default()
    };
    if catalog.legacy {
        if let Some(model) = legacy_model(&catalog) {
            catalog.batches.push(vec![model]);
            tracing::info!("mods: native crate pair validated");
        } else {
            catalog.rejected.insert(LONG);
            tracing::warn!("mods: native crate preflight rejected");
        }
    }
    if general() {
        for (provider, root, query) in providers {
            catalog.offer(&provider, &root, query);
        }
    }
    let active = !catalog.batches.is_empty();
    if CATALOG.set(catalog).is_ok() {
        super::PENDING.store(active, super::Release);
    }
}

#[cfg(test)]
mod tests;
