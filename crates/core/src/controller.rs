//! In-process speedpatch32 controller.
//!
//! Injection is LoadLibraryW of speedpatch32.dll in this process, then
//! GetProcAddress("SP_HookProc") and SetWindowsHookExW(WH_GETMESSAGE).
//! The DLL loads into the target when a target thread dispatches a message.
//! The handshake is the `DzsSpeedyHookComplete.<pid>` event plus the
//! `DzsSpeedy.<pid>` shared-memory state. After success, timeout, or failure
//! the hook is removed and the local module handle is released.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use windows::core::{s, HRESULT, PCWSTR};
use windows::Win32::Foundation::{
    CloseHandle, FreeLibrary, LocalFree, BOOL, ERROR_IO_PENDING, ERROR_NO_MORE_FILES, HANDLE,
    HINSTANCE, HLOCAL, HWND, LPARAM, LRESULT, WAIT_OBJECT_0, WPARAM,
};
use windows::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Thread32First, Thread32Next, TH32CS_SNAPTHREAD, THREADENTRY32,
};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::SystemInformation::{
    IMAGE_FILE_MACHINE_AMD64, IMAGE_FILE_MACHINE_ARM64, IMAGE_FILE_MACHINE_I386,
    IMAGE_FILE_MACHINE_UNKNOWN,
};
use windows::Win32::System::Threading::{
    CreateEventW, IsWow64Process2, OpenProcess, ResetEvent, WaitForSingleObject,
    PROCESS_QUERY_INFORMATION, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowThreadProcessId, IsWindowVisible, PostThreadMessageW, SetWindowsHookExW,
    UnhookWindowsHookEx, HHOOK, WH_GETMESSAGE, WM_NULL,
};

use crate::shared::{self, Handshake, RawState};
use crate::winutil::to_wide;

const HOOK_WAIT: Duration = Duration::from_secs(15);
const DEFAULT_SPEED: f64 = 1.0;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TargetState {
    NotInjected,
    Initializing,
    Enabled,
    Disabled,
    Failed(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InjectError {
    UnsupportedArchitecture(String),
    Failed(String),
}

impl std::fmt::Display for InjectError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            InjectError::UnsupportedArchitecture(detail) => {
                write!(formatter, "unsupported architecture: {detail}")
            }
            InjectError::Failed(detail) => write!(formatter, "{detail}"),
        }
    }
}

impl std::error::Error for InjectError {}

type HookProc = unsafe extern "system" fn(i32, WPARAM, LPARAM) -> LRESULT;

struct InstalledHook {
    hook: HHOOK,
    thread_id: u32,
}

struct HookInstall {
    hooks: Vec<InstalledHook>,
    module: Option<windows::Win32::Foundation::HMODULE>,
}

unsafe impl Send for HookInstall {}

impl HookInstall {
    fn release(&mut self) {
        unsafe {
            for installed in self.hooks.drain(..) {
                let _ = UnhookWindowsHookEx(installed.hook);
            }
            if let Some(module) = self.module.take() {
                let _ = FreeLibrary(module);
            }
        }
    }
}

impl Drop for HookInstall {
    fn drop(&mut self) {
        self.release();
    }
}

struct CompletionEvent {
    handle: HANDLE,
}

impl CompletionEvent {
    fn create(pid: u32) -> Result<Self, String> {
        let name = to_wide(&format!("DzsSpeedyHookComplete.{pid}"));
        let sddl = to_wide("D:(A;;GA;;;SY)(A;;GA;;;BA)(A;;0x0002;;;AU)S:(ML;;NW;;;LW)");
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                PCWSTR::from_raw(sddl.as_ptr()),
                SDDL_REVISION_1,
                &mut descriptor,
                None,
            )
        }
        .map_err(|error| format!("completion event security descriptor failed: {error:?}"))?;
        let attributes = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor.0,
            bInheritHandle: BOOL::from(false),
        };
        let handle = unsafe {
            CreateEventW(Some(&attributes), true, false, PCWSTR::from_raw(name.as_ptr()))
        };
        unsafe {
            let _ = LocalFree(HLOCAL(descriptor.0));
        }
        let handle = handle
            .map_err(|error| format!("CreateEventW(DzsSpeedyHookComplete.{pid}) failed: {error:?}"))?;
        if let Err(error) = unsafe { ResetEvent(handle) } {
            unsafe {
                let _ = CloseHandle(handle);
            }
            return Err(format!("ResetEvent(DzsSpeedyHookComplete.{pid}) failed: {error:?}"));
        }
        Ok(Self { handle })
    }

    fn signaled(&self) -> bool {
        unsafe { WaitForSingleObject(self.handle, 0) == WAIT_OBJECT_0 }
    }
}

