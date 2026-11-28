use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};

use serde::Serialize;
use windows::core::PWSTR;
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, SelectObject, BITMAPINFO,
    BITMAPINFOHEADER, DIB_RGB_COLORS,
};
use windows::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Module32FirstW, Module32NextW, Process32FirstW, Process32NextW,
    MODULEENTRY32W, PROCESSENTRY32W, TH32CS_SNAPMODULE, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows::Win32::System::SystemInformation::{
    IMAGE_FILE_MACHINE_AMD64, IMAGE_FILE_MACHINE_ARM64, IMAGE_FILE_MACHINE_UNKNOWN,
};
use windows::Win32::System::Threading::{
    IsWow64Process2, OpenProcess, OpenProcessToken, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
    PROCESS_QUERY_INFORMATION, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_VM_READ,
};
use windows::Win32::UI::Shell::ExtractIconExW;
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyIcon, DrawIconEx, EnumWindows, GetWindowTextLengthW, GetWindowTextW,
    GetWindowThreadProcessId, IsWindowVisible, DI_NORMAL,
};

struct CachedInfo {
    arch: String,
    window_title: Option<String>,
    memory_kb: u64,
    exe_path: Option<String>,
    admin: bool,
}

fn cache() -> &'static Mutex<HashMap<u32, CachedInfo>> {
    static CACHE: OnceLock<Mutex<HashMap<u32, CachedInfo>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn cache_get(pid: u32) -> Option<CachedInfo> {
    cache().lock().ok()?.get(&pid).map(|c| CachedInfo {
        arch: c.arch.clone(),
        window_title: c.window_title.clone(),
        memory_kb: c.memory_kb,
        exe_path: c.exe_path.clone(),
        admin: c.admin,
    })
}

fn cache_set(
    pid: u32,
    arch: String,
    window_title: Option<String>,
    memory_kb: u64,
    exe_path: Option<String>,
    admin: bool,
) {
    if let Ok(mut cache) = cache().lock() {
        cache.insert(
            pid,
            CachedInfo {
                arch,
                window_title,
                memory_kb,
                exe_path,
                admin,
            },
        );
    }
}

fn icon_cache() -> &'static Mutex<HashMap<u32, Option<String>>> {
    static ICON_CACHE: OnceLock<Mutex<HashMap<u32, Option<String>>>> = OnceLock::new();
    ICON_CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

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

struct ProcessDetails {
    arch: String,
    memory_kb: u64,
    exe_path: Option<String>,
    admin: bool,
}

