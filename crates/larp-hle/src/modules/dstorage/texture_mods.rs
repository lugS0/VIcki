//! Optional native providers for fixed-size texture pool ranges.
//! Providers run once per file open. Workers only read immutable host memory.
use super::{File, basename};
use std::{ffi::c_void, os::windows::io::AsRawHandle, sync::OnceLock};
use windows_sys::Win32::System::LibraryLoader::GetProcAddress;

type Emit = unsafe extern "system" fn(*mut c_void, u64, *const u8, usize) -> bool;
type Query = unsafe extern "system" fn(*const u8, usize, *mut c_void, *mut c_void, Emit) -> bool;
const MAX_RANGES: usize = 8192;
const MAX_BYTES: usize = 64 * 1024 * 1024;

pub struct Provider {
    name: String,
    query: Query,
}

static PROVIDERS: OnceLock<Vec<Provider>> = OnceLock::new();

impl Provider {
    /// Discover the optional export on a directly loaded native mod.
    ///
    /// # Safety
    /// The module must remain loaded for the process lifetime. Its export must
    /// conform to docs/texture-mods.md, including synchronous emission and
    /// thread safety across simultaneous opens.
    pub unsafe fn discover(module: *mut c_void, name: String) -> Option<Self> {
        let export = unsafe { GetProcAddress(module, c"vodka_texture_ranges_v1".as_ptr().cast()) }?;
        // SAFETY: the versioned export specifies the exact calling convention.
        let query = unsafe { std::mem::transmute::<_, Query>(export) };
        tracing::info!(provider = %name, "dstorage: registered texture provider");
        Some(Self { name, query })
    }
}

/// Publish the mod loader's ordered list before the title starts.
pub fn install(providers: Vec<Provider>) {
    if !providers.is_empty() && PROVIDERS.set(providers).is_err() {
        tracing::warn!("dstorage: texture providers already installed");
    }
}

struct Range {
    at: u64,
    bytes: Vec<u8>,
}
impl Range {
    fn end(&self) -> u64 {
        self.at + self.bytes.len() as u64
    }
}

#[derive(Default)]
pub(super) struct Overlay(Vec<Range>);

impl Overlay {
    pub(super) fn apply(&self, offset: u64, out: &mut [u8]) {
        if self.0.is_empty() || out.is_empty() {
            return;
        }
        let end = offset.saturating_add(out.len() as u64);
        let first = self.0.partition_point(|r| r.end() <= offset);
        for r in &self.0[first..] {
            if r.at >= end {
                break;
            }
            let start = r.at.max(offset);
            let dst = (start - offset) as usize;
            let src = (start - r.at) as usize;
            let n = (r.end().min(end) - start) as usize;
            out[dst..dst + n].copy_from_slice(&r.bytes[src..src + n]);
        }
    }
}

struct Batch {
    length: u64,
    remaining: usize,
    slots: usize,
    ranges: Vec<Range>,
    invalid: bool,
}

unsafe extern "system" fn emit(ctx: *mut c_void, at: u64, data: *const u8, len: usize) -> bool {
    // SAFETY: the provider must return the context unchanged during query.
    let b = unsafe { &mut *ctx.cast::<Batch>() };
    if b.invalid
        || data.is_null()
        || len == 0
        || len > b.remaining
        || b.ranges.len() >= b.slots
        || at.checked_add(len as u64).is_none_or(|end| end > b.length)
    {
        b.invalid = true;
        return false;
    }
    let mut bytes = Vec::new();
    if bytes.try_reserve_exact(len).is_err() || b.ranges.try_reserve(1).is_err() {
        b.invalid = true;
        return false;
    }
    // SAFETY: the provider lends readable bytes until emit returns.
    bytes.extend_from_slice(unsafe { std::slice::from_raw_parts(data, len) });
    b.ranges.push(Range { at, bytes });
    b.remaining -= len;
    true
}

pub(super) fn attach(file: &mut File, name: &str) {
    if let Some(providers) = PROVIDERS.get() {
        collect(file, name, providers);
    }
}

fn collect(file: &mut File, name: &str, providers: &[Provider]) {
    if !name
        .rsplit_once('.')
        .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("ttpf"))
    {
        return;
    }
    let Some(length) = file.length else { return };
    let archive = basename(name);
    let mut remaining = MAX_BYTES;
    let mut accepted: Vec<Range> = Vec::new();
    for provider in providers {
        // A provider may seek. Give it a separate read-only file position.
        let Some(reader) = file.reopen() else { break };
        let mut batch = Batch {
            length,
            remaining,
            slots: MAX_RANGES - accepted.len(),
            ranges: Vec::new(),
            invalid: false,
        };
        // SAFETY: the loader keeps the DLL resident. All arguments are borrowed
        // only for this call. No scheduler, file cache or provider lock is held.
        let offered = unsafe {
            (provider.query)(
                name.as_ptr(),
                name.len(),
                reader.as_raw_handle(),
                (&raw mut batch).cast(),
                emit,
            )
        };
        if batch.invalid {
            tracing::warn!(archive, provider = %provider.name, "dstorage: rejected invalid texture ranges");
            continue;
        }
        if !offered || batch.ranges.is_empty() {
            continue;
        }
        // Commit atomically per provider. Earlier providers win on overlap.
        batch.ranges.sort_unstable_by_key(|r| r.at);
        if batch.ranges.windows(2).any(|w| w[0].end() > w[1].at)
            || batch.ranges.iter().any(|r| {
                accepted
                    .get(accepted.partition_point(|p| p.end() <= r.at))
                    .is_some_and(|p| p.at < r.end())
            })
        {
            tracing::warn!(archive, provider = %provider.name, "dstorage: rejected overlapping texture ranges");
            continue;
        }
        tracing::info!(archive, provider = %provider.name, ranges = batch.ranges.len(),
            bytes = remaining - batch.remaining, "dstorage: texture ranges active");
        accepted.extend(batch.ranges);
        accepted.sort_unstable_by_key(|r| r.at);
        remaining = batch.remaining;
    }
    if !accepted.is_empty() {
        // Disk keys describe the stock file. The RAM cache already uses a
        // unique generation for each open, including these immutable ranges.
        file.id = None;
        file.textures = Overlay(accepted);
    }
}

#[cfg(test)]
mod tests;
