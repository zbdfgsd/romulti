use std::path::PathBuf;

pub struct BypassProfile {
    pub id: i64,
    pub name: &'static str,
    pub mode_args: &'static str,
    pub use_blacklist: bool,
}

pub const PROFILES: [BypassProfile; 5] = [
    BypassProfile { id: 0, name: "-5 · Roblox domains only (recommended)", mode_args: "-5", use_blacklist: true },
    BypassProfile { id: 1, name: "-6 · Roblox domains only", mode_args: "-6", use_blacklist: true },
    BypassProfile { id: 2, name: "-5 · ALL traffic (stronger)", mode_args: "-5", use_blacklist: false },
    BypassProfile { id: 3, name: "-6 · ALL traffic (strongest)", mode_args: "-6", use_blacklist: false },
    BypassProfile { id: 4, name: "-1 · Roblox domains, light", mode_args: "-1", use_blacklist: true },
];

const DOMAINS: [&str; 10] = [
    "roblox.com", "rbxcdn.com", "robloxapp.com", "rbxcdn.net", "rbxtrk.com",
    "rbxinfra.com", "rbxinfra.net", "arkoselabs.com", "cdngc.net", "cdngs.net",
];

pub fn bypass_dir() -> PathBuf {
    crate::store::data_dir().join("Bypass")
}

fn list_file() -> PathBuf {
    bypass_dir().join("roblox-list.txt")
}

pub fn profile(profile_id: i64) -> &'static BypassProfile {
    PROFILES.iter().find(|p| p.id == profile_id).unwrap_or(&PROFILES[0])
}

pub fn find_exe() -> Option<PathBuf> {
    let dir = bypass_dir();
    if !dir.is_dir() {
        return None;
    }
    let mut found = Vec::new();
    find_named(&dir, "goodbyedpi.exe", 0, &mut found);
    if found.is_empty() {
        return None;
    }
    found
        .iter()
        .find(|p| p.to_string_lossy().contains("64"))
        .cloned()
        .or_else(|| found.into_iter().next())
}

fn find_named(dir: &std::path::Path, name: &str, depth: u32, out: &mut Vec<PathBuf>) {
    if depth > 4 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            find_named(&p, name, depth + 1, out);
        } else if p
            .file_name()
            .and_then(|n| n.to_str())
            .map(|n| n.eq_ignore_ascii_case(name))
            .unwrap_or(false)
        {
            out.push(p);
        }
    }
}

pub fn is_running() -> bool {
    unsafe {
        use windows_sys::Win32::System::Diagnostics::ToolHelp::*;
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap.is_null() || snap == windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE {
            return false;
        }
        let mut pe: PROCESSENTRY32W = std::mem::zeroed();
        pe.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut yes = false;
        if Process32FirstW(snap, &mut pe) != 0 {
            loop {
                let end = pe.szExeFile.iter().position(|&c| c == 0).unwrap_or(pe.szExeFile.len());
                let exe = String::from_utf16_lossy(&pe.szExeFile[..end]).to_lowercase();
                if exe == "goodbyedpi.exe" {
                    yes = true;
                    break;
                }
                if Process32NextW(snap, &mut pe) == 0 {
                    break;
                }
            }
        }
        let _ = windows_sys::Win32::Foundation::CloseHandle(snap);
        yes
    }
}

pub fn start(profile_id: i64) -> Result<(), String> {
    let exe = find_exe().ok_or("GoodbyeDPI is not downloaded yet.")?;
    let _ = std::fs::create_dir_all(bypass_dir());
    std::fs::write(list_file(), DOMAINS.join("\n") + "\n").map_err(|e| e.to_string())?;
    let p = profile(profile_id);
    let mut args = format!(
        "{} --dns-addr 77.88.8.8 --dns-port 1253 --dnsv6-addr 2a02:6b8::feed:0ff --dnsv6-port 1253",
        p.mode_args
    );
    if p.use_blacklist {
        args.push_str(&format!(" --blacklist \"{}\"", list_file().display()));
    }
    let dir = exe.parent().map(|d| d.to_path_buf()).unwrap_or_default();
    let args_wide: Vec<u16> = args.encode_utf16().chain(std::iter::once(0)).collect();
    let exe_wide: Vec<u16> = exe.to_string_lossy().encode_utf16().chain(std::iter::once(0)).collect();
    let verb: Vec<u16> = "runas".encode_utf16().chain(std::iter::once(0)).collect();
    let dir_wide: Vec<u16> = dir.to_string_lossy().encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        use windows_sys::Win32::UI::Shell::ShellExecuteExW;
        use windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE;
        let mut sei: windows_sys::Win32::UI::Shell::SHELLEXECUTEINFOW = std::mem::zeroed();
        sei.cbSize = std::mem::size_of::<windows_sys::Win32::UI::Shell::SHELLEXECUTEINFOW>() as u32;
        sei.fMask = 0x00000040;
        sei.lpVerb = verb.as_ptr();
        sei.lpFile = exe_wide.as_ptr();
        sei.lpParameters = args_wide.as_ptr();
        sei.lpDirectory = dir_wide.as_ptr();
        sei.nShow = SW_HIDE;
        if ShellExecuteExW(&mut sei) == 0 {
            return Err(format!("ShellExecute failed (code {})", sei.hInstApp as isize));
        }
    }
    for _ in 0..10 {
        if is_running() {
            return Ok(());
        }
        std::thread::sleep(std::time::Duration::from_millis(400));
    }
    Err("The process didn't appear — maybe the UAC prompt was declined.".into())
}

