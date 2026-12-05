use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::Mutex as StdMutex;

use windows_sys::Win32::Foundation::{
    CloseHandle, DuplicateHandle, HANDLE, INVALID_HANDLE_VALUE, DUPLICATE_CLOSE_SOURCE,
    DUPLICATE_SAME_ACCESS,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Threading::{
    CreateEventW, CreateMutexW, GetCurrentProcess, GetExitCodeProcess, OpenProcess,
    QueryFullProcessImageNameW, TerminateProcess, WaitForSingleObject, PROCESS_DUP_HANDLE,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
};

#[link(name = "ntdll")]
extern "system" {
    fn NtQuerySystemInformation(class: i32, buffer: *mut c_void, len: u32, out_len: *mut u32) -> i32;
    fn NtQueryObject(handle: HANDLE, class: i32, buffer: *mut c_void, len: u32, out_len: *mut u32) -> i32;
}

#[repr(C)]
struct HandleEntry {
    object: usize,
    unique_process_id: usize,
    handle_value: usize,
    granted_access: u32,
    creator_back_trace_index: u16,
    object_type_index: u16,
    handle_attributes: u32,
    reserved: u32,
}

#[allow(dead_code)]
struct SendHandle(HANDLE);
unsafe impl Send for SendHandle {}
unsafe impl Sync for SendHandle {}

static HELD: StdMutex<Vec<SendHandle>> = StdMutex::new(Vec::new());

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn wstr(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

pub fn hold_singletons() -> String {
    let mut held = 0;
    for name in ["ROBLOX_singletonMutex", "ROBLOX_singletonEvent"] {
        let name_w = wide(name);
        unsafe {
            let h = CreateMutexW(std::ptr::null(), 1, name_w.as_ptr());
            if h.is_null() {
                continue;
            }
            // 0 = acquired, 0x80 = abandoned mutex (we own it now); anything
            // else means another launcher process already owns the singleton.
            let wait = WaitForSingleObject(h, 0);
            if wait == 0 || wait == 0x00000080 {
                held += 1;
            }
            if let Ok(mut list) = HELD.lock() {
                list.push(SendHandle(h));
            }
        }
    }
    if held == 2 {
        "singleton: held".into()
    } else if held == 1 {
        "singleton: partial".into()
    } else {
        "singleton: busy".into()
    }
}

const PROCESS_NAMES: [&str; 6] = [
    "robloxplayerbeta.exe",
    "robloxplayerinstaller.exe",
    "robloxplayerlauncher.exe",
    "robloxcrashhandler.exe",
    "robloxstudiobeta.exe",
    "robloxstudiolauncherbeta.exe",
];

pub fn roblox_pids() -> Vec<u32> {
    let mut out = Vec::new();
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap.is_null() || snap == INVALID_HANDLE_VALUE {
            return out;
        }
        let mut pe: PROCESSENTRY32W = std::mem::zeroed();
        pe.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        if Process32FirstW(snap, &mut pe) != 0 {
            loop {
                let exe = wstr(&pe.szExeFile).to_lowercase();
                if PROCESS_NAMES.contains(&exe.as_str()) {
                    out.push(pe.th32ProcessID);
                }
                if Process32NextW(snap, &mut pe) == 0 {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
    }
    out
}

pub fn roblox_player_pids() -> Vec<u32> {
    let mut out = Vec::new();
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap.is_null() || snap == INVALID_HANDLE_VALUE {
            return out;
        }
        let mut pe: PROCESSENTRY32W = std::mem::zeroed();
        pe.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        if Process32FirstW(snap, &mut pe) != 0 {
            loop {
                if wstr(&pe.szExeFile).eq_ignore_ascii_case("RobloxPlayerBeta.exe") {
                    out.push(pe.th32ProcessID);
                }
                if Process32NextW(snap, &mut pe) == 0 {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
    }
    out
}

pub fn running_client_dir() -> Option<PathBuf> {
    for pid in roblox_player_pids() {
        unsafe {
            let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if h.is_null() {
                continue;
            }
            let mut buf = [0u16; 1024];
            let mut len = buf.len() as u32;
            let ok = QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut len);
            let _ = CloseHandle(h);
            if ok != 0 && len > 0 {
                let path = String::from_utf16_lossy(&buf[..len as usize]);
                if let Some(parent) = Path::new(&path).parent() {
                    return Some(parent.to_path_buf());
                }
            }
        }
    }
    None
}

fn find_exes(dir: &Path, depth: u32, out: &mut Vec<PathBuf>) {
    if depth > 5 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            find_exes(&p, depth + 1, out);
        } else if p
            .file_name()
            .and_then(|n| n.to_str())
            .map(|n| n.eq_ignore_ascii_case("RobloxPlayerBeta.exe"))
            .unwrap_or(false)
        {
            out.push(p);
        }
    }
}

pub fn resolve_client_in_path(path: &str) -> Option<PathBuf> {
    let trimmed = path.trim().trim_matches('"');
    let p = Path::new(trimmed);
    if p.extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("exe"))
        .unwrap_or(false)
        && p.is_file()
    {
        return p.parent().map(Path::to_path_buf);
    }
    let direct = p.join("RobloxPlayerBeta.exe");
    if direct.is_file() {
        return Some(p.to_path_buf());
    }
    if !p.is_dir() {
        return None;
    }
    let mut found = Vec::new();
    find_exes(p, 0, &mut found);
    found
        .into_iter()
        .filter_map(|f| {
            let mtime = std::fs::metadata(&f).and_then(|m| m.modified()).ok()?;
            f.parent().map(Path::to_path_buf).map(|d| (mtime, d))
        })
        .max_by_key(|(t, _)| t.to_owned())
        .map(|(_, d)| d)
}

pub fn resolve_client(custom_dir: &str) -> Option<(PathBuf, String)> {
    if !custom_dir.trim().is_empty() {
        if let Some(forced) = resolve_client_in_path(custom_dir) {
            return Some((forced, "custom".into()));
        }
    }
    let local = crate::store::local_appdata();
    for root_name in ["Bloxstrap", "Fishstrap", "Voidstrap", "Froststrap", "Roblox"] {
        let root = local.join(root_name);
        if !root.is_dir() {
            continue;
        }
        let mut found = Vec::new();
        find_exes(&root, 0, &mut found);
        let best = found
            .into_iter()
            .filter_map(|f| {
                let mtime = std::fs::metadata(&f).and_then(|m| m.modified()).ok()?;
                f.parent().map(Path::to_path_buf).map(|d| (mtime, d))
            })
            .max_by_key(|(t, _)| t.to_owned())
            .map(|(_, d)| d);
        if let Some(dir) = best {
            return Some((dir, root_name.to_string()));
        }
    }
    None
}

pub fn client_label(custom_dir: &str) -> String {
    match resolve_client(custom_dir) {
        Some((dir, source)) => {
            let ver = dir
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("client")
                .to_string();
            if source == "Roblox" {
                ver
            } else {
                format!("{source} · {ver}")
            }
        }
        None => "Roblox not found".into(),
    }
}

pub fn start_client(uri: &str, custom_dir: &str) -> Result<(u32, PathBuf), String> {
    let dir = resolve_client(custom_dir)
        .map(|(directory, _)| directory)
        .or_else(running_client_dir)
        .ok_or_else(|| "no Roblox client found".to_string())?;
    let exe = dir.join("RobloxPlayerBeta.exe");
    if !exe.is_file() {
        return Err(format!("exe missing in {}", dir.display()));
    }
    let size = std::fs::metadata(&exe).map(|m| m.len()).unwrap_or(0);
    if size < 5_000_000 {
        return Err(format!("{} is a stub", exe.display()));
    }
    let child = std::process::Command::new(&exe)
        .current_dir(&dir)
        .arg(uri)
        .spawn()
        .map_err(|e| format!("spawn {}: {e}", exe.display()))?;
    Ok((child.id(), exe))
}

pub fn process_alive(pid: u32) -> bool {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return false;
        }
        let mut code: u32 = 0;
        let ok = GetExitCodeProcess(h, &mut code);
        let _ = CloseHandle(h);
        ok != 0 && code == 259
    }
}

