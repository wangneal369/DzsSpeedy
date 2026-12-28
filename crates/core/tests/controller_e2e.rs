//! End-to-end tests against the real speedpatch32.dll and the hooktest fixtures.
//!
//! Injection is the real LoadLibraryW, GetProcAddress, and SetWindowsHookExW
//! path, with the real DzsSpeedy shared memory and the real handshake.
//! GetTickCount is sampled inside the target only as a measurement, after the
//! hook has loaded the real DLL. That sample is not the injection path.

use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use dzs_core::{
    enumerate_modules, enumerate_processes_fast, enumerate_processes_full, get_system_stats,
    Controller, InjectError, TargetState,
};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn spawn(name: &str) -> Child {
    let path = repo_root().join("_tools/hooktest").join(name);
    Command::new(&path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap_or_else(|error| panic!("spawn {} failed: {error}", path.display()))
}

fn kill(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}

/// Read GetTickCount inside an already-injected target. The exit code of a
/// remote thread started at kernel32!GetTickCount is the value the target's
/// hooked GetTickCount returns.
fn remote_tick(pid: u32) -> u32 {
    use std::ffi::c_void;
    use windows::core::s;
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};
    use windows::Win32::System::Threading::{
        CreateRemoteThread, GetExitCodeThread, OpenProcess, WaitForSingleObject, INFINITE,
        PROCESS_CREATE_THREAD, PROCESS_QUERY_INFORMATION, PROCESS_VM_OPERATION, PROCESS_VM_READ,
        PROCESS_VM_WRITE,
    };
    unsafe {
        let kernel = GetModuleHandleA(s!("kernel32.dll")).expect("kernel32");
        let tick = GetProcAddress(kernel, s!("GetTickCount")).expect("GetTickCount");
        let access = PROCESS_CREATE_THREAD
            | PROCESS_QUERY_INFORMATION
            | PROCESS_VM_OPERATION
            | PROCESS_VM_READ
            | PROCESS_VM_WRITE;
        let process = OpenProcess(access, false, pid).expect("open target for tick sample");
        let start = std::mem::transmute::<
            unsafe extern "system" fn() -> isize,
            unsafe extern "system" fn(*mut c_void) -> u32,
        >(tick);
        let thread = CreateRemoteThread(process, None, 0, Some(start), None, 0, None)
            .expect("CreateRemoteThread(GetTickCount)");
        let _ = WaitForSingleObject(thread, INFINITE);
        let mut code = 0u32;
        GetExitCodeThread(thread, &mut code).expect("GetExitCodeThread");
        let _ = CloseHandle(thread);
        let _ = CloseHandle(process);
        code
    }
}

fn tick_rate(pid: u32) -> f64 {
    let first = remote_tick(pid);
    let wall = Instant::now();
    std::thread::sleep(Duration::from_millis(500));
    let second = remote_tick(pid);
    let elapsed = wall.elapsed().as_secs_f64().max(0.001);
    second.wrapping_sub(first) as f64 / elapsed / 1000.0
}

#[test]
fn fixture32_inject_speed_disable_enable_and_shutdown() {
    let mut child = spawn("fixture32.exe");
    let pid = child.id();
    std::thread::sleep(Duration::from_millis(400));
    let controller = Controller::from_default_dll().expect("speedpatch32.dll");

    let state = controller.inject(pid).expect("inject fixture32");
    assert!(
        matches!(state, TargetState::Enabled | TargetState::Disabled),
        "inject returned {state:?}"
    );
    assert!(
        enumerate_modules(pid)
            .iter()
            .any(|module| module.name.eq_ignore_ascii_case("speedpatch32.dll")),
        "speedpatch32.dll was not loaded into fixture32"
    );

    controller.set_speed(4.0).expect("set_speed");
    controller.enable(pid).expect("enable");
    assert_eq!(controller.status(pid).unwrap(), TargetState::Enabled);
    let fast = tick_rate(pid);
    assert!(fast > 2.5, "set_speed(4.0) did not take effect, observed rate {fast:.2}x");

    controller.disable(pid).expect("disable");
    assert_eq!(controller.status(pid).unwrap(), TargetState::Disabled);
    let normal = tick_rate(pid);
    assert!(normal < 1.8, "disable did not restore normal speed, observed rate {normal:.2}x");

    controller.enable(pid).expect("re-enable");
    let fast_again = tick_rate(pid);
    assert!(fast_again > 2.5, "enable did not restore 4x, observed rate {fast_again:.2}x");

    controller.shutdown();
    assert_eq!(controller.status(pid).unwrap(), TargetState::Disabled);
    let stopped = tick_rate(pid);
    assert!(stopped < 1.8, "shutdown did not stop the speed change, observed rate {stopped:.2}x");

    kill(&mut child);
}