pub fn stop() {
    unsafe {
        use windows_sys::Win32::System::Diagnostics::ToolHelp::*;
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap.is_null() || snap == windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE {
            return;
        }
        let mut pe: PROCESSENTRY32W = std::mem::zeroed();
        pe.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut pids = Vec::new();
        if Process32FirstW(snap, &mut pe) != 0 {
            loop {
                let end = pe.szExeFile.iter().position(|&c| c == 0).unwrap_or(pe.szExeFile.len());
                let exe = String::from_utf16_lossy(&pe.szExeFile[..end]).to_lowercase();
                if exe == "goodbyedpi.exe" {
                    pids.push(pe.th32ProcessID);
                }
                if Process32NextW(snap, &mut pe) == 0 {
                    break;
                }
            }
        }
        let _ = windows_sys::Win32::Foundation::CloseHandle(snap);
        for pid in pids {
            let h = windows_sys::Win32::System::Threading::OpenProcess(
                windows_sys::Win32::System::Threading::PROCESS_TERMINATE,
                0,
                pid,
            );
            if !h.is_null() {
                let _ = windows_sys::Win32::System::Threading::TerminateProcess(h, 1);
                let _ = windows_sys::Win32::Foundation::CloseHandle(h);
            }
        }
    }
}

pub fn download() -> Result<(), String> {
    let resp = crate::http::request(
        "GET",
        "https://api.github.com/repos/ValdikSS/GoodbyeDPI/releases/latest",
        &[("User-Agent".into(), "RoMulti/1.0".into()), ("Accept".into(), "application/vnd.github+json".into())],
        None,
        15_000,
    )?;
    if resp.status / 100 != 2 {
        return Err(format!("github API: HTTP {}", resp.status));
    }
    let v: serde_json::Value = serde_json::from_slice(&resp.body).map_err(|e| e.to_string())?;
    let mut url: Option<String> = None;
    if let Some(assets) = v["assets"].as_array() {
        for a in assets {
            let name = a["name"].as_str().unwrap_or("");
            if name.to_lowercase().ends_with(".zip") && !name.to_lowercase().contains("installer") {
                url = a["browser_download_url"].as_str().map(str::to_string);
                if url.is_some() {
                    break;
                }
            }
        }
    }
    let url = url.ok_or("release asset not found")?;
    let resp = crate::http::request("GET", &url, &[], None, 60_000)?;
    if resp.status / 100 != 2 || resp.body.len() < 10_000 {
        return Err(format!("download: HTTP {} ({} bytes)", resp.status, resp.body.len()));
    }
    let cursor = std::io::Cursor::new(resp.body);
    let mut archive = zip::ZipArchive::new(cursor).map_err(|e| format!("zip: {e}"))?;
    let mut files64: Vec<(String, Vec<u8>)> = Vec::new();
    let mut any_files: Vec<(String, Vec<u8>)> = Vec::new();
    for i in 0..archive.len() {
        let mut f = archive.by_index(i).map_err(|e| format!("zip: {e}"))?;
        if f.is_dir() {
            continue;
        }
        let name = f.name().replace('\\', "/");
        let lower = name.to_lowercase();
        let wanted = lower.ends_with(".exe") || lower.ends_with(".dll") || lower.ends_with(".sys") || lower.ends_with(".txt");
        if !wanted {
            continue;
        }
        let base = lower.rsplit('/').next().unwrap_or("").to_string();
        if base.is_empty() {
            continue;
        }
        let mut buf = Vec::new();
        use std::io::Read;
        f.read_to_end(&mut buf).map_err(|e| e.to_string())?;
        let is_64 = lower.contains("x64") || base == "windivert64.sys";
        let is_32 = lower.contains("x86") || lower.contains("win32") || base == "windivert32.sys";
        any_files.push((base.clone(), buf.clone()));
        // Prefer the 64-bit set so x86 and x64 files can't overwrite each
        // other when the archive layout is flattened into one folder.
        if is_64 || (!is_32 && (base.contains("goodbyedpi") || base.starts_with("windivert") || base.ends_with(".txt"))) {
            files64.push((base, buf));
        }
    }
    if files64.is_empty() && any_files.is_empty() {
        return Err("service files not found in the archive".into());
    }
    let picked = if files64.is_empty() { any_files } else { files64 };
    let dst = bypass_dir();
    std::fs::create_dir_all(&dst).map_err(|e| e.to_string())?;
    for (name, bytes) in picked {
        std::fs::write(dst.join(name), bytes).map_err(|e| e.to_string())?;
    }
    if find_exe().is_none() {
        return Err("install failed — exe not found after extraction".into());
    }
    Ok(())
}

pub fn test_cdn() -> String {
    let api_check = crate::http::request(
        "GET",
        "https://thumbnails.roblox.com/v1/users/avatar-headshot?userIds=1&size=150x150&format=Png&isCircular=false",
        &[],
        None,
        9_000,
    );
    if let Ok(resp) = api_check {
        if resp.status / 100 == 2 {
            if let Ok(v) = serde_json::from_slice::<serde_json::Value>(&resp.body) {
                if let Some(img) = v["data"][0]["imageUrl"].as_str() {
                    if let Ok(img_resp) = crate::http::request("GET", img, &[], None, 9_000) {
                        if img_resp.status / 100 == 2 && img_resp.body.len() > 100 {
                            return format!(
                                "OK - Roblox CDN image loaded fine ({} KB) — restart the Roblox client and the pictures will appear",
                                img_resp.body.len() / 1024
                            );
                        }
                    }
                }
            }
        }
    }
    match crate::http::request("GET", "https://t7.rbxcdn.com/", &[], None, 9_000) {
        Ok(resp) => format!(
            "OK - CDN host answered (HTTP {}) — restart the Roblox client and check the pictures again",
            resp.status
        ),
        Err(e) => format!("CDN is unreachable: {e}"),
    }
}
