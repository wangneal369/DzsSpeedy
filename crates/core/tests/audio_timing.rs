//! End-to-end tests against the real speedpatch32.dll.
//!
//! Builds small 32-bit probe modules into `target/speedpatch-probes/` (never into
//! cargo's profile/release directory), injects a probe host process via the real
//! `Controller`, and invokes probe functions through `CreateRemoteThread`.
//! Because the remote thread start address sits inside the chosen probe module,
//! `_ReturnAddress()` in every hooked Win32 function belongs to that module.

use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Once;
use std::time::{Duration, Instant};

use dzs_core::{Controller, TargetState};
use windows::core::{w, PCSTR, PCWSTR, s};
use windows::Win32::Foundation::{
    CloseHandle, FreeLibrary, GetLastError, HANDLE, WAIT_OBJECT_0,
};
use windows::Win32::System::Diagnostics::Debug::{ReadProcessMemory, WriteProcessMemory};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Module32FirstW, Module32NextW, MODULEENTRY32W,
    TH32CS_SNAPMODULE, TH32CS_SNAPMODULE32,
};
use windows::Win32::System::LibraryLoader::{GetProcAddress, GetModuleHandleW, LoadLibraryW};
use windows::Win32::System::Memory::{
    VirtualAllocEx, VirtualFreeEx, MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE,
};
use windows::Win32::System::Threading::{
    CreateRemoteThread, GetExitCodeThread, OpenProcess, WaitForSingleObject,
    INFINITE, PROCESS_CREATE_THREAD, PROCESS_QUERY_INFORMATION,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_VM_OPERATION, PROCESS_VM_READ,
    PROCESS_VM_WRITE,
};

