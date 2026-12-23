//! Null-deref guards on three entity/ped component checks (ported from PengVIn):
//! 1. `INACTIVE` (`+0x69_AF23`): entity inactive component test.
//! 2. `WRITHE` (`+0x44F_41A4`): ped writhing state.
//! 3. `INHERIT` (`+0x8_F25B`): entity inherited opacity source (uses fixed `jump_stub`).
//! Default ON; set `LARP_ENTITY_COMPONENT_GUARDS=0` or `off` to disable.

const INACTIVE_AT: usize = 0x69_af23;
const INACTIVE: [u8; 7] = [0xf6, 0x40, 0x20, 1, 0x0f, 0x94, 0xc0];
const WRITHE_AT: usize = 0x44f_41a4;
const WRITHE: [u8; 11] = [0x8a, 0x80, 0x5d, 0x0e, 0, 0, 0x24, 0x40, 0xc0, 0xe8, 6];
const INHERIT_AT: usize = 0x8_f25b;
const INHERIT: [u8; 19] = [
    0x45, 0x84, 0xff, 0x4c, 0x8d, 0xaf, 0xc4, 0, 0, 0, 0x4c, 0x0f, 0x44, 0xe3, 0x49, 0x8b, 0x44, 0x24, 0x28,
];
const LOCAL_AT: usize = 0x8_f2cd;
const LOCAL: [u8; 9] = [0x48, 0x85, 0xf6, 0x0f, 0x84, 0xec, 0, 0, 0];

fn component_test(bytes: &[u8], read_len: u8) -> Vec<u8> {
    let mut code = vec![0x48, 0x85, 0xc0, 0x74, read_len];
    code.extend(bytes);
    code.push(0xc3);
    code
}

fn opacity(base: usize) -> Vec<u8> {
    let (test, rest) = INHERIT.split_at(3);
    let (destination, source) = rest.split_at(7);
    let local = larp_loader::absolute_jump(base + LOCAL_AT);
    let mut code = test.to_vec();
    code.extend(source);
    code.extend([0x48, 0x85, 0xc0, 0x75, local.len() as u8]);
    code.extend(local);
    code.extend(destination);
    code.extend(larp_loader::absolute_jump(base + INHERIT_AT + INHERIT.len()));
    code
}

unsafe fn matches(base: usize, size: usize, at: usize, expected: &[u8]) -> bool {
    at.checked_add(expected.len()).is_some_and(|end| end <= size)
        && unsafe { std::slice::from_raw_parts((base + at) as *const u8, expected.len()) } == expected
}

fn enabled() -> bool {
    !std::env::var("LARP_ENTITY_COMPONENT_GUARDS").is_ok_and(|v| {
        matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no")
    })
}

pub unsafe fn install(base: usize, size: usize) {
    if !enabled() {
        tracing::info!("title patch: entity component guards disabled (LARP_ENTITY_COMPONENT_GUARDS=0)");
        return;
    }
    for (at, bytes, read_len, what) in [
        (INACTIVE_AT, &INACTIVE[..], 4u8, "inactive component test"),
        (WRITHE_AT, &WRITHE[..], 6u8, "ped writhing state"),
    ] {
        if !unsafe { matches(base, size, at, bytes) } {
            tracing::debug!(what, "entity components: bytes did not match; skipped");
            continue;
        }
        let code = component_test(bytes, read_len);
        if let Err(error) = unsafe { larp_loader::call_stub(base + at, bytes, &code) } {
            tracing::warn!(?error, what, "entity components: could not install call_stub");
        }
    }
    if unsafe { matches(base, size, INHERIT_AT, &INHERIT) && matches(base, size, LOCAL_AT, &LOCAL) } {
        if let Err(error) = unsafe { larp_loader::jump_stub(base + INHERIT_AT, &INHERIT, &opacity(base)) } {
            tracing::warn!(?error, "entity components: could not install opacity jump_stub");
        } else {
            tracing::info!("entity components: null-deref guards installed (LARP_ENTITY_COMPONENT_GUARDS)");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stubs_fit_within_loader_limits() {
        assert!(component_test(&INACTIVE, 4).len() <= 48);
        assert!(component_test(&WRITHE, 6).len() <= 48);
        assert!(opacity(0x1_0000).len() <= 256);
    }
}
