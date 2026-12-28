//! Process, module, and icon enumeration for a 32-bit WOW64 host.
//!
//! 32-bit module snapshots use TH32CS_SNAPMODULE | TH32CS_SNAPMODULE32.
//! A target that cannot be read (no access, or a 64-bit process) yields an
//! empty module list instead of an error.

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};

use serde::Serialize;
use windows::core::PWSTR;
use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE, HWND, LPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, SelectObject, BITMAPINFO,
    BITMAPINFOHEADER, DIB_RGB_COLORS,
};
use windows::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Module32FirstW, Module32NextW, Process32FirstW, Process32NextW,
    MODULEENTRY32W, PROCESSENTRY32W, TH32CS_SNAPMODULE, TH32CS_SNAPMODULE32, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows::Win32::System::SystemInformation::{
    IMAGE_FILE_MACHINE_AMD64, IMAGE_FILE_MACHINE_ARM64, IMAGE_FILE_MACHINE_I386,
    IMAGE_FILE_MACHINE_UNKNOWN,
};
use windows::Win32::System::Threading::{
    GetProcessTimes, IsWow64Process2, OpenProcess, OpenProcessToken, QueryFullProcessImageNameW,
    PROCESS_NAME_WIN32, PROCESS_QUERY_INFORMATION, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_VM_READ,
};
use windows::Win32::UI::Shell::ExtractIconExW;
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyIcon, DrawIconEx, EnumWindows, GetWindowTextLengthW, GetWindowTextW,
    GetWindowThreadProcessId, IsWindowVisible, DI_NORMAL,
};