pub fn enumerate_modules(pid: u32) -> Vec<ModuleInfo> {
    let mut modules = Vec::new();

    let Ok(snapshot) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPMODULE, pid) }) else {
        return modules;
    };

    let mut entry = MODULEENTRY32W {
        dwSize: std::mem::size_of::<MODULEENTRY32W>() as u32,
        ..Default::default()
    };

    if unsafe { Module32FirstW(snapshot, &mut entry) }.is_ok() {
        loop {
            let name = String::from_utf16_lossy(&entry.szModule)
                .trim_end_matches('\0')
                .to_string();
            let path = String::from_utf16_lossy(&entry.szExePath)
                .trim_end_matches('\0')
                .to_string();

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
            let name = String::from_utf16_lossy(&entry.szExeFile)
                .trim_end_matches('\0')
                .to_string();

            if !name.is_empty() {
                // Refresh architecture on every pass so PID reuse never inherits a stale arch.
                if let Some(cached) = cache_get(pid) {
                    let arch = detect_arch(pid);
                    cache_set(
                        pid,
                        arch.clone(),
                        cached.window_title.clone(),
                        cached.memory_kb,
                        cached.exe_path.clone(),
                        cached.admin,
                    );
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
                    let details = query_process_details(pid, false);
                    cache_set(
                        pid,
                        details.arch.clone(),
                        None,
                        0,
                        details.exe_path.clone(),
                        details.admin,
                    );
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

    // Single EnumWindows pass for all processes instead of O(processes * windows).
    let mut window_titles = collect_window_titles();

    let mut entry = PROCESSENTRY32W {
        dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };

    if unsafe { Process32FirstW(snapshot, &mut entry) }.is_ok() {
        loop {
            let pid = entry.th32ProcessID;
            let name = String::from_utf16_lossy(&entry.szExeFile)
                .trim_end_matches('\0')
                .to_string();

            if !name.is_empty() {
                let details = query_process_details(pid, true);
                let window_title = window_titles.remove(&pid);

                cache_set(
                    pid,
                    details.arch.clone(),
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
    let live_pids: HashSet<u32> = processes.iter().map(|p| p.pid).collect();
    if let Ok(mut cache) = cache().lock() {
        cache.retain(|pid, _| live_pids.contains(pid));
    }
    if let Ok(mut cache) = icon_cache().lock() {
        cache.retain(|pid, _| live_pids.contains(pid));
    }

    processes
}

pub fn get_process_icon(pid: u32) -> Option<String> {
    if let Ok(cache) = icon_cache().lock() {
        if let Some(entry) = cache.get(&pid) {
            return entry.clone();
        }
    }

    let exe_path = cache_get(pid)
        .and_then(|c| c.exe_path)
        .or_else(|| get_exe_path(pid))?;

    let icon = extract_icon_base64(&exe_path);

    if let Ok(mut cache) = icon_cache().lock() {
        cache.insert(pid, icon.clone());
    }

    icon
}

fn open_process_for_query(pid: u32, with_vm_read: bool) -> Option<HANDLE> {
    if pid == 0 {
        return None;
    }
    if with_vm_read {
        if let Ok(h) = unsafe { OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, false, pid) } {
            return Some(h);
        }
    }
    unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }
        .or_else(|_| unsafe { OpenProcess(PROCESS_QUERY_INFORMATION, false, pid) })
        .ok()
}

fn query_process_details(pid: u32, include_memory: bool) -> ProcessDetails {
    let Some(handle) = open_process_for_query(pid, include_memory) else {
        return ProcessDetails {
            arch: "unknown".to_string(),
            memory_kb: 0,
            exe_path: None,
            admin: false,
        };
    };

    let arch = detect_arch_from_handle(handle);
    let memory_kb = if include_memory {
        get_memory_kb_from_handle(handle)
    } else {
        0
    };
    let exe_path = get_exe_path_from_handle(handle);
    let admin = is_admin_from_handle(handle);

    let _ = unsafe { CloseHandle(handle) };

    ProcessDetails {
        arch,
        memory_kb,
        exe_path,
        admin,
    }
}

fn get_exe_path(pid: u32) -> Option<String> {
    let handle = open_process_for_query(pid, false)?;
    let path = get_exe_path_from_handle(handle);
    let _ = unsafe { CloseHandle(handle) };
    path
}

fn get_exe_path_from_handle(handle: HANDLE) -> Option<String> {
    let mut buf = vec![0u16; 260];
    let mut len = buf.len() as u32;

    let result = unsafe {
        QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR::from_raw(buf.as_mut_ptr()),
            &mut len,
        )
    };

    if result.is_ok() {
        Some(String::from_utf16_lossy(&buf[..len as usize]))
    } else {
        None
    }
}

fn extract_icon_base64(exe_path: &str) -> Option<String> {
    let exe_wide: Vec<u16> = exe_path.encode_utf16().chain(std::iter::once(0)).collect();
    let mut small_icon = Default::default();

    let count = unsafe {
        ExtractIconExW(
            windows::core::PCWSTR(exe_wide.as_ptr()),
            0,
            None,
            Some(&mut small_icon),
            1,
        )
    };

    if count == 0 || small_icon.is_invalid() {
        return None;
    }

    let icon_data = icon_to_png_data(small_icon);
    let _ = unsafe { DestroyIcon(small_icon) };

    icon_data
}

fn icon_to_png_data(hicon: windows::Win32::UI::WindowsAndMessaging::HICON) -> Option<String> {
    const ICON_SIZE: i32 = 24;

    let hdc_screen = unsafe { CreateCompatibleDC(None) };
    if hdc_screen.is_invalid() {
        return None;
    }

    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: ICON_SIZE,
            biHeight: -ICON_SIZE,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: 0,
            biSizeImage: 0,
            biXPelsPerMeter: 0,
            biYPelsPerMeter: 0,
            biClrUsed: 0,
            biClrImportant: 0,
        },
        bmiColors: [Default::default()],
    };

    let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
    let hbm = match unsafe { CreateDIBSection(hdc_screen, &bmi, DIB_RGB_COLORS, &mut bits, None, 0) } {
        Ok(h) if !h.is_invalid() => h,
        _ => {
            let _ = unsafe { DeleteDC(hdc_screen) };
            return None;
        }
    };

    let old_bm = unsafe { SelectObject(hdc_screen, hbm) };
    if old_bm.is_invalid() {
        let _ = unsafe { DeleteObject(hbm) };
        let _ = unsafe { DeleteDC(hdc_screen) };
        return None;
    }

    let _ = unsafe {
        DrawIconEx(
            hdc_screen, 0, 0, hicon, ICON_SIZE, ICON_SIZE, 0, None, DI_NORMAL,
        )
    };

    let pixel_count = (ICON_SIZE * ICON_SIZE) as usize;
    let raw = unsafe { std::slice::from_raw_parts(bits as *const u8, pixel_count * 4) };

    let mut rgba = vec![0u8; pixel_count * 4];
    for (i, chunk) in raw.chunks_exact(4).enumerate() {
        rgba[i * 4] = chunk[2];
        rgba[i * 4 + 1] = chunk[1];
        rgba[i * 4 + 2] = chunk[0];
        rgba[i * 4 + 3] = chunk[3];
    }

    let _ = unsafe { SelectObject(hdc_screen, old_bm) };
    let _ = unsafe { DeleteObject(hbm) };
    let _ = unsafe { DeleteDC(hdc_screen) };

    let mut png_bytes = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut png_bytes, ICON_SIZE as u32, ICON_SIZE as u32);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        if let Ok(mut writer) = encoder.write_header() {
            let _ = writer.write_image_data(&rgba);
            writer.finish().ok()?;
        } else {
            return None;
        }
    }

    let b64 = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, &png_bytes);
    Some(format!("data:image/png;base64,{}", b64))
}

