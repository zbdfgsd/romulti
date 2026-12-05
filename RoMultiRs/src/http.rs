use std::ffi::c_void;
use windows_sys::Win32::Foundation::GetLastError;
use windows_sys::Win32::Networking::WinInet::*;

pub struct Response {
    pub status: u32,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Response {
    pub fn header(&self, name: &str) -> Option<&str> {
        let want = name.to_ascii_lowercase();
        self.headers
            .iter()
            .find(|(k, _)| k.to_ascii_lowercase() == want)
            .map(|(_, v)| v.as_str())
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

struct NetHandle(*mut c_void);
impl Drop for NetHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { InternetCloseHandle(self.0) };
        }
    }
}

fn win_err(ctx: &str) -> String {
    let code = unsafe { GetLastError() };
    format!("{ctx} (wininet error {code})")
}

pub fn request(
    method: &str,
    url: &str,
    headers: &[(String, String)],
    body: Option<&[u8]>,
    timeout_ms: u32,
) -> Result<Response, String> {
    let (secure, rest) = if let Some(r) = url.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = url.strip_prefix("http://") {
        (false, r)
    } else {
        return Err(format!("unsupported url: {url}"));
    };
    let (host, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    if host.is_empty() {
        return Err(format!("bad url: {url}"));
    }

    unsafe {
        let open = NetHandle(InternetOpenW(
            wide("RoMulti/1.0").as_ptr(),
            INTERNET_OPEN_TYPE_PRECONFIG,
            std::ptr::null(),
            std::ptr::null(),
            0,
        ));
        if open.0.is_null() {
            return Err(win_err("InternetOpen"));
        }
        let ms: u32 = timeout_ms;
        let opt_ptr = &ms as *const u32 as *const c_void;
        let _ = InternetSetOptionW(open.0, INTERNET_OPTION_CONNECT_TIMEOUT, opt_ptr, 4);
        let _ = InternetSetOptionW(open.0, INTERNET_OPTION_SEND_TIMEOUT, opt_ptr, 4);
        let _ = InternetSetOptionW(open.0, INTERNET_OPTION_RECEIVE_TIMEOUT, opt_ptr, 4);

        let port: u16 = if secure { 443 } else { 80 };
        let conn = NetHandle(InternetConnectW(
            open.0,
            wide(host).as_ptr(),
            port,
            std::ptr::null(),
            std::ptr::null(),
            INTERNET_SERVICE_HTTP,
            0,
            0,
        ));
        if conn.0.is_null() {
            return Err(win_err(&format!("connect {host}")));
        }

        let mut flags = INTERNET_FLAG_RELOAD | INTERNET_FLAG_NO_CACHE_WRITE | INTERNET_FLAG_NO_COOKIES;
        if secure {
            flags |= INTERNET_FLAG_SECURE;
        }
        let req = NetHandle(HttpOpenRequestW(
            conn.0,
            wide(method).as_ptr(),
            wide(path).as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            flags,
            0,
        ));
        if req.0.is_null() {
            return Err(win_err("HttpOpenRequest"));
        }

        if !headers.is_empty() {
            let joined = headers
                .iter()
                .map(|(k, v)| format!("{k}: {v}"))
                .collect::<Vec<_>>()
                .join("\r\n");
            let h = wide(&joined);
            let _ = HttpAddRequestHeadersW(
                req.0,
                h.as_ptr(),
                u32::MAX,
                HTTP_ADDREQ_FLAG_ADD_IF_NEW | HTTP_ADDREQ_FLAG_REPLACE,
            );
        }

        let (body_ptr, body_len) = match body {
            Some(b) => (b.as_ptr() as *const c_void, b.len() as u32),
            None => (std::ptr::null(), 0),
        };
        if HttpSendRequestW(req.0, std::ptr::null(), 0, body_ptr as *mut c_void, body_len) == 0 {
            return Err(win_err(&format!("send {method} {host}")));
        }

        let mut status: u32 = 0;
        let mut status_size: u32 = 4;
        if HttpQueryInfoW(
            req.0,
            HTTP_QUERY_STATUS_CODE | HTTP_QUERY_FLAG_NUMBER,
            &mut status as *mut u32 as *mut c_void,
            &mut status_size,
            std::ptr::null_mut(),
        ) == 0
        {
            // Without this the caller would see "HTTP 0" and misjudge the reply.
            return Err(win_err("query status code"));
        }

        let mut out_headers: Vec<(String, String)> = Vec::new();
        let mut raw_len: u32 = 0;
        let _ = HttpQueryInfoW(req.0, HTTP_QUERY_RAW_HEADERS_CRLF, std::ptr::null_mut(), &mut raw_len, std::ptr::null_mut());
        if raw_len > 0 && raw_len < 1_000_000 {
            let mut buf: Vec<u16> = vec![0; (raw_len as usize) / 2 + 2];
            let mut got: u32 = raw_len;
            if HttpQueryInfoW(
                req.0,
                HTTP_QUERY_RAW_HEADERS_CRLF,
                buf.as_mut_ptr() as *mut c_void,
                &mut got,
                std::ptr::null_mut(),
            ) != 0
            {
                let text = widestr(&buf);
                for line in text.lines().skip(1) {
                    if let Some(i) = line.find(':') {
                        out_headers.push((line[..i].trim().to_string(), line[i + 1..].trim().to_string()));
                    }
                }
            }
        }

        let mut body_out: Vec<u8> = Vec::new();
        let mut chunk = [0u8; 16384];
        loop {
            let mut read: u32 = 0;
            if InternetReadFile(req.0, chunk.as_mut_ptr() as *mut c_void, chunk.len() as u32, &mut read) == 0 {
                return Err(win_err("read"));
            }
            if read == 0 {
                break;
            }
            body_out.extend_from_slice(&chunk[..read as usize]);
            if body_out.len() > 8 * 1024 * 1024 {
                break;
            }
        }

        Ok(Response { status, headers: out_headers, body: body_out })
    }
}

fn widestr(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}