#[derive(Debug, Clone, Serialize)]
pub struct ProcessInfo {
    pub pid: u32,
    pub name: String,
    pub arch: String,
    pub window_title: Option<String>,
    pub memory_kb: u64,
    pub exe_path: Option<String>,
    pub admin: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct ModuleInfo {
    pub name: String,
    pub path: String,
    pub base_address: u64,
    pub size: u32,
}

#[derive(Debug, Clone)]
pub struct ProcessIcon {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

struct CachedInfo {
    arch: String,
    window_title: Option<String>,
    memory_kb: u64,
    exe_path: Option<String>,
    admin: bool,
}

struct Details {
    arch: String,
    memory_kb: u64,
    exe_path: Option<String>,
    admin: bool,
}

fn cache() -> &'static Mutex<HashMap<u32, CachedInfo>> {
    static CACHE: OnceLock<Mutex<HashMap<u32, CachedInfo>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

struct CachedIcon {
    exe_path: String,
    icon: Option<ProcessIcon>,
}

fn icon_cache() -> &'static Mutex<HashMap<u32, CachedIcon>> {
    static ICONS: OnceLock<Mutex<HashMap<u32, CachedIcon>>> = OnceLock::new();
    ICONS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn trimmed(buf: &[u16]) -> String {
    let end = buf.iter().position(|unit| *unit == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

/// Modules of a 32-bit target. Inaccessible and 64-bit targets return empty.
pub fn enumerate_modules(pid: u32) -> Vec<ModuleInfo> {
    let mut modules = Vec::new();
    let Ok(snapshot) = (unsafe {
        CreateToolhelp32Snapshot(TH32CS_SNAPMODULE | TH32CS_SNAPMODULE32, pid)
    }) else {
        return modules;
    };

    let mut entry = MODULEENTRY32W {
        dwSize: std::mem::size_of::<MODULEENTRY32W>() as u32,
        ..Default::default()
    };
    if unsafe { Module32FirstW(snapshot, &mut entry) }.is_ok() {
        loop {
            let name = trimmed(&entry.szModule);
            let path = trimmed(&entry.szExePath);
            if !name.is_empty() {
                modules.push(ModuleInfo {
                    name,
                    path,
                    base_address: entry.modBaseAddr as u64,
                    size: entry.modBaseSize,
                });
            }
            if unsafe { Module32NextW(snapshot, &mut entry) }.is_err() {
                break;
            }
        }
    }
    let _ = unsafe { CloseHandle(snapshot) };
    modules
}

pub fn enumerate_processes_fast() -> Vec<ProcessInfo> {
    let mut processes = Vec::new();
    let Ok(snapshot) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
        return processes;
    };
    let mut entry = PROCESSENTRY32W {
        dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    if unsafe { Process32FirstW(snapshot, &mut entry) }.is_ok() {
        loop {
            let pid = entry.th32ProcessID;
            let name = trimmed(&entry.szExeFile);
            if !name.is_empty() {
                let cached = cache().lock().ok().and_then(|map| {
                    map.get(&pid).map(|item| CachedInfo {
                        arch: item.arch.clone(),
                        window_title: item.window_title.clone(),
                        memory_kb: item.memory_kb,
                        exe_path: item.exe_path.clone(),
                        admin: item.admin,
                    })
                });
                if let Some(cached) = cached {
                    let arch = detect_arch(pid);
                    remember(pid, &arch, cached.window_title.clone(), cached.memory_kb, cached.exe_path.clone(), cached.admin);
                    processes.push(ProcessInfo {
                        pid,
                        name,
                        arch,
                        window_title: cached.window_title,
                        memory_kb: cached.memory_kb,
                        exe_path: cached.exe_path,
                        admin: cached.admin,
                    });
                } else {
                    let details = query_details(pid, false);
                    remember(pid, &details.arch, None, 0, details.exe_path.clone(), details.admin);
                    processes.push(ProcessInfo {
                        pid,
                        name,
                        arch: details.arch,
                        window_title: None,
                        memory_kb: 0,
                        exe_path: details.exe_path,
                        admin: details.admin,
                    });
                }
            }
            if unsafe { Process32NextW(snapshot, &mut entry) }.is_err() {
                break;
            }
        }
    }
    let _ = unsafe { CloseHandle(snapshot) };
    processes
}

pub fn enumerate_processes_full() -> Vec<ProcessInfo> {
    let mut processes = Vec::new();
    let Ok(snapshot) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
        return processes;
    };
    let mut titles = collect_window_titles();
    let mut entry = PROCESSENTRY32W {
        dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    if unsafe { Process32FirstW(snapshot, &mut entry) }.is_ok() {
        loop {
            let pid = entry.th32ProcessID;
            let name = trimmed(&entry.szExeFile);
            if !name.is_empty() {
                let details = query_details(pid, true);
                let window_title = titles.remove(&pid);
                remember(
                    pid,
                    &details.arch,
                    window_title.clone(),
                    details.memory_kb,
                    details.exe_path.clone(),
                    details.admin,
                );
                processes.push(ProcessInfo {
                    pid,
                    name,
                    arch: details.arch,
                    window_title,
                    memory_kb: details.memory_kb,
                    exe_path: details.exe_path,
                    admin: details.admin,
                });
            }
            if unsafe { Process32NextW(snapshot, &mut entry) }.is_err() {
                break;
            }
        }
    }
    let _ = unsafe { CloseHandle(snapshot) };
    let live: HashSet<u32> = processes.iter().map(|process| process.pid).collect();
    if let Ok(mut map) = cache().lock() {
        map.retain(|pid, _| live.contains(pid));
    }
    if let Ok(mut map) = icon_cache().lock() {
        map.retain(|pid, _| live.contains(pid));
    }
    processes
}

pub fn get_process_icon(pid: u32) -> Option<String> {
    let icon = get_process_icon_rgba(pid)?;
    let bytes = icon_png(&icon)?;
    let encoded = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, &bytes);
    Some(format!("data:image/png;base64,{encoded}"))
}

pub fn get_process_icon_rgba(pid: u32) -> Option<ProcessIcon> {
    let exe_path = cache()
        .lock()
        .ok()
        .and_then(|map| map.get(&pid).and_then(|item| item.exe_path.clone()))
        .or_else(|| exe_path_of(pid))?;
    if let Ok(map) = icon_cache().lock() {
        if let Some(cached) = map.get(&pid) {
            if cached.exe_path.eq_ignore_ascii_case(&exe_path) {
                return cached.icon.clone();
            }
        }
    }
    let icon = extract_icon_rgba(&exe_path);
    if let Ok(mut map) = icon_cache().lock() {
        map.insert(
            pid,
            CachedIcon {
                exe_path,
                icon: icon.clone(),
            },
        );
    }
    icon
}

pub fn process_start_time(pid: u32) -> Option<u64> {
    let handle = open_query(pid, false)?;
    let mut creation = FILETIME::default();
    let mut exit = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    let result = unsafe {
        GetProcessTimes(handle, &mut creation, &mut exit, &mut kernel, &mut user)
    };
    let _ = unsafe { CloseHandle(handle) };
    result.ok()?;
    Some(((creation.dwHighDateTime as u64) << 32) | creation.dwLowDateTime as u64)
}

fn remember(
    pid: u32,
    arch: &str,
    window_title: Option<String>,
    memory_kb: u64,
    exe_path: Option<String>,
    admin: bool,
) {
    if let Ok(mut map) = cache().lock() {
        map.insert(
            pid,
            CachedInfo {
                arch: arch.to_string(),
                window_title,
                memory_kb,
                exe_path,
                admin,
            },
        );
    }
}

fn open_query(pid: u32, with_vm_read: bool) -> Option<HANDLE> {
    if pid == 0 {
        return None;
    }
    if with_vm_read {
        if let Ok(handle) =
            unsafe { OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, false, pid) }
        {
            return Some(handle);
        }
    }
    unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }
        .or_else(|_| unsafe { OpenProcess(PROCESS_QUERY_INFORMATION, false, pid) })
        .ok()
}

fn query_details(pid: u32, include_memory: bool) -> Details {
    let Some(handle) = open_query(pid, include_memory) else {
        return Details {
            arch: "unknown".into(),
            memory_kb: 0,
            exe_path: None,
            admin: false,
        };
    };
    let details = Details {
        arch: arch_of(handle),
        memory_kb: if include_memory { memory_kb(handle) } else { 0 },
        exe_path: exe_path(handle),
        admin: is_elevated(handle),
    };
    let _ = unsafe { CloseHandle(handle) };
    details
}

fn exe_path_of(pid: u32) -> Option<String> {
    let handle = open_query(pid, false)?;
    let path = exe_path(handle);
    let _ = unsafe { CloseHandle(handle) };
    path
}

fn exe_path(handle: HANDLE) -> Option<String> {
    let mut buf = vec![0u16; 1024];
    let mut len = buf.len() as u32;
    unsafe {
        QueryFullProcessImageNameW(handle, PROCESS_NAME_WIN32, PWSTR::from_raw(buf.as_mut_ptr()), &mut len)
    }
    .ok()
    .map(|_| String::from_utf16_lossy(&buf[..len as usize]))
}

fn detect_arch(pid: u32) -> String {
    let Some(handle) = open_query(pid, false) else {
        return "unknown".into();
    };
    let arch = arch_of(handle);
    let _ = unsafe { CloseHandle(handle) };
    arch
}

/// x86 for a 32-bit or WOW64 process, x64 for a native 64-bit process.
fn arch_of(handle: HANDLE) -> String {
    let mut process_machine = IMAGE_FILE_MACHINE_UNKNOWN;
    let mut native_machine = IMAGE_FILE_MACHINE_UNKNOWN;
    if unsafe { IsWow64Process2(handle, &mut process_machine, Some(&mut native_machine)) }.is_err() {
        return "unknown".into();
    }
    let machine = if process_machine != IMAGE_FILE_MACHINE_UNKNOWN {
        process_machine
    } else {
        native_machine
    };
    match machine {
        IMAGE_FILE_MACHINE_I386 => "x86".into(),
        IMAGE_FILE_MACHINE_AMD64 | IMAGE_FILE_MACHINE_ARM64 => "x64".into(),
        _ => "unknown".into(),
    }
}

fn is_elevated(handle: HANDLE) -> bool {
    let mut token = HANDLE::default();
    if unsafe { OpenProcessToken(handle, TOKEN_QUERY, &mut token) }.is_err() {
        return false;
    }
    let mut elevation = TOKEN_ELEVATION::default();
    let mut returned = 0u32;
    let ok = unsafe {
        GetTokenInformation(
            token,
            TokenElevation,
            Some(&mut elevation as *mut TOKEN_ELEVATION as *mut std::ffi::c_void),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut returned,
        )
    };
    let _ = unsafe { CloseHandle(token) };
    ok.is_ok() && elevation.TokenIsElevated != 0
}

fn memory_kb(handle: HANDLE) -> u64 {
    let mut counters = PROCESS_MEMORY_COUNTERS {
        cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
        ..Default::default()
    };
    if unsafe {
        GetProcessMemoryInfo(handle, &mut counters, std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32)
    }
    .is_ok()
    {
        counters.WorkingSetSize as u64 / 1024
    } else {
        0
    }
}

fn collect_window_titles() -> HashMap<u32, String> {
    let mut titles = HashMap::new();
    let lparam = LPARAM(&mut titles as *mut HashMap<u32, String> as isize);
    let _ = unsafe { EnumWindows(Some(enum_window), lparam) };
    titles
}

unsafe extern "system" fn enum_window(hwnd: HWND, lparam: LPARAM) -> windows::Win32::Foundation::BOOL {
    let titles = unsafe { &mut *(lparam.0 as *mut HashMap<u32, String>) };
    if !unsafe { IsWindowVisible(hwnd) }.as_bool() {
        return windows::Win32::Foundation::BOOL::from(true);
    }
    let text_len = unsafe { GetWindowTextLengthW(hwnd) };
    if text_len == 0 {
        return windows::Win32::Foundation::BOOL::from(true);
    }
    let mut window_pid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut window_pid)) };
    if window_pid == 0 {
        return windows::Win32::Foundation::BOOL::from(true);
    }
    let mut buf = vec![0u16; (text_len + 1) as usize];
    let len = unsafe { GetWindowTextW(hwnd, &mut buf) };
    if len > 0 {
        titles.insert(window_pid, String::from_utf16_lossy(&buf[..len as usize]));
    }
    windows::Win32::Foundation::BOOL::from(true)
}

