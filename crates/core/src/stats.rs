//! OS version, CPU, memory, and GPU for a 32-bit host.
//!
//! GPU uses DXGI IDXGIAdapter3. hypomnesis is not used: its windows 0.62
//! dependency does not line up with this crate, and a missing adapter must
//! not fail the i686 build. The GPU field is None when no adapter reports
//! video memory.

use std::sync::{Mutex, OnceLock};

use serde::Serialize;
use windows::core::Interface;
use windows::Win32::Foundation::FILETIME;
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, IDXGIAdapter, IDXGIAdapter3, DXGI_QUERY_VIDEO_MEMORY_INFO,
    DXGI_MEMORY_SEGMENT_GROUP_LOCAL,
};
use windows::Win32::System::SystemInformation::{
    GlobalMemoryStatusEx, MEMORYSTATUSEX, OSVERSIONINFOW,
};
use windows::Win32::System::Threading::GetSystemTimes;

#[derive(Debug, Clone, Serialize)]
pub struct GpuStats {
    pub name: String,
    pub used_mb: u64,
    pub total_mb: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct SystemStats {
    pub memory_pct: f64,
    pub cpu_pct: f64,
    pub os_version: String,
    pub gpu: Option<GpuStats>,
}

struct CpuSample {
    idle: u64,
    kernel: u64,
    user: u64,
}

fn previous_cpu() -> &'static Mutex<Option<CpuSample>> {
    static PREVIOUS: Mutex<Option<CpuSample>> = Mutex::new(None);
    &PREVIOUS
}

pub fn get_system_stats() -> SystemStats {
    SystemStats {
        memory_pct: memory_pct(),
        cpu_pct: cpu_pct(),
        os_version: os_version(),
        gpu: gpu_stats(),
    }
}

fn memory_pct() -> f64 {
    let mut status = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    if unsafe { GlobalMemoryStatusEx(&mut status) }.is_err() || status.ullTotalPhys == 0 {
        return 0.0;
    }
    (100.0 - (status.ullAvailPhys as f64 / status.ullTotalPhys as f64) * 100.0).clamp(0.0, 100.0)
}

fn cpu_pct() -> f64 {
    let mut idle = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    if unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) }.is_err() {
        return 0.0;
    }
    let now = CpuSample {
        idle: filetime(&idle),
        kernel: filetime(&kernel),
        user: filetime(&user),
    };
    let Ok(mut previous) = previous_cpu().lock() else {
        return 0.0;
    };
    let pct = if let Some(before) = previous.as_ref() {
        let idle_delta = now.idle.saturating_sub(before.idle) as f64;
        let total = (now.kernel.saturating_sub(before.kernel) + now.user.saturating_sub(before.user)) as f64;
        if total > 0.0 {
            (100.0 * (1.0 - idle_delta / total)).clamp(0.0, 100.0)
        } else {
            0.0
        }
    } else {
        0.0
    };
    *previous = Some(now);
    pct
}

fn filetime(value: &FILETIME) -> u64 {
    ((value.dwHighDateTime as u64) << 32) | value.dwLowDateTime as u64
}

fn os_version() -> String {
    static CACHED: OnceLock<String> = OnceLock::new();
    CACHED.get_or_init(read_os_version).clone()
}

fn read_os_version() -> String {
    #[link(name = "ntdll")]
    extern "system" {
        fn RtlGetVersion(info: *mut OSVERSIONINFOW) -> i32;
    }
    let mut info = OSVERSIONINFOW {
        dwOSVersionInfoSize: std::mem::size_of::<OSVERSIONINFOW>() as u32,
        ..Default::default()
    };
    if unsafe { RtlGetVersion(&mut info) } != 0 {
        return "Windows".into();
    }
    let name = match (info.dwMajorVersion, info.dwMinorVersion, info.dwBuildNumber) {
        (10, 0, build) if build >= 22000 => "Windows 11",
        (10, 0, _) => "Windows 10",
        (6, 3, _) => "Windows 8.1",
        (6, 2, _) => "Windows 8",
        (6, 1, _) => "Windows 7",
        _ => "Windows",
    };
    format!("{name} ({})", info.dwBuildNumber)
}

fn gpu_stats() -> Option<GpuStats> {
    let factory = unsafe { CreateDXGIFactory1::<windows::Win32::Graphics::Dxgi::IDXGIFactory1>() }.ok()?;
    let mut best: Option<GpuStats> = None;
    let mut index = 0u32;
    loop {
        let adapter: IDXGIAdapter = match unsafe { factory.EnumAdapters(index) } {
            Ok(adapter) => adapter,
            Err(_) => break,
        };
        index += 1;
        let desc = match unsafe { adapter.GetDesc() } {
            Ok(desc) => desc,
            Err(_) => continue,
        };
        let name_end = desc.Description.iter().position(|unit| *unit == 0).unwrap_or(desc.Description.len());
        let name = String::from_utf16_lossy(&desc.Description[..name_end]);
        if name.is_empty() || desc.DedicatedVideoMemory == 0 {
            continue;
        }
        let mut used = 0u64;
        if let Ok(adapter3) = adapter.cast::<IDXGIAdapter3>() {
            let mut info = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
            if unsafe { adapter3.QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &mut info) }.is_ok() {
                used = info.CurrentUsage / (1024 * 1024);
            }
        }
        let total = desc.DedicatedVideoMemory as u64 / (1024 * 1024);
        let candidate = GpuStats { name, used_mb: used, total_mb: total };
        let replace = best.as_ref().map(|current| candidate.total_mb > current.total_mb).unwrap_or(true);
        if replace {
            best = Some(candidate);
        }
    }
    best
}
