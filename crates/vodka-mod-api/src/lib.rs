//! Six VODKA's Windows x64 plugin interface. See `docs/examples/host_plugin.rs`.
//! Output lengths are UTF-8 bytes without a trailing NUL. A null buffer with
//! zero capacity requests the required length and returns [BUFFER_TOO_SMALL].
//! Callbacks must never unwind across the ABI.
#![no_std]

use core::{ffi::c_void, mem::size_of, ptr};

pub const ABI_VERSION: u32 = 1;

pub const OK: i32 = 0;
pub const UNAVAILABLE: i32 = 1;
pub const INCOMPATIBLE: i32 = 2;
pub const INVALID: i32 = 3;
pub const BUFFER_TOO_SMALL: i32 = 4;
pub const IO_ERROR: i32 = 5;
pub const LIMIT: i32 = 6;

pub const PATH_PACKAGE: u32 = 1;
pub const PATH_DATA: u32 = 2;
pub const READY: u32 = 1;
pub const SHUTDOWN: u32 = 2;
pub const LOG_INFO: u32 = 1;
pub const LOG_WARN: u32 = 2;
pub const LOG_ERROR: u32 = 3;

#[repr(C)]
pub struct HostV1 {
    pub size: u32,
    pub abi_version: u32,
    pub context: *mut c_void,
    pub log_utf8: unsafe extern "system" fn(*mut c_void, u32, *const u8, usize) -> i32,
    pub query: unsafe extern "system" fn(
        *mut c_void,
        *const u8,
        usize,
        u32,
        u32,
        *mut *const c_void,
    ) -> i32,
}

#[repr(C)]
pub struct PathsV1 {
    pub size: u32,
    pub abi_version: u32,
    pub get: unsafe extern "system" fn(*mut c_void, u32, *mut u8, usize, *mut usize) -> i32,
}

#[repr(C)]
pub struct SettingsV1 {
    pub size: u32,
    pub abi_version: u32,
    pub get:
        unsafe extern "system" fn(*mut c_void, *const u8, usize, *mut u8, usize, *mut usize) -> i32,
    pub set: unsafe extern "system" fn(*mut c_void, *const u8, usize, *const u8, usize) -> i32,
}

/// Callback and user data must be thread-safe and valid until process exit.
/// Unsubscribe affects future snapshots only. Shutdown is best effort on a
/// worker thread and can arrive without READY after startup failure.
pub type EventCallback = unsafe extern "system" fn(user: *mut c_void, event: u32);

#[repr(C)]
pub struct LifecycleV1 {
    pub size: u32,
    pub abi_version: u32,
    pub subscribe: unsafe extern "system" fn(
        *mut c_void,
        u32,
        Option<EventCallback>,
        *mut c_void,
        *mut u64,
    ) -> i32,
    pub unsubscribe: unsafe extern "system" fn(*mut c_void, u64) -> i32,
}

// Read just the prefix before forming a reference to a possibly shorter table.
// The caller pairs T with its own service and guarantees the host contract.
unsafe fn checked<'a, T>(raw: *const c_void) -> Result<&'a T, i32> {
    if raw.is_null() {
        return Err(INVALID);
    }
    let prefix = raw.cast::<u32>();
    if unsafe { prefix.read() } < size_of::<T>() as u32
        || unsafe { prefix.add(1).read() } != ABI_VERSION
    {
        return Err(INCOMPATIBLE);
    }
    Ok(unsafe { &*raw.cast::<T>() })
}

/// A validated host borrowed from the plugin's initialization call.
pub struct Host<'a>(&'a HostV1);

impl<'a> Host<'a> {
    /// # Safety
    /// Non-null host and service pointers must have readable, accurate size
    /// and version prefixes. Compatible tables must be aligned, immutable and
    /// valid for `'a`, with live context and callbacks honoring the v1 ABI.
    pub unsafe fn from_raw(raw: *const HostV1) -> Result<Self, i32> {
        unsafe { checked(raw.cast()) }.map(Self)
    }