fn extract_icon_rgba(exe_path: &str) -> Option<ProcessIcon> {
    let wide: Vec<u16> = exe_path.encode_utf16().chain(std::iter::once(0)).collect();
    let mut small = windows::Win32::UI::WindowsAndMessaging::HICON::default();
    let count = unsafe {
        ExtractIconExW(windows::core::PCWSTR(wide.as_ptr()), 0, None, Some(&mut small), 1)
    };
    if count == 0 || small.is_invalid() {
        return None;
    }
    let icon = icon_rgba(small);
    let _ = unsafe { DestroyIcon(small) };
    icon
}

fn icon_rgba(icon: windows::Win32::UI::WindowsAndMessaging::HICON) -> Option<ProcessIcon> {
    const SIZE: i32 = 24;
    let screen = unsafe { CreateCompatibleDC(None) };
    if screen.is_invalid() {
        return None;
    }
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: SIZE,
            biHeight: -SIZE,
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        },
        bmiColors: [Default::default()],
    };
    let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
    let bitmap = match unsafe { CreateDIBSection(screen, &info, DIB_RGB_COLORS, &mut bits, None, 0) } {
        Ok(bitmap) if !bitmap.is_invalid() => bitmap,
        _ => {
            let _ = unsafe { DeleteDC(screen) };
            return None;
        }
    };
    let previous = unsafe { SelectObject(screen, bitmap) };
    if previous.is_invalid() {
        let _ = unsafe { DeleteObject(bitmap) };
        let _ = unsafe { DeleteDC(screen) };
        return None;
    }
    let _ = unsafe { DrawIconEx(screen, 0, 0, icon, SIZE, SIZE, 0, None, DI_NORMAL) };
    let pixels = (SIZE * SIZE) as usize;
    let raw = unsafe { std::slice::from_raw_parts(bits as *const u8, pixels * 4) };
    let mut rgba = vec![0u8; pixels * 4];
    for (index, chunk) in raw.chunks_exact(4).enumerate() {
        rgba[index * 4] = chunk[2];
        rgba[index * 4 + 1] = chunk[1];
        rgba[index * 4 + 2] = chunk[0];
        rgba[index * 4 + 3] = chunk[3];
    }
    let _ = unsafe { SelectObject(screen, previous) };
    let _ = unsafe { DeleteObject(bitmap) };
    let _ = unsafe { DeleteDC(screen) };

    Some(ProcessIcon {
        width: SIZE as u32,
        height: SIZE as u32,
        rgba,
    })
}

fn icon_png(icon: &ProcessIcon) -> Option<Vec<u8>> {
    let mut png_bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut png_bytes, icon.width, icon.height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().ok()?;
    writer.write_image_data(&icon.rgba).ok()?;
    writer.finish().ok()?;
    Some(png_bytes)
}
