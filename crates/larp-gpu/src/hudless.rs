//! The colour of a presented frame without the title's interface, for
//! FSR frame generation's UI exclusion (its `hudless` input), on AMD cards
//! with `LARP_FSR_HUDLESS=1` only: ported from `victory-bogdy-engine`.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, Weak};

use windows::Win32::Graphics::Direct3D12::{
    D3D12_RESOURCE_DIMENSION_TEXTURE2D, D3D12_RESOURCE_FLAG_NONE, D3D12_RESOURCE_STATE_COPY_DEST,
    ID3D12Resource,
};
use windows::core::Interface;

use crate::host::HostList;
use crate::object::This;
use crate::pipeline::host::HostPipeline;

/// The title's interface composite where the interface is no plane of the
/// present: one triangle that blends the interface target over the
/// frame's colour, the frame's last draw into the texture it presents.
/// The hashes are the shaders' content hashes (`pipeline.rs` `Shader::hash`,
/// blake3's first 16 hex digits).
pub(crate) const INTERFACE_COMPOSITE: [&str; 2] = ["0602c2384acbb3b2", "a78d088fa55aa495"];

/// Whether draws are looked at for the colour without the interface: FSR
/// frame generation is on (`crate::dlssfg`) with [`fsr_hudless`].
#[inline]
pub(crate) fn wanted() -> bool {
    fsr_hudless()
        && crate::dlssfg::generated_each() != 0
        && crate::dlssfg::running() == Some(crate::dlssfg::Generator::Fsr)
}

/// `LARP_FSR_HUDLESS=1` (off by default; AMD cards with FSR frame generation
/// only): the colour without the interface is captured for FSR, in a ring of
/// 6 textures; a copy FSR reads stays leased until the present's list has run.
pub(crate) fn fsr_hudless() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let asked = parse_switch(std::env::var("LARP_FSR_HUDLESS").ok().as_deref()) == Some(true);
        let amd = crate::vendor::selected() && crate::vendor::policy().vendor == crate::vendor::Vendor::Amd;
        let on = asked && amd;
        tracing::info!(on, asked, amd, "frame generation: colour without the interface for FSR, leased ring (LARP_FSR_HUDLESS)");
        on
    })
}

fn ring_len() -> usize {
    6
}

static HUD_HELD: Mutex<Vec<(usize, Weak<()>)>> = Mutex::new(Vec::new());

/// `LARP_FSR_HUDLESS`: a lease on `texture`, a copy handed to FSR's generation,
/// kept with what the present's list names until it has run.
pub(crate) fn hold(texture: &ID3D12Resource) -> Option<Arc<()>> {
    if !fsr_hudless() || crate::dlssfg::running() != Some(crate::dlssfg::Generator::Fsr) {
        return None;
    }
    let lease = Arc::new(());
    let mut held = lock(&HUD_HELD);
    held.retain(|(_, l)| l.strong_count() > 0);
    held.push((texture.as_raw() as usize, Arc::downgrade(&lease)));
    Some(lease)
}

/// `LARP_FSR_HUDLESS`: the pending copy `id` of a list reset without being
/// submitted is let go, so its ring texture is free at once.
pub(crate) fn cancel(id: u64) {
    if id == 0 {
        return;
    }
    let mut pending = lock(&HUD_PENDING);
    if let Some(i) = pending.iter().position(|c| c.id == id) {
        pending.swap_remove(i);
    }
}

fn parse_switch(value: Option<&str>) -> Option<bool> {
    match value?.trim() {
        "0" | "off" | "false" | "no" => Some(false),
        "1" | "on" | "true" | "yes" => Some(true),
        _ => None,
    }
}

static SHOWN: [AtomicUsize; 4] = [const { AtomicUsize::new(0) }; 4];
static SHOWN_NEXT: AtomicU32 = AtomicU32::new(0);

struct Copied {
    id: u64,
    target: usize,
    texture: ID3D12Resource,
}

static HUD_PENDING: Mutex<Vec<Copied>> = Mutex::new(Vec::new());
static HUD_SUBMITTED: Mutex<Vec<Copied>> = Mutex::new(Vec::new());
static HUD_NEXT_ID: AtomicU64 = AtomicU64::new(0);

