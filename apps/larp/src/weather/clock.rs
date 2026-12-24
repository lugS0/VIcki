//! Private VIckiMOD Core coordination protocol. Only a loaded, process-lifetime
//! Core can reserve these sites. No plugin receives a trampoline or save buffer.

type Call = extern "system" fn(u32, usize) -> u32;
const RESERVE: u32 = 1;
const COMMIT: u32 = 2;
const CANCEL: u32 = 3;
const AFTER_SAVE: u32 = 4;
const BEFORE_LOAD: u32 = 5;
const AFTER_LOAD: u32 = 6;
const AFTER_OVERTIME: u32 = 7;

#[derive(Clone, Copy)]
pub(super) enum Core {
    Absent,
    Legacy,
    Compatible(Call),
}

#[cfg(windows)]
fn symbol(name: &std::ffi::CStr) -> Option<*mut std::ffi::c_void> {
    use std::ffi::c_void;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetModuleHandleA(name: *const u8) -> *mut c_void;
        fn GetProcAddress(module: *mut c_void, name: *const u8) -> *mut c_void;
    }
    // The mod loader retains native modules for the lifetime of the process.
    // This also covers Core loaded as an import of an ASI.
    let module = unsafe { GetModuleHandleA(c"vickimod_core.dll".as_ptr().cast()) };
    if module.is_null() {
        return None;
    }
    Some(unsafe { GetProcAddress(module, name.as_ptr().cast()) })
}

#[cfg(windows)]
pub(super) fn loaded() -> Core {
    let Some(symbol) = symbol(c"vickimod_core_clock_v1") else {
        return Core::Absent;
    };
    if symbol.is_null() {
        Core::Legacy
    } else {
        // SAFETY: the versioned export defines the exact system ABI above.
        Core::Compatible(unsafe { std::mem::transmute::<*mut std::ffi::c_void, Call>(symbol) })
    }
}

// Register before mapping, independent of weather settings. Only the owner of
// the clock sites emits observations, including after a clean fallback to Core.
#[cfg(windows)]
pub(super) fn observe(callback: extern "system" fn(u32)) -> bool {
    type Register = extern "system" fn(Option<extern "system" fn(u32)>) -> u32;
    let Some(address) = symbol(c"vickimod_core_clock_trace_v1") else {
        return false;
    };
    if address.is_null() {
        return false;
    }
    // SAFETY: the v1 export retains this executable's process-lifetime function.
    let register = unsafe { std::mem::transmute::<*mut std::ffi::c_void, Register>(address) };
    register(Some(callback)) == 1
}

#[cfg(not(windows))]
pub(super) fn loaded() -> Core {
    Core::Absent
}

pub(super) struct Reservation(Option<Call>);

impl Reservation {
    pub(super) fn begin(core: Core, hooks_disabled: bool) -> Result<Self, &'static str> {
        match core {
            Core::Absent => Ok(Self(None)),
            Core::Legacy if hooks_disabled => Ok(Self(None)),
            Core::Legacy => Err("installed VIckiMOD Core lacks clock coordination"),
            Core::Compatible(call) if call(RESERVE, 0) == 1 => Ok(Self(Some(call))),
            Core::Compatible(_) => Err("VIckiMOD Core declined clock reservation"),
        }
    }

    pub(super) fn commit(&mut self, base: usize) -> Result<Observer, String> {
        if let Some(call) = self.0
            && call(COMMIT, base) != 1
        {
            return Err("VIckiMOD Core rejected the mapped clock image".into());
        }
        Ok(Observer(self.0.take()))
    }

    /// Terminal startup failure. The image contains a mixture of original and
    /// patched sites, so Core must never take over in this process.
    pub(super) fn prevent_takeover(mut self) {
        self.0 = None;
    }
}

impl Drop for Reservation {
    fn drop(&mut self) {
        // Mapping failure, startup error, unexpected bytes or rolled back hooks.
        if let Some(call) = self.0
            && call(CANCEL, 0) != 1
        {
            tracing::error!("weather: VIckiMOD Core rejected clock cancellation");
        }
    }
}

pub(super) struct Observer(Option<Call>);

impl Observer {
    fn notify(&self, event: u32) {
        if let Some(call) = self.0 {
            call(event, 0);
        }
    }

