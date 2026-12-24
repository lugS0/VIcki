//! Fixes underwater glass rendering black by keeping the quarter-size scene
//! copy bound when the pass flag (`dil`) is set (ported from PengVIn #2158).
//! Default ON; set `LARP_GLASS_SCENE_FIX=0` or `off` to disable.

const DEFAULT_TEST_AT: usize = 0x20_5046;
/// `mov eax, esi; or eax, 0x20; cmp eax, 0x2B`.
const TITLE: [u8; 8] = [0x89, 0xF0, 0x83, 0xC8, 0x20, 0x83, 0xF8, 0x2B];
/// `lea eax, [rsi-0xB]; and al, 0xDF; or al, dil`.
const KEEP: [u8; 8] = [0x8D, 0x46, 0xF5, 0x24, 0xDF, 0x40, 0x08, 0xF8];

fn enabled() -> bool {
    !std::env::var("LARP_GLASS_SCENE_FIX").is_ok_and(|v| {
        matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no")
    })
}

pub unsafe fn install(base: usize, size: usize) {
    if !enabled() {
        tracing::info!("title patch: glass scene fix disabled (LARP_GLASS_SCENE_FIX=0)");
        return;
    }
    if DEFAULT_TEST_AT.checked_add(TITLE.len()).is_none_or(|end| end > size) {
        return;
    }
    // SAFETY: mapped title image before title threads start.
    match unsafe { larp_loader::patch(base + DEFAULT_TEST_AT, &TITLE, &KEEP) } {
        Ok(()) => tracing::info!("title patch: underwater glass scene copy fix applied (LARP_GLASS_SCENE_FIX)"),
        Err(e) => tracing::debug!(error = %e, "title patch: glass_scene bytes did not match; skipped"),
    }
}

#[cfg(test)]
mod tests {
    use super::{KEEP, TITLE};
    const MEM_COMMIT: u32 = 0x1000;
    const MEM_RESERVE: u32 = 0x2000;
    const MEM_RELEASE: u32 = 0x8000;
    const PAGE_READWRITE: u32 = 0x04;
    const PAGE_EXECUTE_READ: u32 = 0x20;
    unsafe extern "system" {
        fn VirtualAlloc(addr: *const u8, size: usize, kind: u32, protect: u32) -> *mut u8;
        fn VirtualProtect(addr: *const u8, size: usize, protect: u32, old: *mut u32) -> i32;
        fn VirtualFree(addr: *mut u8, size: usize, kind: u32) -> i32;
    }

    struct Test(usize);

    impl Test {
        fn of(test: &[u8; 8]) -> Self {
            let mut code = vec![0x56, 0x57, 0x89, 0xCE, 0x89, 0xD7];
            code.extend_from_slice(test);
            code.extend_from_slice(&[0x0F, 0x94, 0xC0, 0x5F, 0x5E, 0xC3]);
            // SAFETY: fresh private page filled before becoming RX.
            unsafe {
                let page = VirtualAlloc(std::ptr::null(), 4096, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE);
                assert!(!page.is_null());
                std::ptr::copy_nonoverlapping(code.as_ptr(), page.cast::<u8>(), code.len());
                let mut old = 0u32;
                assert_ne!(VirtualProtect(page, 4096, PAGE_EXECUTE_READ, &mut old), 0);
                Self(page as usize)
            }
        }

        fn defaulted(&self, flag: bool) -> Vec<u32> {
            let taken = unsafe { std::mem::transmute::<usize, extern "system" fn(u32, u32) -> u8>(self.0) };
            (0..0x100)
                .filter(|&pass| taken(pass, 0xA5A5_A500 | u32::from(flag)) != 0)
                .collect()
        }
    }

    impl Drop for Test {
        fn drop(&mut self) {
            unsafe {
                VirtualFree(self.0 as *mut _, 0, MEM_RELEASE);
            }
        }
    }

    #[test]
    fn only_a_set_up_that_asks_for_the_quarter_copy_keeps_it() {
        let (title, keep) = (Test::of(&TITLE), Test::of(&KEEP));
        assert_eq!(title.defaulted(false), [0x0B, 0x2B]);
        assert_eq!(title.defaulted(true), [0x0B, 0x2B]);
        assert_eq!(keep.defaulted(false), [0x0B, 0x2B]);
        assert!(keep.defaulted(true).is_empty());
    }
}
