//! COM calls require a live interface of the declared type on the initialized
//! decoder thread. Out pointers must remain valid until the call returns.
//! Each slot uses the corresponding Windows SDK signature and system ABI.
use super::*;
pub(super) unsafe fn vtbl_fn<T: Copy>(obj: *mut c_void, slot: usize) -> T {
    let vtbl = *(obj as *const *const *const c_void);
    let fp = *vtbl.add(slot);
    std::mem::transmute_copy::<*const c_void, T>(&fp)
}

pub(super) unsafe fn query_interface(
    obj: *mut c_void,
    iid: *const GUID,
    out: *mut *mut c_void,
) -> i32 {
    let f: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> i32 =
        vtbl_fn(obj, SLOT_QUERY_INTERFACE);
    f(obj, iid, out)
}

pub(super) unsafe fn attr_get_u32(obj: *mut c_void, key: *const GUID, out: *mut u32) -> i32 {
    let f: unsafe extern "system" fn(*mut c_void, *const GUID, *mut u32) -> i32 =
        vtbl_fn(obj, ATTR_GET_UINT32);
    f(obj, key, out)
}

pub(super) unsafe fn attr_get_u64(obj: *mut c_void, key: *const GUID, out: *mut u64) -> i32 {
    let f: unsafe extern "system" fn(*mut c_void, *const GUID, *mut u64) -> i32 =
        vtbl_fn(obj, ATTR_GET_UINT64);
    f(obj, key, out)
}

pub(super) unsafe fn attr_get_blob(
    obj: *mut c_void,
    key: *const GUID,
    buf: *mut u8,
    buf_len: u32,
    out_len: *mut u32,
) -> i32 {
    let f: unsafe extern "system" fn(*mut c_void, *const GUID, *mut u8, u32, *mut u32) -> i32 =
        vtbl_fn(obj, ATTR_GET_BLOB);
    f(obj, key, buf, buf_len, out_len)
}

pub(super) unsafe fn attr_set_u32(obj: *mut c_void, key: *const GUID, val: u32) -> i32 {
    let f: unsafe extern "system" fn(*mut c_void, *const GUID, u32) -> i32 =
        vtbl_fn(obj, ATTR_SET_UINT32);
    f(obj, key, val)
}

pub(super) unsafe fn attr_set_u64(obj: *mut c_void, key: *const GUID, val: u64) -> i32 {
    let f: unsafe extern "system" fn(*mut c_void, *const GUID, u64) -> i32 =
        vtbl_fn(obj, ATTR_SET_UINT64);
    f(obj, key, val)
}

pub(super) unsafe fn attr_set_guid(obj: *mut c_void, key: *const GUID, val: *const GUID) -> i32 {
    let f: unsafe extern "system" fn(*mut c_void, *const GUID, *const GUID) -> i32 =
        vtbl_fn(obj, ATTR_SET_GUID);
    f(obj, key, val)
}

pub(super) unsafe fn sample_get_buffer_count(obj: *mut c_void, out: *mut u32) -> i32 {
    let f: unsafe extern "system" fn(*mut c_void, *mut u32) -> i32 =
        vtbl_fn(obj, SAMPLE_GET_BUFFER_COUNT);
    f(obj, out)
}

pub(super) unsafe fn sample_get_buffer_by_index(
    obj: *mut c_void,
    index: u32,
    out: *mut *mut c_void,
) -> i32 {
    let f: unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> i32 =
        vtbl_fn(obj, SAMPLE_GET_BUFFER_BY_INDEX);
    f(obj, index, out)
}

pub(super) unsafe fn sample_convert_to_contiguous(obj: *mut c_void, out: *mut *mut c_void) -> i32 {
    let f: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> i32 =
        vtbl_fn(obj, SAMPLE_CONVERT_TO_CONTIGUOUS_BUFFER);
    f(obj, out)
}

pub(super) unsafe fn buffer_lock(
    obj: *mut c_void,
    ptr: *mut *mut u8,
    max_len: *mut u32,
    cur_len: *mut u32,
) -> i32 {
    let f: unsafe extern "system" fn(*mut c_void, *mut *mut u8, *mut u32, *mut u32) -> i32 =
        vtbl_fn(obj, BUF_LOCK);
    f(obj, ptr, max_len, cur_len)
}