#[path = "support/cmake.rs"]
mod cmake_support;

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
struct ProbeArgs {
    ms: u32,
    count: u32,
    flag: u32,
    reserved: u32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
struct ProbeClocks {
    tick_count: u64,
    tick_count64: u64,
    qpc_ms: u64,
    time_get_time: u64,
    system_time_ms: u64,
    system_time_precise_ms: u64,
}

const MODULES: &[(&str, bool)] = &[
    ("fmod_test.dll", true),
    ("xaudio2_9.dll", true),
    ("audioses.dll", true),
    ("BaSs.dll", true),
    ("game_audio_engine.dll", false),
];

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn target_root() -> PathBuf {
    std::env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .map(|p| if p.is_absolute() { p } else { repo_root().join(p) })
        .unwrap_or_else(|| repo_root().join("target"))
}

fn probes_root() -> PathBuf {
    target_root().join("speedpatch-probes")
}

fn ensure_probes_built() {
    static BUILD: Once = Once::new();
    BUILD.call_once(|| {
        let out = probes_root();
        std::fs::create_dir_all(&out).unwrap();
        let cmake = cmake_support::find_cmake();
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/probes");
        let configure = Command::new(&cmake)
            .arg("-S")
            .arg(&src)
            .arg("-B")
            .arg(&out)
            .arg("-G")
            .arg("Visual Studio 17 2022")
            .arg("-A")
            .arg("Win32")
            .output()
            .expect("run cmake configure for probes");
        assert!(
            configure.status.success(),
            "probe cmake configure failed:\n{}\n{}",
            String::from_utf8_lossy(&configure.stdout),
            String::from_utf8_lossy(&configure.stderr)
        );
        let build = Command::new(&cmake)
            .arg("--build")
            .arg(&out)
            .arg("--config")
            .arg("Release")
            .output()
            .expect("run cmake build for probes");
        assert!(
            build.status.success(),
            "probe cmake build failed:\n{}\n{}",
            String::from_utf8_lossy(&build.stdout),
            String::from_utf8_lossy(&build.stderr)
        );
    });
}

struct ProbeHost {
    child: Child,
    controller: Controller,
    handle: HANDLE,
    modules: Vec<(&'static str, bool, usize)>,
}

impl ProbeHost {
    fn launch() -> Self {
        ensure_probes_built();
        let exe = probes_root().join("Release/time_probe_host.exe");
        assert!(exe.is_file(), "missing probe host {}", exe.display());
        let child = Command::new(&exe)
            .current_dir(exe.parent().unwrap())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn time_probe_host.exe");
        std::thread::sleep(Duration::from_millis(400));

        let controller = Controller::from_default_dll().expect("default speedpatch32.dll");
        let state = controller.inject(child.id()).expect("inject time_probe_host");
        assert!(
            matches!(state, TargetState::Enabled | TargetState::Disabled),
            "unexpected inject state {state:?}"
        );

        let pid = child.id();
        let handle = unsafe {
            OpenProcess(
                PROCESS_CREATE_THREAD
                    | PROCESS_QUERY_INFORMATION
                    | PROCESS_QUERY_LIMITED_INFORMATION
                    | PROCESS_VM_OPERATION
                    | PROCESS_VM_READ
                    | PROCESS_VM_WRITE,
                false,
                pid,
            )
            .expect("OpenProcess(probe host)")
        };

        let load_library: unsafe extern "system" fn(*const u16) -> usize = unsafe {
            let kernel32 = GetModuleHandleW(w!("kernel32.dll")).expect("GetModuleHandleW(kernel32)");
            let proc = GetProcAddress(kernel32, s!("LoadLibraryW")).expect("GetProcAddress(LoadLibraryW)");
            std::mem::transmute(proc)
        };
        for &(file_name, _) in MODULES {
            let path = probes_root().join("Release").join(file_name);
            assert!(path.is_file(), "missing probe module {}", path.display());
            let wide: Vec<u16> = path
                .to_string_lossy()
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect();
            unsafe {
                let remote_buf = VirtualAllocEx(
                    handle,
                    None,
                    wide.len() * 2,
                    MEM_COMMIT | MEM_RESERVE,
                    PAGE_READWRITE,
                );
                assert!(!remote_buf.is_null());
                WriteProcessMemory(
                    handle,
                    remote_buf,
                    wide.as_ptr() as *const c_void,
                    wide.len() * 2,
                    None,
                )
                .expect("WriteProcessMemory dll path");
                let start_thread: unsafe extern "system" fn(*mut c_void) -> u32 =
                    std::mem::transmute(load_library);
                let t = CreateRemoteThread(
                    handle,
                    None,
                    0,
                    Some(start_thread),
                    Some(remote_buf as *const c_void),
                    0,
                    None,
                )
                .expect("CreateRemoteThread(LoadLibraryW)");
                assert_eq!(WaitForSingleObject(t, INFINITE), WAIT_OBJECT_0);
                let mut base = 0u32;
                GetExitCodeThread(t, &mut base).unwrap();
                let _ = VirtualFreeEx(handle, remote_buf, 0, MEM_RELEASE);
                let _ = CloseHandle(t);
                assert_ne!(base, 0, "target failed to load {file_name}");
                LoadLibraryW(PCWSTR::from_raw(wide.as_ptr())).expect("local LoadLibraryW");
            }
        }

        let mut host = Self {
            child,
            controller,
            handle,
            modules: Vec::new(),
        };
        host.load_module_table();
        host.set_factor_and_enable(1.0);
        std::thread::sleep(Duration::from_millis(50));
        host
    }

    fn load_module_table(&mut self) {
        let pid = self.child.id();
        let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPMODULE | TH32CS_SNAPMODULE32, pid) }
            .expect("module snapshot");
        let mut entries: Vec<(String, usize)> = Vec::new();
        unsafe {
            let mut entry = MODULEENTRY32W {
                dwSize: std::mem::size_of::<MODULEENTRY32W>() as u32,
                ..Default::default()
            };
            if Module32FirstW(snapshot, &mut entry).is_ok() {
                loop {
                    let end = entry
                        .szModule
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(entry.szModule.len());
                    let name = String::from_utf16_lossy(&entry.szModule[..end]);
                    entries.push((name, entry.modBaseAddr as usize));
                    if Module32NextW(snapshot, &mut entry).is_err() {
                        break;
                    }
                }
            }
            let _ = CloseHandle(snapshot);
        }
        self.modules.clear();
        for &(file_name, is_audio) in MODULES {
            let base = entries
                .iter()
                .find(|(name, _)| name.eq_ignore_ascii_case(file_name))
                .map(|(_, addr)| *addr)
                .unwrap_or(0);
            assert_ne!(base, 0, "module {file_name} not found in target snapshot");
            self.modules.push((file_name, is_audio, base));
        }
    }

