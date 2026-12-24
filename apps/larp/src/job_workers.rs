//! Marks job workers idle before polling both the linked and own job queues,
//! closing the lost-wakeup race on linked/spill queues (ported from PengVIn).
//! Default ON; set `LARP_JOB_WORKER_IDLE_FIX=0` or `off` to disable.

const BEFORE_SLEEP_AT: usize = 0x221_c381;
const BEFORE_SLEEP: [u8; 51] = [
    0x48, 0x8b, 0x4f, 0x30, 0x48, 0x85, 0xc9, 0x74, 0x0e, 0xe8, 0x61, 0x16, 0xb8, 0x02,
    0x48, 0x85, 0xc0, 0x0f, 0x85, 0xd2, 0xfe, 0xff, 0xff, 0x31, 0xc0, 0x87, 0x46, 0x10,
    0x48, 0x89, 0xf9, 0xe8, 0x4b, 0x16, 0xb8, 0x02, 0x48, 0x85, 0xc0, 0x74, 0x0f,
    0x48, 0x89, 0xc3, 0xc7, 0x46, 0x10, 1, 0, 0, 0,
];

const IDLE_BEFORE_BOTH_POLLS: [u8; 28] = [
    0x31, 0xc0, 0x87, 0x46, 0x10,
    0x48, 0x8b, 0x4f, 0x30, 0x48, 0x85, 0xc9, 0x74, 0x0e, 0xe8, 0x5c, 0x16, 0xb8, 0x02,
    0x48, 0x85, 0xc0, 0x0f, 0x85, 0x0d, 0, 0, 0,
];

fn enabled() -> bool {
    !std::env::var("LARP_JOB_WORKER_IDLE_FIX").is_ok_and(|v| {
        matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no")
    })
}

pub unsafe fn install(base: usize, size: usize) {
    if !enabled() {
        tracing::info!("title patch: job worker idle fix disabled (LARP_JOB_WORKER_IDLE_FIX=0)");
        return;
    }
    if BEFORE_SLEEP_AT.checked_add(BEFORE_SLEEP.len()).is_none_or(|end| end > size) {
        return;
    }
    // SAFETY: inside the mapped title image before title threads start.
    let actual = unsafe {
        std::slice::from_raw_parts((base + BEFORE_SLEEP_AT) as *const u8, BEFORE_SLEEP.len())
    };
    if actual != BEFORE_SLEEP {
        tracing::debug!("title patch: job_workers bytes did not match; skipped");
        return;
    }
    // SAFETY: verified exact bytes; first 28 bytes replaced in-place with whole instructions.
    match unsafe {
        larp_loader::patch(
            base + BEFORE_SLEEP_AT,
            &BEFORE_SLEEP[..IDLE_BEFORE_BOTH_POLLS.len()],
            &IDLE_BEFORE_BOTH_POLLS,
        )
    } {
        Ok(()) => tracing::info!("title patch: job worker idle-before-poll fix applied (LARP_JOB_WORKER_IDLE_FIX)"),
        Err(e) => tracing::warn!(error = %e, "title patch: could not patch job_workers"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patch_fits_inside_verified_site() {
        assert!(IDLE_BEFORE_BOTH_POLLS.len() <= BEFORE_SLEEP.len());
    }
}