impl Drop for CompletionEvent {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.handle);
        }
    }
}

/// Owns tracked target PIDs and disables every one of them on shutdown.
pub struct Controller {
    dll_path: PathBuf,
    tracked: Mutex<HashSet<u32>>,
    shut_down: Mutex<bool>,
    speed_state: Mutex<SpeedState>,
}

struct SpeedState {
    factor: f64,
    mapping: Option<shared::SpeedMapping>,
}

impl Controller {
    pub fn new(dll_path: impl Into<PathBuf>) -> Self {
        Self {
            dll_path: dll_path.into(),
            tracked: Mutex::new(HashSet::new()),
            shut_down: Mutex::new(false),
            speed_state: Mutex::new(SpeedState {
                factor: DEFAULT_SPEED,
                mapping: None,
            }),
        }
    }

    /// speedpatch32.dll next to the executable, or the path the build recorded.
    pub fn from_default_dll() -> Result<Self, InjectError> {
        let path = default_dll_path().ok_or_else(|| {
            InjectError::Failed("speedpatch32.dll was not found next to the executable or build output".into())
        })?;
        Ok(Self::new(path))
    }

    pub fn dll_path(&self) -> &Path {
        &self.dll_path
    }

    pub fn inject(&self, pid: u32) -> Result<TargetState, InjectError> {
        self.ensure_live()?;
        match target_machine(pid) {
            Ok(IMAGE_FILE_MACHINE_I386) => {}
            Ok(other) => {
                return Err(InjectError::UnsupportedArchitecture(format!(
                    "pid={pid} is machine 0x{:04X}, not 32-bit (0x014C); injection refused",
                    other.0
                )));
            }
            Err(detail) => return Err(InjectError::UnsupportedArchitecture(detail)),
        }
        if !self.dll_path.is_file() {
            return Err(InjectError::Failed(format!(
                "speedpatch32.dll missing at {}",
                self.dll_path.display()
            )));
        }

        if let Some(handshake) = shared::read_handshake(pid).map_err(InjectError::Failed)? {
            if matches!(handshake.state, RawState::Enabled | RawState::Disabled) {
                self.track(pid);
                return Ok(state_of(Some(&handshake)));
            }
        }

        self.track(pid);
        match self.inject_hook(pid) {
            Ok(state) => {
                if self.is_shut_down() {
                    shared::write_enabled(pid, false).map_err(InjectError::Failed)?;
                    return Ok(TargetState::Disabled);
                }
                let factor = self.current_speed_factor();
                self.apply_speed_to_loaded_module(factor)?;
                Ok(state)
            }
            Err(error) => {
                self.untrack(pid);
                Err(error)
            }
        }
    }

    pub fn set_speed(&self, factor: f64) -> Result<(), InjectError> {
        self.ensure_live()?;
        {
            let mut state = self.lock_speed_state()?;
            if state.mapping.is_none() {
                state.mapping = Some(
                    shared::SpeedMapping::open_or_create(factor).map_err(InjectError::Failed)?,
                );
            }
            state.mapping.as_ref().unwrap().write(factor).map_err(InjectError::Failed)?;
            state.factor = factor;
        }
        self.apply_speed_to_loaded_module(factor)
    }

    pub fn get_speed(&self) -> Option<f64> {
        let state = self.speed_state.lock().ok()?;
        state.mapping.as_ref()?.read()
    }