    fn set_factor_and_enable(&self, factor: f64) {
        self.controller.set_speed(factor).expect("set_speed");
        self.controller.enable(self.child.id()).expect("enable");
        assert_eq!(self.controller.status(self.child.id()).unwrap(), TargetState::Enabled);
        std::thread::sleep(Duration::from_millis(40));
    }

    fn module_proc(&self, module_name: &str, export: &[u8]) -> usize {
        let (_, _, remote_base) = self
            .modules
            .iter()
            .find(|(name, _, _)| *name == module_name)
            .unwrap_or_else(|| panic!("unknown module {module_name}"));
        let path_wide: Vec<u16> = probes_root()
            .join("Release")
            .join(module_name)
            .to_string_lossy()
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        unsafe {
            let local_mod = LoadLibraryW(PCWSTR::from_raw(path_wide.as_ptr()))
                .expect("local LoadLibraryW for RVA lookup");
            let func = GetProcAddress(local_mod, PCSTR::from_raw(export.as_ptr())).or_else(|| {
                let stem = std::str::from_utf8(&export[..export.len() - 1]).unwrap();
                let decorated = format!("_{stem}@4\0").into_bytes();
                GetProcAddress(local_mod, PCSTR::from_raw(decorated.as_ptr()))
            }).expect("GetProcAddress probe export");
            let rva = func as usize - local_mod.0 as usize;
            let _ = FreeLibrary(local_mod);
            *remote_base + rva
        }
    }

    fn run_remote<T>(&self, module_name: &str, export: &[u8], input: &[u8], out: &mut T) -> u32 {
        self.run_remote_timeout(module_name, export, input, out, Duration::from_secs(30))
    }

    fn run_remote_timeout<T>(
        &self,
        module_name: &str,
        export: &[u8],
        input: &[u8],
        out: &mut T,
        timeout: Duration,
    ) -> u32 {
        unsafe {
            let size = input.len().max(std::mem::size_of::<T>()).max(16);
            let remote_mem = VirtualAllocEx(
                self.handle,
                None,
                size,
                MEM_COMMIT | MEM_RESERVE,
                PAGE_READWRITE,
            );
            assert!(!remote_mem.is_null(), "VirtualAllocEx failed: {:?}", GetLastError());
            WriteProcessMemory(self.handle, remote_mem, input.as_ptr() as *const c_void, input.len(), None)
                .expect("WriteProcessMemory");

            let start = self.module_proc(module_name, export);
            let start_fn: unsafe extern "system" fn(*mut c_void) -> u32 = std::mem::transmute(start);
            let thread = CreateRemoteThread(
                self.handle,
                None,
                0,
                Some(start_fn),
                Some(remote_mem as *const c_void),
                0,
                None,
            )
            .expect("CreateRemoteThread(probe)");
            let timeout_ms = timeout.as_millis().min(u32::MAX as u128) as u32;
            assert_eq!(
                WaitForSingleObject(thread, timeout_ms),
                WAIT_OBJECT_0,
                "remote probe {export:?} timed out after {timeout_ms}ms (probable deadlock)"
            );
            let mut code = 0u32;
            GetExitCodeThread(thread, &mut code).unwrap();
            ReadProcessMemory(
                self.handle,
                remote_mem as *const c_void,
                out as *mut T as *mut c_void,
                std::mem::size_of::<T>(),
                None,
            )
            .expect("ReadProcessMemory result");
            let _ = VirtualFreeEx(self.handle, remote_mem, 0, MEM_RELEASE);
            let _ = CloseHandle(thread);
            code
        }
    }