pub fn kill_process(pid: u32) -> bool {
    unsafe {
        let h = OpenProcess(PROCESS_TERMINATE, 0, pid);
        if h.is_null() {
            return false;
        }
        let ok = TerminateProcess(h, 1);
        let _ = CloseHandle(h);
        ok != 0
    }
}

fn query_handle_table() -> Option<Vec<u8>> {
    let mut size: usize = 1 << 20;
    for _ in 0..8 {
        let mut buf = vec![0u8; size];
        let mut needed: u32 = 0;
        let status = unsafe {
            NtQuerySystemInformation(64, buf.as_mut_ptr() as *mut c_void, size as u32, &mut needed)
        };
        if status == 0 {
            return Some(buf);
        }
        if status as u32 == 0xC0000004 {
            size = if needed > 0 { needed as usize + (1 << 16) } else { size * 2 };
            continue;
        }
        return None;
    }
    None
}

fn query_object_string(handle: HANDLE, info_class: i32) -> Option<String> {
    let mut buf = vec![0u8; 4096];
    let status = unsafe {
        NtQueryObject(handle, info_class, buf.as_mut_ptr() as *mut c_void, buf.len() as u32, std::ptr::null_mut())
    };
    if status != 0 {
        return None;
    }
    let len = unsafe { std::ptr::read_unaligned(buf.as_ptr() as *const u16) } as usize;
    let str_ptr = unsafe { std::ptr::read_unaligned(buf.as_ptr().add(8) as *const usize) };
    if len == 0 || str_ptr == 0 {
        return None;
    }
    let chars = len / 2;
    let slice = unsafe { std::slice::from_raw_parts(str_ptr as *const u16, chars.min(2048)) };
    Some(String::from_utf16_lossy(slice))
}