struct HudlessTextures {
    size: [u32; 2],
    format: i32,
    textures: Vec<ID3D12Resource>,
}

static HUD_TEXTURES: Mutex<Option<HudlessTextures>> = Mutex::new(None);

static HUD_COUNTS: [AtomicU64; 7] = [const { AtomicU64::new(0) }; 7];
const HUD_COPIES: usize = 0;
const HUD_TAGGED: usize = 1;
const HUD_MISSING: usize = 2;
const HUD_COMPOSITES: usize = 3;
const HUD_AGAIN: usize = 4;
const HUD_OTHERS: usize = 5;
const HUD_BUSY: usize = 6;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// Before a draw of `pipeline` into `target` alone (no depth), with frame
/// generation: if `target` is a texture the title presents and the draw is
/// the title's interface composite ([`INTERFACE_COMPOSITE`]; `triangle`:
/// one triangle, one instance), copy the target before the draw into a
/// ring texture.
pub(crate) fn before_target_draw(list: &HostList, target: This, pipeline: &HostPipeline, triangle: bool) {
    let Some(texture) = crate::resource::host_resource(target) else { return };
    let shown = texture.as_raw() as usize;
    if !SHOWN.iter().any(|s| s.load(Ordering::Relaxed) == shown) {
        return;
    }
    let composite =
        triangle && INTERFACE_COMPOSITE.iter().all(|hash| pipeline.stages.iter().any(|s| s.shader.hash == *hash));
    if !composite {
        HUD_COUNTS[HUD_OTHERS].fetch_add(1, Ordering::Relaxed);
        return;
    }
    HUD_COUNTS[HUD_COMPOSITES].fetch_add(1, Ordering::Relaxed);
    if list.hudless() != 0 {
        HUD_COUNTS[HUD_AGAIN].fetch_add(1, Ordering::Relaxed);
        return;
    }
    let id = HUD_NEXT_ID.fetch_add(1, Ordering::Relaxed) + 1;
    let Some(host_texture) = crate::resource::host_copy(target) else { return };
    if host_texture.shape() != [1, 1, 1] {
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Ordering::Relaxed) {
            tracing::warn!("frame generation: presented texture has multiple subresources; skipping hudless copy (said once)");
        }
        return;
    }
    let Some(layout) = list.layout_of_now(&host_texture, 0) else { return };
    let Some(copy) = hudless_texture(texture, id) else { return };
    let [to, back] = crate::barriers::around(texture, crate::barriers::WHOLE, layout, crate::barriers::ACCESS_COPY_SOURCE);
    crate::barriers::record_textures(&list.list, std::slice::from_ref(&to));
    unsafe { list.list.CopyResource(&copy, texture) };
    crate::barriers::record_textures(&list.list, std::slice::from_ref(&back));
    list.keep(&copy);
    list.hold(Box::new(host_texture));
    let mut pending = lock(&HUD_PENDING);
    pending.retain(|c| id.saturating_sub(c.id) < 16);
    pending.push(Copied { id, target: shown, texture: copy });
    drop(pending);
    list.mark_hudless(id);
    HUD_COUNTS[HUD_COPIES].fetch_add(1, Ordering::Relaxed);
    static ONCE: AtomicBool = AtomicBool::new(false);
    if !ONCE.swap(true, Ordering::Relaxed) {
        let desc = unsafe { texture.GetDesc() };
        tracing::info!(
            width = desc.Width,
            height = desc.Height,
            format = desc.Format.0,
            pipeline = %pipeline.name,
            "frame generation: copying colour without the interface before interface composite (first time)"
        );
    }
}