    fn run_args(&self, module_name: &str, export: &[u8], args: &ProbeArgs) -> (u32, ProbeArgs) {
        let mut out = *args;
        let bytes = unsafe {
            std::slice::from_raw_parts(
                (args as *const ProbeArgs) as *const u8,
                std::mem::size_of::<ProbeArgs>(),
            )
        };
        let code = self.run_remote(module_name, export, bytes, &mut out);
        (code, out)
    }

    fn read_clocks(&self, module_name: &str) -> ProbeClocks {
        let mut clocks = ProbeClocks::default();
        self.run_remote(module_name, b"ProbeReadClocks\0", &[], &mut clocks);
        clocks
    }
}

impl Drop for ProbeHost {
    fn drop(&mut self) {
        self.controller.shutdown();
        let _ = self.child.kill();
        let _ = self.child.wait();
        unsafe {
            let _ = CloseHandle(self.handle);
        }
    }
}

fn assert_clock_rate(label: &str, observed: u64, wall_ms: f64, expected: f64, tol: f64) {
    let rate = observed as f64 / wall_ms;
    assert!(
        (rate - expected).abs() <= tol,
        "{label}: observed clock rate {rate:.3}x (expected ~{expected:.2}x ±{tol:.2}) over {wall_ms:.1}ms wall"
    );
}

#[test]
fn non_audio_caller_clocks_sleeps_and_timers_scale() {
    let host = ProbeHost::launch();

    for (factor, sleep_ratio, clock_ratio, clock_tol, sleep_tol) in [
        (4.0_f64, 0.25_f64, 4.0_f64, 0.8_f64, 0.15_f64),
        (0.5_f64, 2.0_f64, 0.5_f64, 0.12_f64, 0.5_f64),
    ] {
        host.set_factor_and_enable(factor);
        let normal_mod = "game_audio_engine.dll";

        let t0 = Instant::now();
        let (code, _) = host.run_args(normal_mod, b"ProbeSleep\0", &ProbeArgs { ms: 300, ..Default::default() });
        let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(code, 0);
        let ratio = elapsed_ms / 300.0;
        assert!(
            (ratio - sleep_ratio).abs() <= sleep_tol,
            "factor={factor}: Sleep(300) wall={elapsed_ms:.1}ms ratio={ratio:.3}, expected {sleep_ratio}"
        );

        let before = host.read_clocks(normal_mod);
        let wall = Instant::now();
        std::thread::sleep(Duration::from_millis(400));
        let after = host.read_clocks(normal_mod);
        let wall_ms = wall.elapsed().as_secs_f64() * 1000.0;
        assert_clock_rate("GetTickCount", after.tick_count.wrapping_sub(before.tick_count), wall_ms, clock_ratio, clock_tol);
        assert_clock_rate("GetTickCount64", after.tick_count64.wrapping_sub(before.tick_count64), wall_ms, clock_ratio, clock_tol);
        assert_clock_rate("QueryPerformanceCounter", after.qpc_ms.wrapping_sub(before.qpc_ms), wall_ms, clock_ratio, clock_tol);
        assert_clock_rate("timeGetTime", after.time_get_time.wrapping_sub(before.time_get_time), wall_ms, clock_ratio, clock_tol);
        assert_clock_rate("GetSystemTimeAsFileTime", after.system_time_ms.wrapping_sub(before.system_time_ms), wall_ms, clock_ratio, clock_tol);
        assert_clock_rate(
            "GetSystemTimePreciseAsFileTime",
            after.system_time_precise_ms.wrapping_sub(before.system_time_precise_ms),
            wall_ms,
            clock_ratio,
            clock_tol,
        );

        let ex0 = Instant::now();
        let (ex_done, _) = host.run_args(
            normal_mod,
            b"ProbeSleepExRepeat\0",
            &ProbeArgs { ms: 200, count: 2, flag: 0, reserved: 0 },
        );
        let ex_ms = ex0.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(ex_done, 2);
        assert!(
            ex_ms < (400.0 / factor) * 2.2 + 150.0,
            "factor={factor}: SleepEx(200)x2 wall={ex_ms:.1}ms (expected ~{:.0}ms)", 400.0 / factor
        );

        for reserved in [0u32, 1u32] {
            let timer_wall0 = Instant::now();
            let (timer_code, timer_args) = host.run_args(
                normal_mod,
                b"ProbeSetWaitableTimer\0",
                &ProbeArgs { ms: 0, count: 300, flag: 0, reserved },
            );
            let timer_ms = timer_wall0.elapsed().as_secs_f64() * 1000.0;
            assert_eq!(timer_code, 1, "SetWaitableTimer/SetWaitableTimerEx(reserved={reserved}) failed: {timer_args:?}");
            assert_eq!(timer_args.ms, 0, "SetWaitableTimer wait status was not WAIT_OBJECT_0: {timer_args:?}");
            let expected_ms = 300.0 / factor;
            assert!(
                timer_ms >= expected_ms * 0.55 && timer_ms <= expected_ms * 2.2 + 120.0,
                "factor={factor} reserved={reserved}: SetWaitableTimer(300ms) took {timer_ms:.1}ms wall, expected ~{expected_ms:.0}ms"
            );
        }

        let te0 = Instant::now();
        let (ev_done, ev_args) = host.run_args(
            normal_mod,
            b"ProbeTimeSetEventRepeat\0",
            &ProbeArgs { ms: 100, count: 2, flag: 0, reserved: 0 },
        );
        let te_ms = te0.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(ev_done, 2, "timeSetEvent did not deliver events: {ev_args:?}");
        assert!(
            te_ms < (200.0 / factor) * 2.5 + 250.0,
            "factor={factor}: timeSetEvent(100)x2 wall={te_ms:.1}ms (expected ~{:.0}ms)", 200.0 / factor
        );
    }
}

