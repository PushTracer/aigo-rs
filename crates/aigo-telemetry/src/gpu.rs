//! Optional vendor readers. All driver handles are created, queried and dropped
//! on the telemetry thread. Never fall back to a DLL in the working directory.
mod adlx;
mod igcl;

use crate::NvmlReading;
use std::ffi::{c_void, CStr};
use windows_sys::Win32::{
    Foundation::{FreeLibrary, HMODULE},
    System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32},
};

type Handle = *mut c_void;
struct Library(HMODULE);
impl Library {
    fn system(name: &[u16]) -> Option<Self> {
        // Only static, NUL terminated vendor DLL names are passed here.
        if name.last() != Some(&0) {
            return None;
        }
        let h = unsafe {
            LoadLibraryExW(
                name.as_ptr(),
                std::ptr::null_mut(),
                LOAD_LIBRARY_SEARCH_SYSTEM32,
            )
        };
        if h.is_null() {
            None
        } else {
            Some(Self(h))
        }
    }
    /// T must be the exact function pointer type of the SDK export. The library
    /// must outlive all uses of the pointer, including driver shutdown.
    unsafe fn symbol<T: Copy>(&self, name: &CStr) -> Option<T> {
        let code = GetProcAddress(self.0, name.as_ptr().cast())?;
        assert_eq!(std::mem::size_of::<T>(), std::mem::size_of_val(&code));
        Some(std::mem::transmute_copy(&code))
    }
}
impl Drop for Library {
    fn drop(&mut self) {
        unsafe {
            FreeLibrary(self.0);
        }
    }
}

pub(crate) trait Reader {
    fn read(&self) -> Option<NvmlReading>;
}
pub(crate) fn open(id: Option<&str>) -> Option<Box<dyn Reader>> {
    match id? {
        "amd" => Some(Box::new(adlx::Adlx::open()?)),
        "intel" => Some(Box::new(igcl::Igcl::open()?)),
        _ => None,
    }
}

fn measured(status: i32, v: f64, max: f64) -> Option<f32> {
    (status == 0 && v.is_finite() && (0.0..=max).contains(&v)).then_some(v as f32)
}

#[test]
fn missing_provider_and_invalid_measurements() {
    assert!(open(None).is_none());
    assert!(open(Some("unknown")).is_none());
    assert_eq!(measured(0, 0., 100.), Some(0.));
    for (code, v) in [(1, 52.), (0, f64::NAN), (0, 101.), (0, -1.)] {
        assert!(measured(code, v, 100.).is_none());
    }
}