#[test]
fn fixture64_is_refused_without_injection() {
    let mut child = spawn("fixture64.exe");
    let pid = child.id();
    std::thread::sleep(Duration::from_millis(300));
    let controller = Controller::from_default_dll().expect("speedpatch32.dll");
    let error = controller.inject(pid).expect_err("x64 inject must fail");
    match error {
        InjectError::UnsupportedArchitecture(detail) => {
            let lower = detail.to_ascii_lowercase();
            assert!(
                lower.contains("x64") || detail.contains("8664"),
                "architecture error did not name x64: {detail}"
            );
        }
        InjectError::Failed(detail) => panic!("expected an architecture error, got: {detail}"),
    }
    assert_eq!(controller.status(pid).unwrap(), TargetState::NotInjected);
    assert!(
        enumerate_modules(pid).is_empty(),
        "a refused x64 target must not be injected"
    );
    kill(&mut child);
}

#[test]
fn enumeration_splits_x86_and_x64_and_stats_are_present() {
    let mut child = spawn("fixture32.exe");
    std::thread::sleep(Duration::from_millis(300));
    let processes = enumerate_processes_full();
    let mine = processes
        .iter()
        .find(|process| process.pid == std::process::id())
        .expect("self missing from enumeration");
    assert_eq!(mine.arch, "x86");
    let fixture_info = processes
        .iter()
        .find(|process| process.pid == child.id())
        .expect("fixture32 missing from enumeration");
    assert_eq!(fixture_info.arch, "x86");
    assert!(
        processes.iter().any(|process| process.arch == "x64"),
        "enumeration did not distinguish any x64 process"
    );

    let modules = enumerate_modules(std::process::id());
    assert!(
        modules.iter().any(|module| module.name.eq_ignore_ascii_case("ntdll.dll")),
        "32-bit module enumeration returned no ntdll.dll"
    );

    let stats = get_system_stats();
    assert!(stats.os_version.starts_with("Windows"), "{}", stats.os_version);
    assert!((0.0..=100.0).contains(&stats.memory_pct), "{}", stats.memory_pct);
    let again = get_system_stats();
    assert!((0.0..=100.0).contains(&again.cpu_pct), "{}", again.cpu_pct);

    kill(&mut child);
}

#[test]
fn speedpatch32_dll_is_i686_and_no_bridge_binaries() {
    let dll = Controller::from_default_dll().expect("dll").dll_path().to_path_buf();
    let bytes = std::fs::read(&dll).unwrap();
    let pe = u32::from_le_bytes(bytes[0x3c..0x40].try_into().unwrap()) as usize;
    let machine = u16::from_le_bytes(bytes[pe + 4..pe + 6].try_into().unwrap());
    assert_eq!(machine, 0x14c, "machine is 0x{machine:04X}, want i686 0x14C");

    let out_dir = dll.parent().unwrap();
    for banned in ["speedpatch64.dll", "bridge32.exe", "bridge64.exe"] {
        assert!(!out_dir.join(banned).exists(), "{banned} was produced");
    }
}

#[test]
fn drop_stops_the_speed_change() {
    let mut child = spawn("fixture32.exe");
    let pid = child.id();
    std::thread::sleep(Duration::from_millis(400));
    {
        let controller = Controller::from_default_dll().unwrap();
        controller.inject(pid).unwrap();
        controller.set_speed(4.0).unwrap();
        controller.enable(pid).unwrap();
        let fast = tick_rate(pid);
        assert!(fast > 2.5, "precondition failed, rate {fast:.2}x");
    }
    let stopped = tick_rate(pid);
    assert!(stopped < 1.8, "Drop did not stop the speed change, observed rate {stopped:.2}x");
    kill(&mut child);
}

#[test]
fn speed_set_before_injection_survives_first_inject_and_enable() {
    let mut child = spawn("fixture32.exe");
    let pid = child.id();
    std::thread::sleep(Duration::from_millis(400));
    let controller = Controller::from_default_dll().expect("speedpatch32.dll");

    controller.set_speed(4.0).expect("pre-injection set_speed(4.0)");
    assert_eq!(controller.get_speed(), Some(4.0), "get_speed before inject");

    controller.inject(pid).expect("inject fixture32");
    assert_eq!(controller.get_speed(), Some(4.0), "get_speed after inject");
    controller.enable(pid).expect("enable fixture32");
    assert_eq!(controller.get_speed(), Some(4.0), "get_speed after enable");

    let fast = tick_rate(pid);
    assert!(fast > 2.5, "pre-injection speed 4.0 lost after inject+enable, rate {fast:.2}x");

    controller.shutdown();
    kill(&mut child);
}

#[test]
fn enumerate_processes_fast_finds_live_x86_processes() {
    let mut child = spawn("fixture32.exe");
    std::thread::sleep(Duration::from_millis(300));
    enumerate_processes_full();
    let fast = enumerate_processes_fast();
    let mine = fast
        .iter()
        .find(|process| process.pid == std::process::id())
        .expect("self missing from fast enumeration");
    assert_eq!(mine.arch, "x86");
    let fixture = fast
        .iter()
        .find(|process| process.pid == child.id())
        .expect("fixture32 missing from fast enumeration");
    assert_eq!(fixture.arch, "x86");
    kill(&mut child);
}