#[test]
fn positive_sleep_and_time_set_event_never_zero_at_high_speed() {
    let host = ProbeHost::launch();
    for factor in [2.0, 10.0, 100.0] {
        host.set_factor_and_enable(factor);
        const N: u32 = 20;
        let normal_mod = "game_audio_engine.dll";

        let zero_start = Instant::now();
        let (zero_done, _) = host.run_args(
            normal_mod,
            b"ProbeSleepRepeat\0",
            &ProbeArgs { ms: 0, count: N, flag: 0, reserved: 0 },
        );
        let zero_ms = zero_start.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(zero_done, N);
        assert!(zero_ms < 500.0, "Sleep(0) unexpectedly blocked {zero_ms:.1}ms");

        let sleep_start = Instant::now();
        let (done, _) = host.run_args(
            normal_mod,
            b"ProbeSleepRepeat\0",
            &ProbeArgs { ms: 1, count: N, flag: 0, reserved: 0 },
        );
        let sleep_ms = sleep_start.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(done, N);
        assert!(
            sleep_ms >= N as f64 * 0.8,
            "factor={factor}: Sleep(1)x{N} took {sleep_ms:.2}ms wall (want >= ~1ms/call); Sleep(0)x{N}={zero_ms:.2}ms"
        );

        let ex_start = Instant::now();
        let (ex_done, _) = host.run_args(
            normal_mod,
            b"ProbeSleepExRepeat\0",
            &ProbeArgs { ms: 1, count: N, flag: 0, reserved: 0 },
        );
        let ex_ms = ex_start.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(ex_done, N);
        assert!(
            ex_ms >= N as f64 * 0.8,
            "factor={factor}: SleepEx(1)x{N} took {ex_ms:.2}ms wall"
        );

        let ev_start = Instant::now();
        let (ev_done, ev_args) = host.run_args(
            normal_mod,
            b"ProbeTimeSetEventRepeat\0",
            &ProbeArgs { ms: 1, count: 10, flag: 0, reserved: 0 },
        );
        let ev_ms = ev_start.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(ev_args.flag, 10, "timeSetEvent(1) failed to deliver 10 events: {ev_args:?}");
        assert_eq!(ev_done, 10);
        assert!(
            ev_ms >= 7.0,
            "factor={factor}: timeSetEvent(1)x10 took only {ev_ms:.2}ms (<0.7ms/event, zero-degeneration)"
        );
    }
}