fn hudless_texture(target: &ID3D12Resource, id: u64) -> Option<ID3D12Resource> {
    let desc = unsafe { target.GetDesc() };
    let plain = desc.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE2D
        && desc.DepthOrArraySize == 1
        && desc.MipLevels == 1
        && desc.SampleDesc.Count == 1;
    let format = crate::host::swap_format(desc.Format).filter(|_| plain)?;
    let size = [desc.Width as u32, desc.Height];
    let mut slot = lock(&HUD_TEXTURES);
    if slot.as_ref().is_none_or(|t| t.size != size || t.format != format.0) {
        let mut ours = desc;
        ours.Format = format;
        ours.Flags = D3D12_RESOURCE_FLAG_NONE;
        ours.Alignment = 0;
        let textures = (0..ring_len())
            .map(|_| crate::dlssfg::texture(&ours, D3D12_RESOURCE_STATE_COPY_DEST))
            .collect::<Option<Vec<_>>>()?;
        *slot = Some(HudlessTextures { size, format: format.0, textures });
    }
    let textures = &slot.as_ref()?.textures;
    let pending = lock(&HUD_PENDING);
    let submitted = lock(&HUD_SUBMITTED);
    let held = lock(&HUD_HELD);
    let busy = |t: &ID3D12Resource| {
        let at = t.as_raw() as usize;
        pending.iter().chain(submitted.iter()).any(|c| c.texture.as_raw() as usize == at)
            || held.iter().any(|(a, l)| *a == at && l.strong_count() > 0)
    };
    let count = textures.len();
    for i in 0..count {
        let pick = (id as usize + i) % count;
        if !busy(&textures[pick]) {
            return Some(textures[pick].clone());
        }
    }
    drop((pending, submitted, held));
    HUD_COUNTS[HUD_BUSY].fetch_add(1, Ordering::Relaxed);
    None
}

/// A host list that recorded copy `id` of the colour without the interface
/// is submitted (in submission order, before the present that follows it).
pub(crate) fn submitted(id: u64) {
    if id == 0 {
        return;
    }
    let copied = {
        let mut pending = lock(&HUD_PENDING);
        let at = pending.iter().position(|c| c.id == id);
        at.map(|i| pending.swap_remove(i))
    };
    if let Some(copied) = copied {
        let mut submitted = lock(&HUD_SUBMITTED);
        if submitted.len() >= 8 {
            submitted.remove(0);
        }
        submitted.push(copied);
    }
}

/// At a present of host texture `shown`: record it in [`SHOWN`] and take the
/// first copy submitted for it since its last present.
pub(crate) fn presented(shown: &ID3D12Resource) -> Option<ID3D12Resource> {
    let shown_addr = shown.as_raw() as usize;
    if !SHOWN.iter().any(|s| s.load(Ordering::Relaxed) == shown_addr) {
        SHOWN[SHOWN_NEXT.fetch_add(1, Ordering::Relaxed) as usize % SHOWN.len()].store(shown_addr, Ordering::Relaxed);
    }
    let mut submitted = lock(&HUD_SUBMITTED);
    let first = submitted.iter().position(|c| c.target == shown_addr).map(|i| submitted.remove(i));
    submitted.retain(|c| c.target != shown_addr);
    if first.is_some() {
        HUD_COUNTS[HUD_TAGGED].fetch_add(1, Ordering::Relaxed);
    } else if wanted() {
        HUD_COUNTS[HUD_MISSING].fetch_add(1, Ordering::Relaxed);
    }
    static REPORT: Mutex<Option<std::time::Instant>> = Mutex::new(None);
    let mut report = lock(&REPORT);
    let now = std::time::Instant::now();
    if report.is_none_or(|last| now.duration_since(last) >= std::time::Duration::from_secs(10)) {
        *report = Some(now);
        drop(report);
        let take = |n: usize| HUD_COUNTS[n].swap(0, Ordering::Relaxed);
        tracing::debug!(
            copies = take(HUD_COPIES),
            tagged = take(HUD_TAGGED),
            missing = take(HUD_MISSING),
            composites = take(HUD_COMPOSITES),
            again = take(HUD_AGAIN),
            others = take(HUD_OTHERS),
            busy = take(HUD_BUSY),
            "frame generation: hudless copies, last ten seconds"
        );
    }
    first.map(|c| c.texture)
}

#[cfg(test)]
#[test]
fn should_capture_nothing_when_the_fsr_switch_is_off() {
    assert!(!fsr_hudless());
    assert!(!wanted());
    assert_eq!(parse_switch(Some("1")), Some(true));
    assert_eq!(parse_switch(Some("off")), Some(false));
    assert_eq!(parse_switch(Some("x")), None);
}