    pub fn context(&self) -> *mut c_void {
        self.0.context
    }

    pub fn log(&self, level: u32, message: &str) -> i32 {
        unsafe { (self.0.log_utf8)(self.context(), level, message.as_ptr(), message.len()) }
    }

    // Only the named methods below may choose the matching table type.
    unsafe fn query<T>(&self, name: &[u8]) -> Result<&'a T, i32> {
        let mut table = ptr::null();
        let status = unsafe {
            (self.0.query)(
                self.context(),
                name.as_ptr(),
                name.len(),
                ABI_VERSION,
                size_of::<T>() as u32,
                &mut table,
            )
        };
        if status != OK {
            return Err(status);
        }
        unsafe { checked(table) }
    }

    pub fn paths(&self) -> Result<&'a PathsV1, i32> {
        unsafe { self.query(b"paths") }
    }

    pub fn settings(&self) -> Result<&'a SettingsV1, i32> {
        unsafe { self.query(b"settings") }
    }

    pub fn lifecycle(&self) -> Result<&'a LifecycleV1, i32> {
        unsafe { self.query(b"lifecycle") }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    unsafe extern "system" fn log(_: *mut c_void, _: u32, _: *const u8, _: usize) -> i32 {
        OK
    }

    unsafe extern "system" fn get(
        _: *mut c_void,
        _: u32,
        _: *mut u8,
        _: usize,
        _: *mut usize,
    ) -> i32 {
        UNAVAILABLE
    }

    unsafe extern "system" fn query(
        context: *mut c_void,
        name: *const u8,
        len: usize,
        major: u32,
        min: u32,
        table: *mut *const c_void,
    ) -> i32 {
        unsafe { *table = ptr::null() };
        if unsafe { core::slice::from_raw_parts(name, len) } != b"paths" {
            return UNAVAILABLE;
        }
        if major != ABI_VERSION || min != size_of::<PathsV1>() as u32 {
            return INVALID;
        }
        // Deliberately return success even for short, null or mismatched tables.
        unsafe { *table = context };
        OK
    }

    fn mock<T>(paths: &T) -> HostV1 {
        HostV1 {
            size: size_of::<HostV1>() as u32,
            abi_version: ABI_VERSION,
            context: ptr::from_ref(paths).cast_mut().cast(),
            log_utf8: log,
            query,
        }
    }

    #[test]
    fn rejects_short_tables_wrong_majors_and_missing_services() {
        let short = [8u32, ABI_VERSION];
        let host = short.as_ptr().cast();
        assert!(matches!(unsafe { Host::from_raw(host) }, Err(INCOMPATIBLE)));
        let raw = mock(&short);
        let host = unsafe { Host::from_raw(&raw) }.unwrap();
        assert!(matches!(host.paths(), Err(INCOMPATIBLE)));
        assert!(matches!(host.settings(), Err(UNAVAILABLE)));

        let wrong = PathsV1 {
            size: size_of::<PathsV1>() as u32,
            abi_version: 2,
            get,
        };
        let mut raw = mock(&wrong);
        assert!(matches!(
            unsafe { Host::from_raw(&raw) }.unwrap().paths(),
            Err(INCOMPATIBLE)
        ));
        raw.context = ptr::null_mut();
        assert!(matches!(
            unsafe { Host::from_raw(&raw) }.unwrap().paths(),
            Err(INVALID)
        ));
    }

    #[test]
    fn accepts_appended_fields() {
        #[repr(C)]
        struct Extended(PathsV1, u64);
        let extended = Extended(
            PathsV1 {
                size: size_of::<Extended>() as u32,
                abi_version: ABI_VERSION,
                get,
            },
            0,
        );
        let raw = mock(&extended);
        let host = unsafe { Host::from_raw(&raw) }.unwrap();
        assert!(ptr::eq(host.paths().unwrap(), &extended.0));
    }
}