#[test]
fn audio_module_callers_bypass_scaling_at_10x() {
    let host = ProbeHost::launch();
    host.set_factor_and_enable(10.0);

    let ctrl_before = host.read_clocks("game_audio_engine.dll");
    let wall0 = Instant::now();
    std::thread::sleep(Duration::from_millis(300));
    let ctrl_after = host.read_clocks("game_audio_engine.dll");
    let ctrl_rate = ctrl_after.tick_count.wrapping_sub(ctrl_before.tick_count) as f64
        / (wall0.elapsed().as_secs_f64() * 1000.0);
    assert!(ctrl_rate > 5.0, "non-audio control clock rate {ctrl_rate:.2}x is not ~10x");

    for &(file_name, is_audio) in MODULES {
        let before = host.read_clocks(file_name);
        let wall = Instant::now();
        std::thread::sleep(Duration::from_millis(300));
        let after = host.read_clocks(file_name);
        let wall_ms = wall.elapsed().as_secs_f64() * 1000.0;
        let tc_rate = after.tick_count.wrapping_sub(before.tick_count) as f64 / wall_ms;
        let tc64_rate = after.tick_count64.wrapping_sub(before.tick_count64) as f64 / wall_ms;
        let qpc_rate = after.qpc_ms.wrapping_sub(before.qpc_ms) as f64 / wall_ms;
        let mm_rate = after.time_get_time.wrapping_sub(before.time_get_time) as f64 / wall_ms;
        let ft_rate = after.system_time_ms.wrapping_sub(before.system_time_ms) as f64 / wall_ms;
        let ftp_rate = after.system_time_precise_ms.wrapping_sub(before.system_time_precise_ms) as f64 / wall_ms;

        if is_audio {
            for (rate, name) in [
                (tc_rate, "GetTickCount"),
                (tc64_rate, "GetTickCount64"),
                (qpc_rate, "QueryPerformanceCounter"),
                (mm_rate, "timeGetTime"),
                (ft_rate, "GetSystemTimeAsFileTime"),
                (ftp_rate, "GetSystemTimePreciseAsFileTime"),
            ] {
                assert!(
                    (0.6..=1.4).contains(&rate),
                    "{file_name} {name} rate={rate:.3}x, expected ~1.0x real clock at 10x speed"
                );
            }

            let t0 = Instant::now();
            host.run_args(file_name, b"ProbeSleep\0", &ProbeArgs { ms: 250, ..Default::default() });
            let slept_ms = t0.elapsed().as_secs_f64() * 1000.0;
            assert!(
                (200.0..380.0).contains(&slept_ms),
                "{file_name} Sleep(250) took {slept_ms:.1}ms, expected ~250ms unscaled"
            );

            let sex0 = Instant::now();
            let (ex_done, _) = host.run_args(
                file_name,
                b"ProbeSleepExRepeat\0",
                &ProbeArgs { ms: 200, count: 2, flag: 0, reserved: 0 },
            );
            let sex_ms = sex0.elapsed().as_secs_f64() * 1000.0;
            assert_eq!(ex_done, 2);
            assert!(
                (350.0..700.0).contains(&sex_ms),
                "{file_name} SleepEx(200)x2 took {sex_ms:.1}ms, expected ~400ms unscaled"
            );

            let te0 = Instant::now();
            let (_, ev_args) = host.run_args(
                file_name,
                b"ProbeTimeSetEventRepeat\0",
                &ProbeArgs { ms: 120, count: 3, flag: 0, reserved: 0 },
            );
            let te_ms = te0.elapsed().as_secs_f64() * 1000.0;
            assert_eq!(ev_args.flag, 3);
            assert!(
                (300.0..600.0).contains(&te_ms),
                "{file_name} timeSetEvent(120)x3 took {te_ms:.1}ms, expected ~360ms unscaled"
            );

            for reserved in [0u32, 1u32] {
                let wt0 = Instant::now();
                let (wt_code, wt_args) = host.run_args(
                    file_name,
                    b"ProbeSetWaitableTimer\0",
                    &ProbeArgs { ms: 0, count: 300, flag: 0, reserved },
                );
                let wt_ms = wt0.elapsed().as_secs_f64() * 1000.0;
                assert_eq!(wt_code, 1, "{file_name} SetWaitableTimer/Ex failed: {wt_args:?}");
                assert_eq!(wt_args.ms, 0, "{file_name} timer wait status: {wt_args:?}");
                assert!(
                    (230.0..=500.0).contains(&wt_ms),
                    "{file_name} SetWaitableTimer(300ms, reserved={reserved}) took {wt_ms:.1}ms at 10x speed, expected ~300ms unscaled"
                );
            }
        } else {
            assert!(tc_rate > 5.0 && qpc_rate > 5.0, "control module {file_name} not accelerated: tc={tc_rate} qpc={qpc_rate}");
            let t0 = Instant::now();
            host.run_args(file_name, b"ProbeSleep\0", &ProbeArgs { ms: 250, ..Default::default() });
            let slept_ms = t0.elapsed().as_secs_f64() * 1000.0;
            assert!(slept_ms < 90.0, "control module {file_name} Sleep(250) took {slept_ms:.1}ms, expected ~25ms scaled");

            for reserved in [0u32, 1u32] {
                let wt0 = Instant::now();
                let (wt_code, _) = host.run_args(
                    file_name,
                    b"ProbeSetWaitableTimer\0",
                    &ProbeArgs { ms: 0, count: 300, flag: 0, reserved },
                );
                let wt_ms = wt0.elapsed().as_secs_f64() * 1000.0;
                assert_eq!(wt_code, 1);
                assert!(
                    wt_ms < 120.0,
                    "control module {file_name} SetWaitableTimer(300ms, reserved={reserved}) took {wt_ms:.1}ms at 10x speed, expected ~30ms scaled"
                );
            }
        }
    }

    let n0 = host.read_clocks("game_audio_engine.dll").tick_count64;
    std::thread::sleep(Duration::from_millis(300));
    let n1 = host.read_clocks("game_audio_engine.dll").tick_count64;
    let ratio = n1.wrapping_sub(n0) as f64 / 300.0;
    assert!(ratio > 5.0, "scaled clock broken after audio bypass calls: rate={ratio:.2}x");
}

