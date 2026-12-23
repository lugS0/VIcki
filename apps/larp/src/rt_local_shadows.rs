//! Title hooks for RT local shadow atlas unpack and secondary-pass composite.
//! Ported from PengVIn `rt_local_shadows.rs`.
//! Default ON; set `LARP_RT_LOCAL_SHADOWS_COMPOSITE=0` or `off` to disable.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, AtomicUsize, Ordering};

use larp_gpu::rt_shadows::{Ask, Recorded, Secondary};

const EPILOGUE_AT: usize = 0x142_bf50;
const EPILOGUE: [u8; 18] = [
    0x90, 0x48, 0x83, 0xc4, 0x78, 0x5b, 0x5d, 0x5f, 0x5e, 0x41, 0x5c, 0x41, 0x5d, 0x41, 0x5e, 0x41,
    0x5f, 0xc3,
];
const PICK_AT: usize = 0x50d_09ad;
const PICK: [u8; 17] = [
    0x4c, 0x0f, 0x45, 0xc0, 0x8b, 0x05, 0x75, 0x81, 0xd3, 0x01, 0x4d, 0x8b, 0x30, 0x48, 0x8b, 0x04,
    0xc2,
];
const SCENE_READY_AT: usize = 0x049_be10;
const RT_SHADOWS_ENABLED: usize = 0x8d5_9c29;
const TRACE_PAIRING: usize = 0x6b5_3208;
const TARGET_INDEX: usize = 0x8d4_2238;
const BANKED: usize = 0x8d4_2090;
const TRACE_RESOLVE: usize = 0x8d4_1ff0;
const CRT_TLS_INDEX: usize = 0x6e0_8b2c;
const CONTEXT_LIST: usize = 0x127c8;
const SECONDARY_PASS: usize = 0x8d7_aae0;
const BANKED_FORMAT2A: usize = 0x8d4_20b0;
const DENOISE_FORMAT2A: usize = 0x8d4_20d0;
const RT_RESOLVE: usize = 0x8d4_2080;

static BASE: AtomicUsize = AtomicUsize::new(0);
static UNPACKED: AtomicU8 = AtomicU8::new(0);
static COMPOSITED: AtomicU8 = AtomicU8::new(0);
static SEEN: OnceLock<()> = OnceLock::new();

unsafe fn resource(target: usize) -> usize {
    if target == 0 {
        return 0;
    }
    unsafe {
        let texture = *((target + 8) as *const usize);
        if texture == 0 { 0 } else { *((texture + 0x20) as *const usize) }
    }
}

extern "system" fn denoised(context: usize) {
    let base = BASE.load(Ordering::Acquire);
    let recorded = unsafe {
        let list = *((context + CONTEXT_LIST) as *const usize);
        let index = *((base + TARGET_INDEX) as *const u32) as usize;
        let layer = *((base + SECONDARY_PASS) as *const u8);
        if list == 0 || index >= 2 {
            Recorded::Nothing
        } else {
            let packed = resource(*((base + BANKED + index * 8) as *const usize));
            let target = resource(*((base + TRACE_RESOLVE) as *const usize));
            let secondary = (layer & 1 != 0)
                .then(|| Secondary {
                    product: false,
                    primary_map: resource(*((base + BANKED_FORMAT2A + index * 8) as *const usize)),
                    secondary_map: resource(*((base + DENOISE_FORMAT2A) as *const usize)),
                    secondary_atlas: resource(*((base + RT_RESOLVE) as *const usize)),
                })
                .filter(|s| s.primary_map != 0 && s.secondary_map != 0 && s.secondary_atlas != 0);
            if packed == 0 || target == 0 {
                Recorded::Nothing
            } else {
                larp_gpu::rt_shadows::record_for_hook(&Ask { list, packed, target, secondary })
            }
        }
    };
    UNPACKED.store(u8::from(recorded != Recorded::Nothing), Ordering::Release);
    COMPOSITED.store(u8::from(recorded == Recorded::Composited), Ordering::Release);
    if recorded != Recorded::Nothing && SEEN.set(()).is_ok() {
        tracing::info!(?recorded, "RT local shadow unpack/composite active");
    }
}

