//! Defers the loading-screen draw call (`+0x4FD_1C39`) until the render pools
//! publish `READY == 1` (`+0x8FC_017C`), preventing a boot crash.
//! Extracted from PengVIn `at_pool.rs` (`grow`/`watch` omitted; handled by `record_room.rs`).
//! Default ON; set `LARP_DEFER_LOADING_DRAW=0` or `off` to disable.

const READY: usize = 0x8fc_017c;
const PUBLISH_AT: usize = 0xcc_138c;
const PUBLISH: [u8; 7] = [0xc6, 0x05, 0xe9, 0xed, 0x2f, 0x08, 0x01];
const LOADING_DRAW_AT: usize = 0x4fd_1c39;
const LOADING_DRAW: [u8; 5] = [0xe8, 0x52, 0x05, 0x15, 0xfb];

fn call_target(rva: usize, call: [u8; 5]) -> usize {
    let disp = i32::from_le_bytes([call[1], call[2], call[3], call[4]]);
    (rva + 5).wrapping_add_signed(disp as isize)
}

fn when_ready_stub(base: usize) -> Vec<u8> {
    let mut code = vec![0x48, 0xb8];
    code.extend((base + READY).to_le_bytes());
    code.extend([0x80, 0x38, 0x01, 0x74, 0x01, 0xc3]);
    code.extend(larp_loader::absolute_jump(base + call_target(LOADING_DRAW_AT, LOADING_DRAW)));
    code
}

fn enabled() -> bool {
    !std::env::var("LARP_DEFER_LOADING_DRAW").is_ok_and(|v| {
        matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no")
    })
}

pub unsafe fn install(base: usize, size: usize) {
    if !enabled() {
        tracing::info!("title patch: defer loading draw disabled (LARP_DEFER_LOADING_DRAW=0)");
        return;
    }
    let publish_ok = PUBLISH_AT.checked_add(PUBLISH.len()).is_some_and(|end| end <= size)
        && unsafe { std::slice::from_raw_parts((base + PUBLISH_AT) as *const u8, PUBLISH.len()) } == PUBLISH;
    if READY >= size || LOADING_DRAW_AT + LOADING_DRAW.len() > size || !publish_ok {
        tracing::debug!("loading draw: render pool publication bytes did not match; skipped");
        return;
    }
    let stub = when_ready_stub(base);
    match unsafe { larp_loader::call_stub(base + LOADING_DRAW_AT, &LOADING_DRAW, &stub) } {
        Ok(()) => tracing::info!("loading draw: deferred until render pools ready (LARP_DEFER_LOADING_DRAW)"),
        Err(error) => tracing::warn!(?error, "loading draw: could not install call_stub"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stub_fits_and_targets_expected_rva() {
        assert_eq!(call_target(LOADING_DRAW_AT, LOADING_DRAW), 0x12_2190);
        assert!(when_ready_stub(0x1_0000).len() <= 48);
    }
}