    pub fn enable(&self, pid: u32) -> Result<(), InjectError> {
        self.ensure_live()?;
        shared::write_enabled(pid, true).map_err(InjectError::Failed)?;
        self.track(pid);
        if self.is_shut_down() {
            let _ = shared::write_enabled(pid, false);
            return Err(InjectError::Failed("controller is shut down".into()));
        }
        let factor = self.current_speed_factor();
        self.apply_speed_to_loaded_module(factor)
    }

    fn apply_speed_to_loaded_module(&self, factor: f64) -> Result<(), InjectError> {
        let wide = to_wide(&self.dll_path.to_string_lossy());
        unsafe {
            let module = LoadLibraryW(PCWSTR::from_raw(wide.as_ptr())).map_err(|error| {
                InjectError::Failed(format!("LoadLibraryW for SP_SetSpeed failed: {error:?}"))
            })?;
            let set_speed = GetProcAddress(module, s!("SP_SetSpeed"));
            let applied = if let Some(set_speed) = set_speed {
                let set_speed: unsafe extern "C" fn(f64) = std::mem::transmute(set_speed);
                set_speed(factor);
                Ok(())
            } else {
                Err(InjectError::Failed("GetProcAddress(SP_SetSpeed) failed".into()))
            };
            let _ = FreeLibrary(module);
            applied
        }
    }

    pub fn disable(&self, pid: u32) -> Result<(), InjectError> {
        self.ensure_live()?;
        shared::write_enabled(pid, false).map_err(InjectError::Failed)
    }

    pub fn status(&self, pid: u32) -> Result<TargetState, InjectError> {
        let handshake = shared::read_handshake(pid).map_err(InjectError::Failed)?;
        Ok(state_of(handshake.as_ref()))
    }

    pub fn tracked(&self) -> Vec<u32> {
        self.tracked.lock().map(|set| set.iter().copied().collect()).unwrap_or_default()
    }

    /// Set every tracked target to Disabled and stop accepting new work.
    pub fn shutdown(&self) {
        if let Ok(mut flag) = self.shut_down.lock() {
            *flag = true;
        }
        let pids = self.tracked.lock().map(|mut set| {
            let pids: Vec<u32> = set.iter().copied().collect();
            set.clear();
            pids
        });
        if let Ok(pids) = pids {
            for pid in pids {
                let _ = shared::write_enabled(pid, false);
            }
        }
    }

    fn ensure_live(&self) -> Result<(), InjectError> {
        match self.shut_down.lock() {
            Ok(flag) if *flag => Err(InjectError::Failed("controller is shut down".into())),
            Ok(_) => Ok(()),
            Err(_) => Err(InjectError::Failed("controller lock is poisoned".into())),
        }
    }

    fn is_shut_down(&self) -> bool {
        self.shut_down.lock().map(|flag| *flag).unwrap_or(true)
    }

