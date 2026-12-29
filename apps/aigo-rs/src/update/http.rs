//! Fixed-origin anonymous WinHTTP client. Handles only live on the request thread.
use super::{Response, LIMIT};
use std::{
    ffi::c_void,
    ptr::{null, null_mut},
    time::{Duration, Instant},
};
use windows_sys::{core::w, Win32::Networking::WinHttp::*};

struct Handle(*mut c_void);
impl Handle {
    fn new(p: *mut c_void) -> Option<Self> {
        (!p.is_null()).then(|| Self(p))
    }
    fn header(&self, kind: u32, name: *const u16) -> Option<String> {
        let mut buf = [0u16; 256];
        let mut len = std::mem::size_of_val(&buf) as u32;
        // WinHTTP reports byte counts excluding the terminating NUL.
        unsafe {
            if WinHttpQueryHeaders(
                self.0,
                kind,
                name,
                buf.as_mut_ptr().cast(),
                &mut len,
                null_mut(),
            ) == 0
            {
                return None;
            }
        }
        String::from_utf16(buf.get(..len as usize / 2)?).ok()
    }
}
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            WinHttpCloseHandle(self.0);
        }
    }
}

pub(super) fn get(etag: Option<&str>, valid: &dyn Fn() -> bool) -> Option<Response> {
    let end = Instant::now() + Duration::from_secs(15);
    let alive = || Instant::now() < end && valid();
    let agent: Vec<u16> = concat!("AIGO-RS/", env!("CARGO_PKG_VERSION"), "\0")
        .encode_utf16()
        .collect();
    let mut headers = "Accept: application/vnd.github+json\r\n".to_owned();
    if let Some(tag) = etag.filter(|s| super::safe_etag(s)) {
        headers.push_str(&format!("If-None-Match: {tag}\r\n"));
    }
    let headers: Vec<u16> = headers.encode_utf16().collect();
    if !alive() {
        return None;
    }
    // Synchronous API: all strings and buffers outlive each call, handles drop child-first.
    unsafe {
        let session = Handle::new(WinHttpOpen(
            agent.as_ptr(),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            null(),
            null(),
            0,
        ))?;
        if WinHttpSetTimeouts(session.0, 3000, 5000, 3000, 4000) == 0 {
            return None;
        }
        let connection = Handle::new(WinHttpConnect(session.0, w!("api.github.com"), 443, 0))?;
        let request = Handle::new(WinHttpOpenRequest(
            connection.0,
            w!("GET"),
            w!("/repos/PushTracer/aigo-rs/releases/latest"),
            null(),
            null(),
            null(),
            WINHTTP_FLAG_SECURE,
        ))?;
        let disable =
            WINHTTP_DISABLE_REDIRECTS | WINHTTP_DISABLE_COOKIES | WINHTTP_DISABLE_AUTHENTICATION;
        if WinHttpSetOption(
            request.0,
            WINHTTP_OPTION_DISABLE_FEATURE,
            (&disable as *const u32).cast(),
            4,
        ) == 0
            || !alive()
        {
            return None;
        }
        if WinHttpSendRequest(
            request.0,
            headers.as_ptr(),
            headers.len() as u32,
            null(),
            0,
            0,
            0,
        ) == 0
            || !alive()
            || WinHttpReceiveResponse(request.0, null_mut()) == 0
        {
            return None;
        }
        let status = request
            .header(WINHTTP_QUERY_STATUS_CODE, null())?
            .parse()
            .ok()?;
        let mut body = Vec::new();
        if status == 200 {
            let mut buf = [0u8; 8192];
            loop {
                let mut n = 0;
                if !alive()
                    || WinHttpReadData(request.0, buf.as_mut_ptr().cast(), buf.len() as u32, &mut n)
                        == 0
                {
                    return None;
                }
                if n == 0 {
                    break;
                }
                if body.len() + n as usize > LIMIT {
                    return None;
                }
                body.extend_from_slice(&buf[..n as usize]);
            }
        }
        let custom = |name| request.header(WINHTTP_QUERY_CUSTOM, name);
        let retry = request
            .header(WINHTTP_QUERY_RETRY_AFTER, null())
            .and_then(|s| s.parse::<u64>().ok())
            .map(|n| super::now().saturating_add(n));
        let reset = custom(w!("X-RateLimit-Reset")).and_then(|s| s.parse().ok());
        let limited = status == 429
            || (status == 403
                && (retry.is_some()
                    || custom(w!("X-RateLimit-Remaining")).as_deref() == Some("0")));
        alive().then(|| Response {
            status,
            body,
            etag: request.header(WINHTTP_QUERY_ETAG, null()),
            limited,
            retry: retry.or(reset),
        })
    }
}

pub fn open_release() -> bool {
    // No response-supplied URL or executable is ever passed to the shell.
    unsafe {
        windows_sys::Win32::UI::Shell::ShellExecuteW(
            null_mut(),
            w!("open"),
            w!("https://github.com/PushTracer/aigo-rs/releases/latest"),
            null(),
            null(),
            1,
        ) as isize
            > 32
    }
}

pub(super) fn local_time(seconds: u64) -> Option<String> {
    use windows_sys::Win32::{
        Foundation::{FILETIME, SYSTEMTIME},
        System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime},
    };
    let t = seconds.checked_add(11644473600)?.checked_mul(10000000)?;
    let ft = FILETIME {
        dwLowDateTime: t as u32,
        dwHighDateTime: (t >> 32) as u32,
    };
    unsafe {
        let mut utc: SYSTEMTIME = std::mem::zeroed();
        let mut local: SYSTEMTIME = std::mem::zeroed();
        if FileTimeToSystemTime(&ft, &mut utc) == 0
            || SystemTimeToTzSpecificLocalTime(null(), &utc, &mut local) == 0
        {
            return None;
        }
        Some(format!(
            "{:04}-{:02}-{:02} {:02}:{:02}",
            local.wYear, local.wMonth, local.wDay, local.wHour, local.wMinute
        ))
    }
}
