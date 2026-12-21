use super::super::{
    Destination, FILE_VTABLE, Instance, Object, Request, ZLIB, execute, inflate_cache, read_from,
    store,
};
use super::*;
use std::sync::atomic::{AtomicU32, Ordering};

fn provider(query: Query) -> Provider {
    Provider {
        name: "fixture".into(),
        query,
    }
}

unsafe extern "system" fn first(
    _: *const u8,
    _: usize,
    _: *mut c_void,
    c: *mut c_void,
    emit: Emit,
) -> bool {
    // Deliberately unsorted; use stack bytes so the host must copy them.
    let patch = [b'A', b'B'];
    unsafe { emit(c, 7, b"Z".as_ptr(), 1) && emit(c, 2, patch.as_ptr(), 2) }
}
unsafe extern "system" fn second(
    _: *const u8,
    _: usize,
    _: *mut c_void,
    c: *mut c_void,
    emit: Emit,
) -> bool {
    unsafe { emit(c, 4, b"CD".as_ptr(), 2) }
}
unsafe extern "system" fn conflict(
    _: *const u8,
    _: usize,
    _: *mut c_void,
    c: *mut c_void,
    emit: Emit,
) -> bool {
    unsafe { emit(c, 0, b"!".as_ptr(), 1) && emit(c, 3, b"xx".as_ptr(), 2) }
}
unsafe extern "system" fn invalid(
    _: *const u8,
    _: usize,
    _: *mut c_void,
    c: *mut c_void,
    emit: Emit,
) -> bool {
    unsafe {
        emit(c, 0, b"!".as_ptr(), 1);
        emit(c, u64::MAX, b"!".as_ptr(), 1);
    }
    true // Ignoring a failed emit must still invalidate the whole batch.
}
unsafe extern "system" fn decline(
    _: *const u8,
    _: usize,
    _: *mut c_void,
    c: *mut c_void,
    emit: Emit,
) -> bool {
    unsafe {
        emit(c, 0, b"!".as_ptr(), 1);
    }
    false
}