    pub(super) fn save(&self, save: impl FnOnce() -> i64) -> i64 {
        let result = save();
        self.notify(AFTER_SAVE);
        result
    }

    pub(super) fn load(&self, load: impl FnOnce() -> u64) -> u64 {
        self.notify(BEFORE_LOAD);
        let result = load();
        self.notify(AFTER_LOAD);
        result
    }

    pub(super) fn overtime(&self, update: impl FnOnce() -> u8) -> u8 {
        let result = update();
        self.notify(AFTER_OVERTIME);
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    thread_local! {
        static EVENTS: RefCell<Vec<(u32, usize)>> = const { RefCell::new(Vec::new()) };
    }

    extern "system" fn record(op: u32, base: usize) -> u32 {
        EVENTS.with_borrow_mut(|v| v.push((op, base)));
        1
    }

    fn events() -> Vec<(u32, usize)> {
        EVENTS.take()
    }

    #[test]
    fn startup_failure_releases_only_a_successful_reservation() {
        assert!(Reservation::begin(Core::Legacy, false).is_err());
        assert!(Reservation::begin(Core::Legacy, true).is_ok());
        assert!(Reservation::begin(Core::Absent, false).is_ok());
        extern "system" fn refuse(op: u32, base: usize) -> u32 {
            record(op, base);
            0
        }
        assert!(Reservation::begin(Core::Compatible(refuse), false).is_err());
        assert_eq!(events(), [(RESERVE, 0)]);
        drop(Reservation::begin(Core::Compatible(record), false).unwrap());
        assert_eq!(events(), [(RESERVE, 0), (CANCEL, 0)]);
    }

    #[test]
    fn notify_once_around_each_operation_without_changing_results() {
        let clock = Reservation::begin(Core::Compatible(record), false)
            .unwrap()
            .commit(123)
            .unwrap();
        assert_eq!(events(), [(RESERVE, 0), (COMMIT, 123)]);
        assert_eq!(
            clock.save(|| {
                record(90, 0);
                -21
            }),
            -21
        );
        assert_eq!(events(), [(90, 0), (AFTER_SAVE, 0)]);
        assert_eq!(
            clock.load(|| {
                record(91, 0);
                u64::MAX
            }),
            u64::MAX
        );
        assert_eq!(events(), [(BEFORE_LOAD, 0), (91, 0), (AFTER_LOAD, 0)]);
        for value in [0, 1, 127] {
            assert_eq!(
                clock.overtime(|| {
                    record(92, 0);
                    value
                }),
                value
            );
            assert_eq!(events(), [(92, 0), (AFTER_OVERTIME, 0)]);
        }
    }

    #[test]
    fn rejected_commit_restores_all_sites_before_cancelling_or_stops_startup() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        extern "system" fn reject_commit(op: u32, base: usize) -> u32 {
            record(op, base);
            u32::from(op != COMMIT)
        }
        let w = larp_game::hooks::hooks(
            "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93",
        )
        .unwrap()
        .weather
        .unwrap();
        for fail in [false, true] {
            let originals: [AtomicUsize; 10] = std::array::from_fn(|_| AtomicUsize::new(0));
            let sites = std::array::from_fn(|i| ("sample", w.weather_clock_save, i, &originals[i]));
            let mut attempts = 0;
            let result = super::super::install_all_atomic(
                w,
                123,
                &sites,
                |_, old, _| {
                    attempts += 1;
                    record(99, attempts);
                    if fail && attempts == 2 {
                        assert_eq!(old, [9]);
                        return Err("unexpected owner".into());
                    }
                    Ok(())
                },
                |_, _, _, n, orig| {
                    orig.store(1, Ordering::Release);
                    Ok(vec![n as u8])
                },
                Reservation::begin(Core::Compatible(reject_commit), false).unwrap(),
            );
            let log = events();
            assert_eq!(log[2], (COMMIT, 123));
            assert_eq!(attempts, 12);
            if fail {
                assert!(result.is_err());
                assert!(!log.contains(&(CANCEL, 0)));
                assert_eq!(originals[9].load(Ordering::Acquire), 1);
            } else {
                assert!(result.unwrap().is_none());
                assert_eq!(&log[log.len() - 2..], &[(99, 12), (CANCEL, 0)]);
                assert!(
                    originals
                        .iter()
                        .all(|slot| slot.load(Ordering::Acquire) == 0)
                );
            }
        }
    }
}