pub(super) unsafe fn buffer_unlock(obj: *mut c_void) -> i32 {
    let f: unsafe extern "system" fn(*mut c_void) -> i32 = vtbl_fn(obj, BUF_UNLOCK);
    f(obj)
}

pub(super) unsafe fn buf2d_lock_2d(
    obj: *mut c_void,
    scanline0: *mut *mut u8,
    pitch: *mut i32,
) -> i32 {
    let f: unsafe extern "system" fn(*mut c_void, *mut *mut u8, *mut i32) -> i32 =
        vtbl_fn(obj, BUF2D_LOCK_2D);
    f(obj, scanline0, pitch)
}

pub(super) unsafe fn buf2d_unlock_2d(obj: *mut c_void) -> i32 {
    let f: unsafe extern "system" fn(*mut c_void) -> i32 = vtbl_fn(obj, BUF2D_UNLOCK_2D);
    f(obj)
}

pub(super) unsafe fn reader_set_stream_selection(
    obj: *mut c_void,
    stream: u32,
    selected: i32,
) -> i32 {
    let f: unsafe extern "system" fn(*mut c_void, u32, i32) -> i32 =
        vtbl_fn(obj, READER_SET_STREAM_SELECTION);
    f(obj, stream, selected)
}

pub(super) unsafe fn reader_get_current_media_type(
    obj: *mut c_void,
    stream: u32,
    out: *mut *mut c_void,
) -> i32 {
    let f: unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> i32 =
        vtbl_fn(obj, READER_GET_CURRENT_MEDIA_TYPE);
    f(obj, stream, out)
}

pub(super) unsafe fn reader_set_current_media_type(
    obj: *mut c_void,
    stream: u32,
    media_type: *mut c_void,
) -> i32 {
    let f: unsafe extern "system" fn(*mut c_void, u32, *mut u32, *mut c_void) -> i32 =
        vtbl_fn(obj, READER_SET_CURRENT_MEDIA_TYPE);
    f(obj, stream, null_mut(), media_type)
}

pub(super) unsafe fn reader_seek_zero(obj: *mut c_void) -> i32 {
    let pv = PropVariantI8 {
        vt: VT_I8,
        reserved1: 0,
        reserved2: 0,
        reserved3: 0,
        val: 0,
        pad: 0,
    };
    let f: unsafe extern "system" fn(*mut c_void, *const GUID, *const PropVariantI8) -> i32 =
        vtbl_fn(obj, READER_SET_CURRENT_POSITION);
    f(obj, &GUID_NULL, &pv)
}

pub(super) unsafe fn reader_read_sample(
    obj: *mut c_void,
    stream: u32,
    ctrl_flags: u32,
    actual_stream: *mut u32,
    stream_flags: *mut u32,
    timestamp: *mut i64,
    sample: *mut *mut c_void,
) -> i32 {
    let f: unsafe extern "system" fn(
        *mut c_void,
        u32,
        u32,
        *mut u32,
        *mut u32,
        *mut i64,
        *mut *mut c_void,
    ) -> i32 = vtbl_fn(obj, READER_READ_SAMPLE);
    f(
        obj,
        stream,
        ctrl_flags,
        actual_stream,
        stream_flags,
        timestamp,
        sample,
    )
}

pub(super) unsafe fn load_dll(name: &str) -> Result<HMODULE, String> {
    let wide: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
    let h = LoadLibraryExW(wide.as_ptr(), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
    if h.is_null() {
        Err(format!("failed to load {name}"))
    } else {
        Ok(h)
    }
}

pub(super) unsafe fn load_sym<T: Copy>(h: HMODULE, sym: &std::ffi::CStr) -> Result<T, String> {
    let proc = GetProcAddress(h, sym.as_ptr() as *const u8)
        .ok_or_else(|| format!("missing export {:?}", sym))?;
    Ok(std::mem::transmute_copy::<_, T>(&proc))
}