// The temp file outlives all open handles in the closure.
fn fixture(source: &[u8], test: impl FnOnce(&std::path::Path)) {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let path = std::env::temp_dir().join(format!(
        "texture-{}-{}.ttpf",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::write(&path, source).unwrap();
    test(&path);
    assert_eq!(std::fs::read(&path).unwrap(), source);
    std::fs::remove_file(path).unwrap();
}

fn open(path: &std::path::Path, name: &str, providers: &[Provider]) -> Instance<File> {
    let f = std::fs::File::open(path).unwrap();
    let id = store::FileId::of(name, &f);
    let mut state = File::new(f, id);
    collect(&mut state, name, providers);
    Instance {
        base: Object::new("dstorage file", &FILE_VTABLE),
        refs: AtomicU32::new(1),
        state,
    }
}

fn request(file: &Instance<File>, offset: u64, len: usize) -> Request {
    Request {
        options: 0,
        destination: std::ptr::null_mut(),
        _page_offset: 0,
        destination_size: len as u32,
        source: std::ptr::from_ref(file).cast(),
        offset,
        source_size: len as u32,
        intermediate_size: 0,
        tag: 0,
        name: std::ptr::null(),
    }
}

#[test]
fn separate_providers_compose_and_conflicts_roll_back() {
    fixture(b"0123456789", |path| {
        let name = "G:/data/fixtures/signs.TTPF";
        let file = open(
            path,
            name,
            &[
                provider(first),
                provider(conflict),
                provider(invalid),
                provider(decline),
                provider(second),
            ],
        );
        assert!(file.state.id.is_none());
        assert_eq!(file.state.textures.0.len(), 3);
        let mut out = [0u8; 10];
        read_from(&request(&file, 0, 10), &mut out).unwrap();
        assert_eq!(&out, b"01ABCD6Z89");
        read_from(&request(&file, 3, 2), &mut out[..2]).unwrap();
        assert_eq!(&out[..2], b"BC");
        let mut read = request(&file, 1, 8);
        read.destination = out.as_mut_ptr().cast();
        assert!(execute(&read, Some(&Destination::Title)).is_ok());
        assert_eq!(&out[..8], b"1ABCD6Z8");
        for stock in [
            open(path, name, &[]),
            open(path, "other.rpf", &[provider(first)]),
            open(path, name, &[provider(invalid), provider(decline)]),
        ] {
            assert!(stock.state.id.is_some());
            read_from(&request(&stock, 0, 10), &mut out).unwrap();
            assert_eq!(&out, b"0123456789");
        }
    })
}

#[test]
fn reject_bad_lengths_null_and_over_budget() {
    for (at, len, slots, remaining) in [(0, 0, 1, 1), (8, 1, 1, 1), (0, 1, 0, 1), (0, 1, 1, 0)] {
        let mut b = Batch {
            length: 8,
            remaining,
            slots,
            ranges: Vec::new(),
            invalid: false,
        };
        assert!(!unsafe { emit((&raw mut b).cast(), at, b"x".as_ptr(), len) });
        assert!(b.invalid);
    }
    let mut b = Batch {
        length: 8,
        remaining: 1,
        slots: 1,
        ranges: Vec::new(),
        invalid: false,
    };
    assert!(!unsafe { emit((&raw mut b).cast(), 0, std::ptr::null(), 1) });
}

#[test]
fn compressed_reads_and_recovery_see_identical_replacements() {
    unsafe extern "system" fn replace(
        _: *const u8,
        _: usize,
        _: *mut c_void,
        c: *mut c_void,
        emit: Emit,
    ) -> bool {
        let mut buf = [0u8; 256];
        let (encoded, rc) = zlib_rs::compress_slice(&mut buf, &[0x55; 8192], Default::default());
        rc == zlib_rs::ReturnCode::Ok && unsafe { emit(c, 0, encoded.as_ptr(), encoded.len()) }
    }
    fixture(&[0; 256], |path| {
        let file = open(path, "test.ttpf", &[provider(replace)]);
        let len = file.state.textures.0[0].bytes.len();
        let mut out = [0; 8192];
        let mut r = request(&file, 0, len);
        r.options = ZLIB;
        r.destination_size = out.len() as u32;
        r.destination = out.as_mut_ptr().cast();
        for _ in 0..2 {
            out.fill(0);
            assert!(execute(&r, Some(&Destination::Title)).is_ok());
            assert_eq!(out, [0x55; 8192]);
        }
        out.fill(0);
        assert_eq!(
            inflate_cache::recover(&r, &vec![0; len], &mut out),
            Ok(8192)
        );
        assert_eq!(out, [0x55; 8192]);
        let stock = open(path, "test.ttpf", &[]);
        assert_ne!(file.state.generation, stock.state.generation);
    });
}

/// Run explicitly in an isolated profile with a trusted provider and a
/// matching texture pool. Never scan the player's installed mod directory.
#[test]
#[ignore = "requires VODKA_TEST_TEXTURE_DLL and VODKA_TEST_TEXTURE_POOL"]
fn local_texture_provider() {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::System::LibraryLoader::LoadLibraryW;

    let dll = std::fs::canonicalize(std::env::var_os("VODKA_TEST_TEXTURE_DLL").unwrap()).unwrap();
    let path = std::path::PathBuf::from(std::env::var_os("VODKA_TEST_TEXTURE_POOL").unwrap());
    let wide: Vec<u16> = dll.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: this explicit local test requires a trusted native mod and
    // keeps it resident for the rest of the test process.
    let module = unsafe { LoadLibraryW(wide.as_ptr()) };
    assert!(!module.is_null(), "{}", std::io::Error::last_os_error());
    let provider = unsafe { Provider::discover(module, "fixture".into()) }.unwrap();
    let name = path.to_str().unwrap();
    let file = open(&path, name, &[provider]);
    assert!(
        !file.state.textures.0.is_empty(),
        "provider declined the pool"
    );
    let stock = open(&path, name, &[]);
    let mut changed = 0;
    for r in &file.state.textures.0 {
        let mut out = vec![0; r.bytes.len()];
        read_from(&request(&stock, r.at, out.len()), &mut out).unwrap();
        changed += usize::from(out != r.bytes);
        read_from(&request(&file, r.at, out.len()), &mut out).unwrap();
        assert!(out == r.bytes);
    }
    assert!(changed > 0);
    println!(
        "{} ranges verified, {changed} differ from stock",
        file.state.textures.0.len()
    );
}
