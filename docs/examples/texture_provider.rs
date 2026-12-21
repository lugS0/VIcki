//! A native provider for the synthetic example.ttpf fixture in texture-mods.md.
use std::{ffi::c_void, fs::File, io::Read, os::windows::io::BorrowedHandle};

type Emit = unsafe extern "system" fn(*mut c_void, u64, *const u8, usize) -> bool;

/// # Safety
/// Called by VODKA with the borrowed v1 arguments valid through return.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn vodka_texture_ranges_v1(
    name: *const u8,
    len: usize,
    handle: *mut c_void,
    context: *mut c_void,
    emit: Emit,
) -> bool {
    // SAFETY: the host lends a UTF-8 byte string and a live read-only handle.
    let path = unsafe { std::slice::from_raw_parts(name, len) };
    let leaf = path.rsplit(|b| matches!(b, b'/' | b'\\')).next();
    if !leaf.is_some_and(|s| s.eq_ignore_ascii_case(b"example.ttpf")) {
        return false;
    }
    let source = unsafe { BorrowedHandle::borrow_raw(handle) };
    let Ok(owned) = source.try_clone_to_owned() else {
        return false;
    };
    let mut file = File::from(owned);
    let mut header = [0; 8];
    if file.read_exact(&mut header).is_err() || &header != b"EXAMPLE1" {
        return false;
    }
    // SAFETY: the callback copies the bytes before returning.
    unsafe { emit(context, 8, b"blue".as_ptr(), 4) }
}