    fn lock_speed_state(&self) -> Result<MutexGuard<'_, SpeedState>, InjectError> {
        self.speed_state
            .lock()
            .map_err(|_| InjectError::Failed("controller speed lock is poisoned".into()))
    }

    fn current_speed_factor(&self) -> f64 {
        self.speed_state
            .lock()
            .map(|state| state.factor)
            .unwrap_or(DEFAULT_SPEED)
    }

    fn track(&self, pid: u32) {
        if let Ok(mut set) = self.tracked.lock() {
            if self.is_shut_down() {
                let _ = shared::write_enabled(pid, false);
                return;
            }
            set.insert(pid);
        }
    }

    fn untrack(&self, pid: u32) {
        if let Ok(mut set) = self.tracked.lock() {
            set.remove(&pid);
        }
    }

    fn inject_hook(&self, pid: u32) -> Result<TargetState, InjectError> {
        let threads = hook_threads(pid).map_err(InjectError::Failed)?;
        let completion = CompletionEvent::create(pid).map_err(InjectError::Failed)?;
        let wide = to_wide(&self.dll_path.to_string_lossy());
        let module = unsafe { LoadLibraryW(PCWSTR::from_raw(wide.as_ptr())) }
            .map_err(|error| InjectError::Failed(format!("LoadLibraryW({}) failed: {error:?}", self.dll_path.display())))?;
        let proc = match unsafe { GetProcAddress(module, s!("SP_HookProc")) } {
            Some(proc) => proc,
            None => {
                unsafe {
                    let _ = FreeLibrary(module);
                }
                return Err(InjectError::Failed("GetProcAddress(SP_HookProc) failed".into()));
            }
        };
        let hook_proc = unsafe { std::mem::transmute::<unsafe extern "system" fn() -> isize, HookProc>(proc) };

        let mut install = HookInstall { hooks: Vec::new(), module: Some(module) };
        let mut errors = Vec::new();
        for thread_id in &threads {
            match unsafe {
                SetWindowsHookExW(WH_GETMESSAGE, Some(hook_proc), HINSTANCE(module.0), *thread_id)
            } {
                Ok(hook) => install.hooks.push(InstalledHook { hook, thread_id: *thread_id }),
                Err(error) => errors.push(format!("thread={thread_id}: {error:?}")),
            }
        }
        if install.hooks.is_empty() {
            return Err(InjectError::Failed(format!(
                "SetWindowsHookExW(WH_GETMESSAGE, pid={pid}) failed: {}",
                errors.join("; ")
            )));
        }

        let mut posted = false;
        for installed in &install.hooks {
            if unsafe { PostThreadMessageW(installed.thread_id, WM_NULL, None, None) }.is_ok() {
                posted = true;
            }
        }
        if !posted {
            return Err(InjectError::Failed(format!(
                "PostThreadMessageW(WM_NULL) failed for every hooked thread of pid={pid}"
            )));
        }

        let outcome = wait_for_handshake(pid, &completion);
        install.release();
        outcome
    }
}

impl Drop for Controller {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn wait_for_handshake(pid: u32, completion: &CompletionEvent) -> Result<TargetState, InjectError> {
    let deadline = Instant::now() + HOOK_WAIT;
    loop {
        if let Some(handshake) = shared::read_handshake(pid).map_err(InjectError::Failed)? {
            if handshake_done(&handshake) {
                return match handshake.state {
                    RawState::Enabled | RawState::Disabled => Ok(state_of(Some(&handshake))),
                    RawState::Failed => Err(InjectError::Failed(format!(
                        "SP_Initialize failed for pid={pid}: init_result=0x{:08x}",
                        handshake.init_result
                    ))),
                    RawState::Initializing => Err(InjectError::Failed(format!(
                        "pid={pid} handshake finished while still Initializing"
                    ))),
                };
            }
        }
        if Instant::now() >= deadline {
            return Err(InjectError::Failed(format!(
                "SP_HookProc did not publish a handshake for pid={pid} within {}s (completion_signaled={})",
                HOOK_WAIT.as_secs(),
                completion.signaled()
            )));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn handshake_done(handshake: &Handshake) -> bool {
    handshake.callback_completed
        && handshake.hook_thread_id != 0
        && handshake.init_result != ERROR_IO_PENDING.0
        && !matches!(handshake.state, RawState::Initializing)
}

fn state_of(handshake: Option<&Handshake>) -> TargetState {
    match handshake.map(|value| value.state) {
        Some(RawState::Enabled) => TargetState::Enabled,
        Some(RawState::Disabled) => TargetState::Disabled,
        Some(RawState::Initializing) => TargetState::Initializing,
        Some(RawState::Failed) => {
            TargetState::Failed("speedpatch reported Failed in DzsSpeedy.<pid>".into())
        }
        None => TargetState::NotInjected,
    }
}

fn default_dll_path() -> Option<PathBuf> {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let sibling = dir.join("speedpatch32.dll");
            if sibling.is_file() {
                return Some(sibling);
            }
        }
    }
    let built = PathBuf::from(env!("SPEEDPATCH32_DLL"));
    if built.is_file() {
        return Some(built);
    }
    None
}

/// Process machine as reported by IsWow64Process2. Native 32-bit and WOW64
/// both come back as I386. Anything else is refused before injection.
fn target_machine(pid: u32) -> Result<windows::Win32::System::SystemInformation::IMAGE_FILE_MACHINE, String> {
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid)
            .or_else(|_| OpenProcess(PROCESS_QUERY_INFORMATION, false, pid))
            .map_err(|error| format!("OpenProcess(pid={pid}) failed: {error:?}"))?;
        let mut process_machine = IMAGE_FILE_MACHINE_UNKNOWN;
        let mut native_machine = IMAGE_FILE_MACHINE_UNKNOWN;
        let result = IsWow64Process2(handle, &mut process_machine, Some(&mut native_machine));
        let _ = CloseHandle(handle);
        result.map_err(|error| format!("IsWow64Process2(pid={pid}) failed: {error:?}"))?;
        let machine = if process_machine == IMAGE_FILE_MACHINE_UNKNOWN {
            native_machine
        } else {
            process_machine
        };
        match machine {
            IMAGE_FILE_MACHINE_I386 => Ok(machine),
            IMAGE_FILE_MACHINE_AMD64 => Err(format!(
                "pid={pid} is x64 (machine 0x{:04X}); this controller only injects 32-bit targets",
                machine.0
            )),
            IMAGE_FILE_MACHINE_ARM64 => Err(format!(
                "pid={pid} is ARM64 (machine 0x{:04X}); this controller only injects 32-bit targets",
                machine.0
            )),
            IMAGE_FILE_MACHINE_UNKNOWN => Err(format!(
                "IsWow64Process2(pid={pid}) returned an unknown architecture"
            )),
            other => Err(format!(
                "pid={pid} has unsupported machine 0x{:04X}; this controller only injects 32-bit targets",
                other.0
            )),
        }
    }
}