#[derive(Default)]
struct Code {
    bytes: Vec<u8>,
    jumps: Vec<(usize, &'static str)>,
    labels: Vec<(usize, &'static str)>,
}

impl Code {
    fn put(&mut self, bytes: &[u8]) -> &mut Self {
        self.bytes.extend_from_slice(bytes);
        self
    }
    fn mov_rax(&mut self, value: u64) -> &mut Self {
        self.put(&[0x48, 0xb8]).put(&value.to_le_bytes())
    }
    fn cmp_rax_byte_zero(&mut self) -> &mut Self {
        self.put(&[0x80, 0x38, 0x00])
    }
    fn jump(&mut self, opcode: u8, to: &'static str) -> &mut Self {
        self.put(&[opcode, 0]);
        self.jumps.push((self.bytes.len() - 1, to));
        self
    }
    fn label(&mut self, name: &'static str) -> &mut Self {
        self.labels.push((self.bytes.len(), name));
        self
    }
    fn finish(mut self) -> Vec<u8> {
        for &(at, to) in &self.jumps {
            let (target, _) = *self.labels.iter().find(|(_, n)| *n == to).expect("label");
            self.bytes[at] = i8::try_from(target as isize - (at as isize + 1)).expect("rel8") as u8;
        }
        self.bytes
    }
}

fn bind_stub(enabled: u64, pairing: u64, unpacked: u64, composited: u64, denoise_format2a: u64, tls_index: u64) -> Vec<u8> {
    let mut c = Code::default();
    c.put(&[0x4d, 0x89, 0xc6])
        .put(&[0x4c, 0x0f, 0x45, 0xc0])
        .mov_rax(enabled)
        .cmp_rax_byte_zero()
        .jump(0x74, "load")
        .mov_rax(pairing)
        .cmp_rax_byte_zero()
        .jump(0x75, "load")
        .mov_rax(unpacked)
        .cmp_rax_byte_zero()
        .jump(0x74, "load")
        .put(&[0x4d, 0x89, 0xf0])
        .mov_rax(composited)
        .cmp_rax_byte_zero()
        .jump(0x74, "load")
        .mov_rax(denoise_format2a)
        .put(&[0x48, 0x8b, 0x00])
        .put(&[0x48, 0x85, 0xc0])
        .jump(0x74, "load")
        .put(&[0x49, 0x89, 0xc7])
        .label("load")
        .mov_rax(tls_index)
        .put(&[0x8b, 0x00])
        .put(&[0x4d, 0x8b, 0x30])
        .put(&[0x48, 0x8b, 0x04, 0xc2])
        .put(&[0xc3]);
    c.finish()
}

fn epilogue_stub(secondary: u64, enabled: u64, pairing: u64, hook: u64) -> Vec<u8> {
    let mut c = Code::default();
    c.put(&[0x50])
        .mov_rax(secondary)
        .put(&[0x0f, 0xb6, 0x00])
        .put(&[0x83, 0xe0, 0x01])
        .put(&[0x40, 0x38, 0xe8])
        .jump(0x75, "restore")
        .mov_rax(enabled)
        .cmp_rax_byte_zero()
        .jump(0x74, "restore")
        .mov_rax(pairing)
        .cmp_rax_byte_zero()
        .jump(0x75, "restore")
        .put(&[0x48, 0x89, 0xf1])
        .put(&[0x48, 0x83, 0xec, 0x28])
        .mov_rax(hook)
        .put(&[0xff, 0xd0])
        .put(&[0x48, 0x83, 0xc4, 0x28])
        .label("restore")
        .put(&[0x58])
        .put(&EPILOGUE[1..]);
    c.finish()
}

fn enabled() -> bool {
    !std::env::var("LARP_RT_LOCAL_SHADOWS_COMPOSITE").is_ok_and(|v| {
        matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no")
    })
}

pub unsafe fn install(base: usize, size: usize) {
    if !enabled() {
        tracing::info!("rt_local_shadows: disabled (LARP_RT_LOCAL_SHADOWS_COMPOSITE=0)");
        return;
    }
    let check = |at: usize, bytes: &[u8]| {
        at.checked_add(bytes.len()).is_some_and(|end| end <= size)
            && unsafe { std::slice::from_raw_parts((base + at) as *const u8, bytes.len()) } == bytes
    };
    if !check(EPILOGUE_AT, &EPILOGUE) || !check(PICK_AT, &PICK) || SCENE_READY_AT >= size {
        tracing::debug!("rt_local_shadows: title bytes did not match; skipped");
        return;
    }
    BASE.store(base, Ordering::Release);
    let en = (base + RT_SHADOWS_ENABLED) as u64;
    let pair = (base + TRACE_PAIRING) as u64;
    let ep = epilogue_stub((base + SECONDARY_PASS) as u64, en, pair, denoised as *const () as u64);
    if let Err(e) = unsafe { larp_loader::jump_stub(base + EPILOGUE_AT, &EPILOGUE, &ep) } {
        tracing::warn!(error = %e, "rt_local_shadows: could not install epilogue jump_stub");
        return;
    }
    let bind = bind_stub(
        en,
        pair,
        UNPACKED.as_ptr() as u64,
        COMPOSITED.as_ptr() as u64,
        (base + DENOISE_FORMAT2A) as u64,
        (base + CRT_TLS_INDEX) as u64,
    );
    if let Err(e) = unsafe { larp_loader::call_stub(base + PICK_AT, &PICK, &bind) } {
        tracing::warn!(error = %e, "rt_local_shadows: could not install bind call_stub");
        return;
    }
    tracing::info!("rt_local_shadows: unpack/composite hooks installed (LARP_RT_LOCAL_SHADOWS_COMPOSITE)");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stubs_fit_within_loader_limits() {
        assert!(epilogue_stub(1, 2, 3, 4).len() <= 256);
        assert!(bind_stub(1, 2, 3, 4, 5, 6).len() <= 256);
    }
}