fn is_admin_from_handle(handle: HANDLE) -> bool {
    let mut token = Default::default();
    if unsafe { OpenProcessToken(handle, TOKEN_QUERY, &mut token) }.is_err() {
        return false;
    }

    let mut elevation = TOKEN_ELEVATION::default();
    let mut ret_len = 0u32;
    let result = unsafe {
        GetTokenInformation(
            token,
            TokenElevation,
            Some(&mut elevation as *mut TOKEN_ELEVATION as *mut std::ffi::c_void),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut ret_len,
        )
    };

    let _ = unsafe { CloseHandle(token) };
    result.is_ok() && elevation.TokenIsElevated != 0
}

fn detect_arch(pid: u32) -> String {
    let Some(handle) = open_process_for_query(pid, false) else {
        return "unknown".to_string();
    };
    let arch = detect_arch_from_handle(handle);
    let _ = unsafe { CloseHandle(handle) };
    arch
}

fn detect_arch_from_handle(handle: HANDLE) -> String {
    let mut process_machine = IMAGE_FILE_MACHINE_UNKNOWN;
    let mut native_machine = IMAGE_FILE_MACHINE_UNKNOWN;
    let result =
        unsafe { IsWow64Process2(handle, &mut process_machine, Some(&mut native_machine)) };

    if result.is_err() {
        return "unknown".to_string();
    }
    if process_machine != IMAGE_FILE_MACHINE_UNKNOWN {
        return "x86".to_string();
    }

    match native_machine {
        IMAGE_FILE_MACHINE_AMD64 | IMAGE_FILE_MACHINE_ARM64 => "x64".to_string(),
        _ => "unknown".to_string(),
    }
}

fn collect_window_titles() -> HashMap<u32, String> {
    let mut titles: HashMap<u32, String> = HashMap::new();
    let lparam = LPARAM(&mut titles as *mut HashMap<u32, String> as isize);
    let _ = unsafe { EnumWindows(Some(enum_window_callback), lparam) };
    titles
}

unsafe extern "system" fn enum_window_callback(
    hwnd: HWND,
    lparam: LPARAM,
) -> windows::Win32::Foundation::BOOL {
    let titles = unsafe { &mut *(lparam.0 as *mut HashMap<u32, String>) };

    if !unsafe { IsWindowVisible(hwnd) }.as_bool() {
        return windows::Win32::Foundation::BOOL::from(true);
    }

    let text_len = unsafe { GetWindowTextLengthW(hwnd) };
    if text_len == 0 {
        return windows::Win32::Foundation::BOOL::from(true);
    }

    let mut window_pid: u32 = 0;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut window_pid)) };
    if window_pid == 0 {
        return windows::Win32::Foundation::BOOL::from(true);
    }

    let mut buf = vec![0u16; (text_len + 1) as usize];
    let len = unsafe { GetWindowTextW(hwnd, &mut buf) };
    if len > 0 {
        titles.insert(
            window_pid,
            String::from_utf16_lossy(&buf[..len as usize]),
        );
    }

    windows::Win32::Foundation::BOOL::from(true)
}

fn get_memory_kb_from_handle(handle: HANDLE) -> u64 {
    let mut pmc = PROCESS_MEMORY_COUNTERS {
        cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
        ..Default::default()
    };

    let result = unsafe {
        GetProcessMemoryInfo(
            handle,
            &mut pmc,
            std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
        )
    };

    if result.is_ok() {
        pmc.WorkingSetSize as u64 / 1024
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::{enumerate_processes_fast, enumerate_processes_full};

    #[test]
    fn current_process_is_enumerated_with_arch_and_exe_path() {
        let my_pid = std::process::id();
        let full = enumerate_processes_full();
        let mine = full
            .iter()
            .find(|p| p.pid == my_pid)
            .expect("current process should appear in full enumeration");
        assert_eq!(mine.arch, "x64");
        assert!(mine.exe_path.is_some());
        assert!(mine.memory_kb > 0);

        let fast = enumerate_processes_fast();
        let mine_fast = fast
            .iter()
            .find(|p| p.pid == my_pid)
            .expect("current process should appear in fast enumeration");
        assert_eq!(mine_fast.arch, "x64");
    }
}
