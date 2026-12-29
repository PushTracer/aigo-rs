//! Intel IGCL 1.1, igcl_api.h. Only the Level Zero telemetry flag is used.
//! No firmware, overclock, fan, voltage or power-control API is loaded.
use super::*;
use std::ptr::null_mut;

#[repr(C)]
#[derive(Default)]
struct Init {
    size: u32,
    version: u8,
    app: u32,
    flags: u32,
    supported: u32,
    uid: [u32; 4],
}
#[repr(C)]
#[derive(Default)]
struct Properties {
    size: u32,
    version: u8,
    kind: u32,
    max: f64,
}
type Enumerate = unsafe extern "C" fn(Handle, *mut u32, *mut Handle) -> i32;
type Temperature = unsafe extern "C" fn(Handle, *mut f64) -> i32;

pub(super) struct Igcl {
    api: Handle,
    sensor: Handle,
    state: Temperature,
    close: unsafe extern "C" fn(Handle) -> i32,
    _library: Library,
}

unsafe fn enumerate(f: Enumerate, h: Handle) -> Option<Vec<Handle>> {
    let mut count = 0;
    if f(h, &mut count, null_mut()) != 0 || !(1..=64).contains(&count) {
        return None;
    }
    let mut handles = vec![null_mut(); count as usize];
    if f(h, &mut count, handles.as_mut_ptr()) != 0 || count as usize > handles.len() {
        return None;
    }
    handles.truncate(count as usize);
    (!handles.iter().any(|v| v.is_null())).then_some(handles)
}

impl Igcl {
    pub(super) fn open() -> Option<Self> {
        let lib = Library::system(
            &"ControlLib.dll"
                .encode_utf16()
                .chain(Some(0))
                .collect::<Vec<_>>(),
        )?;
        // IGCL owns enumerated handles until ctlClose. Callers fill Size and
        // request revision zero for the stable, common struct fields.
        unsafe {
            let init: unsafe extern "C" fn(*mut Init, *mut Handle) -> i32 =
                lib.symbol(c"ctlInit")?;
            let close = lib.symbol(c"ctlClose")?;
            let devices = lib.symbol(c"ctlEnumerateDevices")?;
            let sensors = lib.symbol(c"ctlEnumTemperatureSensors")?;
            let props: unsafe extern "C" fn(Handle, *mut Properties) -> i32 =
                lib.symbol(c"ctlTemperatureGetProperties")?;
            let state = lib.symbol(c"ctlTemperatureGetState")?;
            let mut args = Init {
                size: size_of::<Init>() as u32,
                app: 0x10001,
                flags: 1,
                ..Default::default()
            };
            let mut api = null_mut();
            if init(&mut args, &mut api) != 0 || api.is_null() {
                return None;
            }
            let mut reader = Self {
                api,
                sensor: null_mut(),
                state,
                close,
                _library: lib,
            };
            let cards = enumerate(devices, api)?;
            let [card] = cards.as_slice() else {
                return None;
            };
            for sensor in enumerate(sensors, *card)? {
                let mut info = Properties {
                    size: size_of::<Properties>() as u32,
                    ..Default::default()
                };
                if props(sensor, &mut info) == 0 && info.kind == 1 {
                    reader.sensor = sensor;
                    return Some(reader);
                }
            }
            None
        }
    }
}
impl Reader for Igcl {
    fn read(&self) -> Option<NvmlReading> {
        let mut value = f64::NAN;
        let status = unsafe { (self.state)(self.sensor, &mut value) };
        Some(NvmlReading {
            name: "Intel GPU (IGCL)".into(),
            temp_c: Some(measured(status, value, 150.)?),
            ..Default::default()
        })
    }
}
impl Drop for Igcl {
    fn drop(&mut self) {
        unsafe {
            (self.close)(self.api);
        }
    }
}
#[test]
fn intel_c_abi_and_enumeration_limit() {
    assert_eq!((size_of::<Init>(), size_of::<Properties>()), (36, 24));
    assert_eq!(std::mem::offset_of!(Init, flags), 12);
    assert_eq!(std::mem::offset_of!(Properties, kind), 8);
    unsafe extern "C" fn too_many(_: Handle, n: *mut u32, _: *mut Handle) -> i32 {
        *n = u32::MAX;
        0
    }
    assert!(unsafe { enumerate(too_many, null_mut()) }.is_none());
}
