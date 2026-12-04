use std::ffi::c_void;
use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDIBits, GetWindowDC,
    ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
};
use windows_sys::Win32::Storage::Xps::PrintWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::PW_RENDERFULLCONTENT;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowRect, GetWindowThreadProcessId, IsIconic, IsWindowVisible, PostMessageW,
};

pub fn roblox_windows() -> Vec<(u32, HWND)> {
    let pids: std::collections::HashSet<u32> = crate::launcher::roblox_player_pids().into_iter().collect();
    if pids.is_empty() {
        return Vec::new();
    }
    struct Ctx {
        pids: std::collections::HashSet<u32>,
        out: Vec<(u32, HWND)>,
    }
    unsafe extern "system" fn cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let ctx = &mut *(lparam as *mut Ctx);
        let mut pid: u32 = 0;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if ctx.pids.contains(&pid) && IsWindowVisible(hwnd) != 0 && IsIconic(hwnd) == 0 {
            let mut rc: RECT = std::mem::zeroed();
            if GetWindowRect(hwnd, &mut rc) != 0 && rc.right - rc.left > 50 && rc.bottom - rc.top > 50 {
                ctx.out.push((pid, hwnd));
            }
        }
        1
    }
    let mut ctx = Ctx { pids, out: Vec::new() };
    unsafe {
        let _ = EnumWindows(Some(cb), &mut ctx as *mut Ctx as usize as LPARAM);
    }
    ctx.out
}

pub fn tap_f15(hwnd: HWND) -> bool {
    unsafe {
        PostMessageW(hwnd, 0x0100, 0x7E as WPARAM, 0x003C0001 as LPARAM) != 0
            && PostMessageW(hwnd, 0x0101, 0x7E as WPARAM, 0xC03C0001 as LPARAM) != 0
    }
}

pub fn nudge_anti_afk() -> usize {
    let mut n = 0;
    for (_, hwnd) in roblox_windows() {
        if tap_f15(hwnd) {
            n += 1;
        }
    }
    n
}

pub fn capture_window_png(hwnd: HWND) -> Option<Vec<u8>> {
    unsafe {
        let mut rc: RECT = std::mem::zeroed();
        if GetWindowRect(hwnd, &mut rc) == 0 {
            return None;
        }
        let w = rc.right - rc.left;
        let h = rc.bottom - rc.top;
        if w < 20 || h < 20 || w > 5000 || h > 5000 {
            return None;
        }
        let hdc_wnd = GetWindowDC(hwnd);
        if hdc_wnd.is_null() {
            return None;
        }
        let mem_dc = CreateCompatibleDC(hdc_wnd);
        let bmp = CreateCompatibleBitmap(hdc_wnd, w, h);
        if mem_dc.is_null() || bmp.is_null() {
            if !mem_dc.is_null() {
                DeleteDC(mem_dc);
            }
            if !bmp.is_null() {
                DeleteObject(bmp);
            }
            ReleaseDC(hwnd, hdc_wnd);
            return None;
        }
        let old = SelectObject(mem_dc, bmp as *mut c_void);
        let printed = PrintWindow(hwnd, mem_dc, PW_RENDERFULLCONTENT);

        let mut bi: BITMAPINFO = std::mem::zeroed();
        bi.bmiHeader = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            biSizeImage: (w * h * 4) as u32,
            biXPelsPerMeter: 0,
            biYPelsPerMeter: 0,
            biClrUsed: 0,
            biClrImportant: 0,
        };
        let mut pixels = vec![0u8; (w * h * 4) as usize];
        let got = GetDIBits(mem_dc, bmp, 0, h as u32, pixels.as_mut_ptr() as *mut c_void, &mut bi, DIB_RGB_COLORS);

        SelectObject(mem_dc, old);
        DeleteObject(bmp);
        DeleteDC(mem_dc);
        ReleaseDC(hwnd, hdc_wnd);

        if got == 0 || printed == 0 {
            return None;
        }
        for chunk in pixels.chunks_exact_mut(4) {
            chunk.swap(0, 2);
            chunk[3] = 255;
        }
        let mut png = Vec::new();
        let encoder = image::codecs::png::PngEncoder::new(&mut png);
        let _ = image::ImageEncoder::write_image(
            encoder,
            &pixels,
            w as u32,
            h as u32,
            image::ExtendedColorType::Rgba8,
        );
        if png.len() > 100 {
            Some(png)
        } else {
            None
        }
    }
}

fn sanitize(name: &str) -> String {
    name.chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' })
        .collect()
}

pub fn post_discord(webhook: &str, png: Option<Vec<u8>>, text: &str, file_name: Option<String>) -> Result<(), String> {
    let (secure, rest) = match webhook.strip_prefix("https://") {
        Some(r) => (true, r),
        None => return Err("webhook must be an https url".into()),
    };
    let _ = secure;
    let boundary = "----RoMultiBoundary7d1a9f2c";
    let mut body: Vec<u8> = Vec::new();
    let payload = serde_json::json!({ "content": text }).to_string();
    body.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"payload_json\"\r\nContent-Type: application/json\r\n\r\n{payload}\r\n").as_bytes());
    if let (Some(bytes), Some(fname)) = (png, file_name) {
        body.extend_from_slice(format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"files[0]\"; filename=\"{fname}\"\r\nContent-Type: image/png\r\n\r\n"
        ).as_bytes());
        body.extend_from_slice(&bytes);
        body.extend_from_slice(b"\r\n");
    }
    body.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());

    let resp = crate::http::request(
        "POST",
        &format!("https://{rest}"),
        &[("Content-Type".into(), format!("multipart/form-data; boundary={boundary}"))],
        Some(&body),
        30_000,
    )?;
    if resp.status == 404 {
        return Err("Discord rejected the webhook (404 — wrong url)".into());
    }
    if resp.status / 100 != 2 {
        return Err(format!("discord: HTTP {}", resp.status));
    }
    Ok(())
}

pub fn capture_and_post(webhook: &str, who: &str, hwnd: HWND, label: &str) -> Result<(), String> {
    let png = capture_window_png(hwnd).ok_or("couldn't capture the window")?;
    let file_name = format!("roblox_{}_{}.png", sanitize(who), label.replace([':', ' '], "-"));
    post_discord(webhook, Some(png), &format!("**@{who}** — {label}"), Some(file_name))
}
