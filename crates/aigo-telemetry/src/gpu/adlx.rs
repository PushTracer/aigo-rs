//! ADLX SDK 2.0.0.125 C interface. Slots checked with offsetof against
//! ISystem.h and IPerformanceMonitoring.h. Do not use on other major ABIs.
use super::*;
use std::ptr::null_mut;

type Getter = unsafe extern "system" fn(Handle, *mut Handle) -> i32;
type Current = unsafe extern "system" fn(Handle, Handle, *mut Handle) -> i32;

/// Caller supplies an initialized SDK object of the indicated interface and the
/// matching slot and function signature from its versioned C vtable.
unsafe fn method<T: Copy>(object: Handle, index: usize) -> Option<T> {
    let table = *object.cast::<*const Handle>();
    if table.is_null() {
        return None;
    }
    let ptr = *table.add(index);
    if ptr.is_null() {
        return None;
    }
    assert_eq!(size_of::<T>(), size_of::<Handle>());
    Some(std::mem::transmute_copy(&ptr))
}
struct Interface(Handle);
impl Interface {
    fn checked(result: i32, h: Handle) -> Option<Self> {
        if result == 0 && !h.is_null() {
            Some(Self(h))
        } else {
            None
        }
    }
}
impl Drop for Interface {
    fn drop(&mut self) {
        // IADLXInterface::Release, not applicable to the borrowed IADLXSystem.
        unsafe {
            if let Some(release) = method::<unsafe extern "system" fn(Handle) -> i32>(self.0, 1) {
                release(self.0);
            }
        }
    }
}
struct Session {
    terminate: unsafe extern "C" fn() -> i32,
    _lib: Library,
}
impl Drop for Session {
    fn drop(&mut self) {
        unsafe {
            (self.terminate)();
        }
    }
}
pub(super) struct Adlx {
    // These references must be released before ADLXTerminate and FreeLibrary.
    gpu: Interface,
    service: Interface,
    current: Current,
    name: String,
    _session: Session,
}
impl Adlx {
    pub(super) fn open() -> Option<Self> {
        let lib = Library::system(
            &"amdadlx64.dll"
                .encode_utf16()
                .chain(Some(0))
                .collect::<Vec<_>>(),
        )?;
        const VERSION: u64 = (2 << 48) | 125;
        unsafe {
            let version: unsafe extern "C" fn(*mut u64) -> i32 =
                lib.symbol(c"ADLXQueryFullVersion")?;
            let init: unsafe extern "C" fn(u64, *mut Handle) -> i32 =
                lib.symbol(c"ADLXInitialize")?;
            let terminate = lib.symbol(c"ADLXTerminate")?;
            let mut actual = 0;
            if version(&mut actual) != 0 || actual >> 48 != 2 || actual < VERSION {
                return None;
            }
            let mut system = null_mut();
            if init(VERSION, &mut system) != 0 {
                return None;
            }
            let session = Session {
                terminate,
                _lib: lib,
            };
            if system.is_null() {
                return None;
            }
            let get_cards: Getter = method(system, 1)?;
            let monitoring: Getter = method(system, 9)?;
            let mut p = null_mut();
            let list = Interface::checked(get_cards(system, &mut p), p)?;
            let size: unsafe extern "system" fn(Handle) -> u32 = method(list.0, 3)?;
            if size(list.0) != 1 {
                return None;
            }
            let at: unsafe extern "system" fn(Handle, u32, *mut Handle) -> i32 =
                method(list.0, 11)?;
            p = null_mut();
            let gpu = Interface::checked(at(list.0, 0, &mut p), p)?;
            let read_name: unsafe extern "system" fn(Handle, *mut *const std::ffi::c_char) -> i32 =
                method(gpu.0, 7)?;
            let mut text = std::ptr::null();
            let name = if read_name(gpu.0, &mut text) == 0 && !text.is_null() {
                CStr::from_ptr(text).to_string_lossy().into_owned()
            } else {
                "AMD GPU (ADLX)".into()
            };
            p = null_mut();
            let service = Interface::checked(monitoring(system, &mut p), p)?;
            let current = method(service.0, 18)?;
            Some(Self {
                gpu,
                service,
                current,
                name,
                _session: session,
            })
        }
    }
}
impl Reader for Adlx {
    fn read(&self) -> Option<NvmlReading> {
        // One snapshot, never start tracking or change the driver's sampling rate.
        unsafe {
            let mut p = null_mut();
            let sample = Interface::checked((self.current)(self.service.0, self.gpu.0, &mut p), p)?;
            let get = |index, max| {
                let f: unsafe extern "system" fn(Handle, *mut f64) -> i32 =
                    method(sample.0, index)?;
                let mut value = f64::NAN;
                measured(f(sample.0, &mut value), value, max)
            };
            let mut clock = 0i32;
            let freq: unsafe extern "system" fn(Handle, *mut i32) -> i32 = method(sample.0, 5)?;
            let freq_mhz = (freq(sample.0, &mut clock) == 0 && (1..=20000).contains(&clock))
                .then_some(clock as u32);
            let reading = NvmlReading {
                name: self.name.clone(),
                usage_pct: get(4, 100.),
                temp_c: get(7, 150.),
                power_w: get(9, 3000.),
                freq_mhz,
                ..Default::default()
            };
            (reading.temp_c.is_some()
                || reading.usage_pct.is_some()
                || reading.power_w.is_some()
                || freq_mhz.is_some())
            .then_some(reading)
        }
    }
}
#[test]
fn invalid_object_is_never_owned() {
    assert!(Interface::checked(0, null_mut()).is_none());
    assert!(Interface::checked(1, std::ptr::dangling_mut()).is_none());
}