pub fn close_client_singletons() -> usize {
    let self_pid = std::process::id();
    let pids: std::collections::HashSet<u32> = roblox_pids().into_iter().collect();
    if pids.is_empty() {
        return 0;
    }

    let (probe_event, probe_mutex) = unsafe {
        (
            CreateEventW(std::ptr::null(), 0, 0, std::ptr::null()),
            CreateMutexW(std::ptr::null(), 0, std::ptr::null()),
        )
    };

    let Some(table) = query_handle_table() else {
        unsafe {
            if !probe_event.is_null() {
                CloseHandle(probe_event);
            }
            if !probe_mutex.is_null() {
                CloseHandle(probe_mutex);
            }
        }
        return 0;
    };

    let mut closed = 0usize;
    let mut event_type: i32 = -1;
    let mut mutant_type: i32 = -1;
    let mut proc_handles: Vec<(u32, HANDLE)> = Vec::new();

    unsafe {
        let count = std::ptr::read_unaligned(table.as_ptr() as *const usize);
        let entry_size = std::mem::size_of::<HandleEntry>();
        let base = table.as_ptr().add(std::mem::size_of::<usize>() * 2);
        let self_proc = GetCurrentProcess();

        for i in 0..count {
            let entry_ptr = base.add(i * entry_size);
            let entry = std::ptr::read_unaligned(entry_ptr as *const HandleEntry);
            let pid = entry.unique_process_id as u32;

            if pid == self_pid {
                let hv = entry.handle_value as isize;
                if event_type < 0 && !probe_event.is_null() && hv == probe_event as isize {
                    event_type = entry.object_type_index as i32;
                }
                if mutant_type < 0 && !probe_mutex.is_null() && hv == probe_mutex as isize {
                    mutant_type = entry.object_type_index as i32;
                }
                continue;
            }
            if !pids.contains(&pid) {
                continue;
            }
            if event_type >= 0 && mutant_type >= 0 {
                let t = entry.object_type_index as i32;
                if t != event_type && t != mutant_type {
                    continue;
                }
            }

            let hproc = match proc_handles.iter().find(|(p, _)| *p == pid).map(|(_, h)| *h) {
                Some(h) => h,
                None => {
                    let h = OpenProcess(PROCESS_DUP_HANDLE, 0, pid);
                    proc_handles.push((pid, h));
                    h
                }
            };
            if hproc.is_null() {
                continue;
            }

            let handle_value = entry.handle_value as usize as HANDLE;
            let mut dup: HANDLE = std::ptr::null_mut();
            if DuplicateHandle(
                hproc,
                handle_value,
                self_proc,
                &mut dup,
                0,
                0,
                DUPLICATE_SAME_ACCESS,
            ) == 0
            {
                continue;
            }

            let mut matched = false;
            if let Some(t) = query_object_string(dup, 2) {
                if t == "Event" || t == "Mutant" || t == "Semaphore" {
                    if let Some(n) = query_object_string(dup, 1) {
                        if n.to_lowercase().contains("roblox_singleton") {
                            matched = true;
                        }
                    }
                }
            }
            let _ = CloseHandle(dup);

            if !matched {
                continue;
            }

            let mut closed_handle: HANDLE = std::ptr::null_mut();
            if DuplicateHandle(
                hproc,
                handle_value,
                self_proc,
                &mut closed_handle,
                0,
                0,
                DUPLICATE_CLOSE_SOURCE,
            ) != 0
            {
                if !closed_handle.is_null() {
                    let _ = CloseHandle(closed_handle);
                }
                closed += 1;
            }
        }

        for (_, h) in proc_handles {
            if !h.is_null() {
                let _ = CloseHandle(h);
            }
        }
        if !probe_event.is_null() {
            let _ = CloseHandle(probe_event);
        }
        if !probe_mutex.is_null() {
            let _ = CloseHandle(probe_mutex);
        }
    }
    closed
}