#[test]
fn winmm_forwarding_keeps_ordinary_caller_scaled() {
    // Verifies empirically that an ordinary caller calling timeGetTime() is still
    // scaled: _ReturnAddress() in DetourTimeGetTime is the caller module, not
    // winmm.dll (even on systems where winmm.dll forwards to winmmbase.dll).
    let host = ProbeHost::launch();
    host.set_factor_and_enable(4.0);

    let before = host.read_clocks("game_audio_engine.dll");
    let wall = Instant::now();
    std::thread::sleep(Duration::from_millis(300));
    let after = host.read_clocks("game_audio_engine.dll");
    let wall_ms = wall.elapsed().as_secs_f64() * 1000.0;
    assert_clock_rate("timeGetTime ordinary caller", after.time_get_time.wrapping_sub(before.time_get_time), wall_ms, 4.0, 0.8);
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
struct ProbeDeadlockArgs {
    started_sleepers: i32,
    ready: i32,
    workers_finished: i32,
    rounds_completed: i32,
    clock_errors: i32,
    sleep5000_returned: i32,
}

#[test]
fn long_sleeps_do_not_deadlock_concurrent_clocks_or_speed_changes() {
    let host = ProbeHost::launch();
    host.set_factor_and_enable(4.0);
    let normal_mod = "game_audio_engine.dll";

    let args = ProbeDeadlockArgs::default();
    let size = std::mem::size_of::<ProbeDeadlockArgs>().max(16);
    let remote_mem = unsafe {
        let ptr = VirtualAllocEx(
            host.handle,
            None,
            size,
            MEM_COMMIT | MEM_RESERVE,
            PAGE_READWRITE,
        );
        assert!(!ptr.is_null());
        WriteProcessMemory(
            host.handle,
            ptr,
            &args as *const ProbeDeadlockArgs as *const c_void,
            size,
            None,
        )
        .expect("WriteProcessMemory initial ProbeDeadlockArgs");
        ptr
    };

    let start = host.module_proc(normal_mod, b"ProbeDeadlockConcurrency\0");
    let start_fn: unsafe extern "system" fn(*mut c_void) -> u32 =
        unsafe { std::mem::transmute(start) };
    let orchestrator = unsafe {
        CreateRemoteThread(
            host.handle,
            None,
            0,
            Some(start_fn),
            Some(remote_mem as *const c_void),
            0,
            None,
        )
        .expect("CreateRemoteThread(ProbeDeadlockConcurrency)")
    };

    let start_wait = Instant::now();
    loop {
        let mut current = ProbeDeadlockArgs::default();
        unsafe {
            ReadProcessMemory(
                host.handle,
                remote_mem as *const c_void,
                &mut current as *mut ProbeDeadlockArgs as *mut c_void,
                size,
                None,
            )
            .expect("ReadProcessMemory ProbeDeadlockArgs");
        }
        if current.ready != 0 || start_wait.elapsed() > Duration::from_secs(2) {
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }

    let t0 = Instant::now();
    for speed in [2.0, 4.0, 2.0, 4.0, 2.0] {
        host.controller
            .set_speed(speed)
            .expect("concurrent set_speed while threads sleep");
    }

    let deadline = t0 + Duration::from_secs(5);
    let concurrent_ms = loop {
        let mut current = ProbeDeadlockArgs::default();
        unsafe {
            ReadProcessMemory(
                host.handle,
                remote_mem as *const c_void,
                &mut current as *mut ProbeDeadlockArgs as *mut c_void,
                size,
                None,
            )
            .expect("ReadProcessMemory ProbeDeadlockArgs (poll)");
        }
        if current.workers_finished == 8 || Instant::now() >= deadline {
            let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;
            assert_eq!(
                current.workers_finished, 8,
                "concurrent clock/sleep workers did not finish in time: {current:?} (deadlock regression!)"
            );
            break elapsed_ms;
        }
        std::thread::sleep(Duration::from_millis(5));
    };

    let mut code = 0u32;
    assert_eq!(
        unsafe { WaitForSingleObject(orchestrator, 500) },
        WAIT_OBJECT_0,
        "ProbeDeadlockConcurrency orchestrator did not exit promptly"
    );
    unsafe { GetExitCodeThread(orchestrator, &mut code).unwrap() };
    assert_eq!(code, 0, "ProbeDeadlockConcurrency returned {code} after {concurrent_ms:.1}ms");
    assert!(
        concurrent_ms < 500.0,
        "clock/Sleep(10) workers took {concurrent_ms:.1}ms (want < 500ms) while Sleep(5000)/SleepEx(INFINITE) active"
    );

    let mut final_args = ProbeDeadlockArgs::default();
    unsafe {
        ReadProcessMemory(
            host.handle,
            remote_mem as *const c_void,
            &mut final_args as *mut ProbeDeadlockArgs as *mut c_void,
            size,
            None,
        )
        .unwrap();
        let _ = CloseHandle(orchestrator);
        let _ = VirtualFreeEx(host.handle, remote_mem, 0, MEM_RELEASE);
    }
    assert_eq!(final_args.rounds_completed, 48, "not all rounds completed: {final_args:?}");
    assert_eq!(final_args.clock_errors, 0, "clock errors during concurrency: {final_args:?}");
    assert_eq!(final_args.sleep5000_returned, 0, "Sleep(5000) returned early: {final_args:?}");
}