fn hook_threads(pid: u32) -> Result<Vec<u32>, String> {
    let mut ordered = window_threads(pid);
    for thread_id in process_threads(pid)? {
        if thread_id != 0 && !ordered.contains(&thread_id) {
            ordered.push(thread_id);
        }
    }
    if ordered.is_empty() {
        return Err(format!("no hook thread candidate for pid={pid}"));
    }
    Ok(ordered)
}

struct WindowSearch {
    pid: u32,
    threads: Vec<u32>,
}

fn window_threads(pid: u32) -> Vec<u32> {
    let mut search = WindowSearch { pid, threads: Vec::new() };
    unsafe {
        let _ = EnumWindows(
            Some(collect_windows),
            LPARAM(&mut search as *mut WindowSearch as isize),
        );
    }
    search.threads
}

unsafe extern "system" fn collect_windows(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let search = unsafe { &mut *(lparam.0 as *mut WindowSearch) };
    let mut window_pid = 0u32;
    let thread_id = unsafe { GetWindowThreadProcessId(hwnd, Some(&mut window_pid)) };
    if window_pid == search.pid && thread_id != 0 && unsafe { IsWindowVisible(hwnd) }.as_bool() {
        if !search.threads.contains(&thread_id) {
            search.threads.push(thread_id);
        }
    }
    BOOL::from(true)
}

fn process_threads(pid: u32) -> Result<Vec<u32>, String> {
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) }
        .map_err(|error| format!("CreateToolhelp32Snapshot(threads) failed: {error:?}"))?;
    let mut threads = Vec::new();
    let mut entry = THREADENTRY32 {
        dwSize: std::mem::size_of::<THREADENTRY32>() as u32,
        ..Default::default()
    };
    let first = unsafe { Thread32First(snapshot, &mut entry) };
    if let Err(error) = first {
        unsafe {
            let _ = CloseHandle(snapshot);
        }
        if error.code() == HRESULT::from_win32(ERROR_NO_MORE_FILES.0) {
            return Ok(threads);
        }
        return Err(format!("Thread32First failed: {error:?}"));
    }
    loop {
        if entry.th32OwnerProcessID == pid && entry.th32ThreadID != 0 {
            threads.push(entry.th32ThreadID);
        }
        match unsafe { Thread32Next(snapshot, &mut entry) } {
            Ok(()) => {}
            Err(error) if error.code() == HRESULT::from_win32(ERROR_NO_MORE_FILES.0) => break,
            Err(error) => {
                unsafe {
                    let _ = CloseHandle(snapshot);
                }
                return Err(format!("Thread32Next failed: {error:?}"));
            }
        }
    }
    unsafe {
        let _ = CloseHandle(snapshot);
    }
    Ok(threads)
}
