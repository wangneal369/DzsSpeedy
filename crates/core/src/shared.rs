//! Shared memory the speedpatch32.dll and this process both use.
//!
//! `DzsSpeedy.SpeedFactor` is one global `f64`.
//! `DzsSpeedy.<pid>` is three `u32` words the DLL owns:
//! state, init result, and the hook thread id with its completion bit.

use std::sync::atomic::{AtomicU32, Ordering};

use windows::core::{HRESULT, PCWSTR};
use windows::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, ERROR_FILE_NOT_FOUND, HANDLE,
    INVALID_HANDLE_VALUE,
};
use windows::Win32::System::Memory::{
    CreateFileMappingW, MapViewOfFile, OpenFileMappingW, UnmapViewOfFile, FILE_MAP_READ,
    FILE_MAP_WRITE, PAGE_READWRITE,
};

use crate::winutil::to_wide;

pub const STATE_INITIALIZING: u32 = 0x49;
pub const STATE_DISABLED: u32 = 0x44;
pub const STATE_ENABLED: u32 = 0x45;
pub const STATE_FAILED: u32 = 0x46;
pub const HOOK_COMPLETED_BIT: u32 = 1 << 31;
pub const SPEED_MIN: f64 = 0.001;
pub const SPEED_MAX: f64 = 1000.0;

const FACTOR_NAME: &str = "DzsSpeedy.SpeedFactor";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RawState {
    Initializing,
    Enabled,
    Disabled,
    Failed,
}

#[derive(Debug, Clone, Copy)]
pub struct Handshake {
    pub state: RawState,
    pub init_result: u32,
    pub hook_thread_id: u32,
    pub callback_completed: bool,
}

fn pid_name(pid: u32) -> Vec<u16> {
    to_wide(&format!("DzsSpeedy.{pid}"))
}

struct Mapped {
    handle: HANDLE,
    view: windows::Win32::System::Memory::MEMORY_MAPPED_VIEW_ADDRESS,
}

impl Drop for Mapped {
    fn drop(&mut self) {
        unsafe {
            let _ = UnmapViewOfFile(self.view);
            let _ = CloseHandle(self.handle);
        }
    }
}

fn map(handle: HANDLE, access: windows::Win32::System::Memory::FILE_MAP, bytes: usize) -> Result<Mapped, String> {
    let view = unsafe { MapViewOfFile(handle, access, 0, 0, bytes) };
    if view.Value.is_null() {
        let error = unsafe { GetLastError() };
        unsafe {
            let _ = CloseHandle(handle);
        }
        return Err(format!("MapViewOfFile failed: gle={}", error.0));
    }
    Ok(Mapped { handle, view })
}

pub(crate) struct SpeedMapping {
    handle: HANDLE,
    view: *mut f64,
}

unsafe impl Send for SpeedMapping {}
unsafe impl Sync for SpeedMapping {}

impl SpeedMapping {
    pub fn open_or_create(initial: f64) -> Result<Self, String> {
        if !(SPEED_MIN..=SPEED_MAX).contains(&initial) {
            return Err(format!("speed factor {initial} is outside {SPEED_MIN}..={SPEED_MAX}"));
        }
        let name = to_wide(FACTOR_NAME);
        unsafe {
            let handle = CreateFileMappingW(
                INVALID_HANDLE_VALUE,
                None,
                PAGE_READWRITE,
                0,
                std::mem::size_of::<f64>() as u32,
                PCWSTR::from_raw(name.as_ptr()),
            )
            .map_err(|error| format!("CreateFileMapping(DzsSpeedy.SpeedFactor): {error:?}"))?;
            let already_existed = GetLastError() == ERROR_ALREADY_EXISTS;
            let mapped = match map(handle, FILE_MAP_READ | FILE_MAP_WRITE, std::mem::size_of::<f64>()) {
                Ok(mapped) => mapped,
                Err(error) => {
                    let _ = CloseHandle(handle);
                    return Err(error);
                }
            };
            let view = mapped.view.Value as *mut f64;
            std::mem::forget(mapped);
            let mapping = Self { handle, view };
            let current = *mapping.view;
            if !already_existed || !(SPEED_MIN..=SPEED_MAX).contains(&current) {
                *mapping.view = initial;
            }
            Ok(mapping)
        }
    }

    pub fn write(&self, factor: f64) -> Result<(), String> {
        if !(SPEED_MIN..=SPEED_MAX).contains(&factor) {
            return Err(format!("speed factor {factor} is outside {SPEED_MIN}..={SPEED_MAX}"));
        }
        unsafe {
            *self.view = factor;
        }
        Ok(())
    }

    pub(crate) fn read(&self) -> Option<f64> {
        let value = unsafe { *self.view };
        if (SPEED_MIN..=SPEED_MAX).contains(&value) {
            Some(value)
        } else {
            None
        }
    }
}

impl Drop for SpeedMapping {
    fn drop(&mut self) {
        unsafe {
            let _ = UnmapViewOfFile(windows::Win32::System::Memory::MEMORY_MAPPED_VIEW_ADDRESS {
                Value: self.view.cast(),
            });
            let _ = CloseHandle(self.handle);
        }
    }
}

/// `Ok(None)` means the mapping does not exist yet.
pub fn read_handshake(pid: u32) -> Result<Option<Handshake>, String> {
    let name = pid_name(pid);
    let bytes = std::mem::size_of::<u32>() * 3;
    unsafe {
        let handle = match OpenFileMappingW(FILE_MAP_READ.0, false, PCWSTR::from_raw(name.as_ptr())) {
            Ok(handle) => handle,
            Err(error) if error.code() == HRESULT::from_win32(ERROR_FILE_NOT_FOUND.0) => return Ok(None),
            Err(error) => {
                return Err(format!("OpenFileMapping(DzsSpeedy.{pid}) failed: {error:?}"));
            }
        };
        let mapped = map(handle, FILE_MAP_READ, bytes)?;
        let words = mapped.view.Value as *const AtomicU32;
        let state = (&*words).load(Ordering::Acquire);
        let init_result = (&*words.add(1)).load(Ordering::Acquire);
        let raw_thread = (&*words.add(2)).load(Ordering::Acquire);
        let parsed = match state {
            0 | STATE_INITIALIZING => RawState::Initializing,
            STATE_ENABLED => RawState::Enabled,
            STATE_DISABLED => RawState::Disabled,
            STATE_FAILED => RawState::Failed,
            value => {
                return Err(format!("DzsSpeedy.{pid} has unsupported state 0x{value:08x}"));
            }
        };
        Ok(Some(Handshake {
            state: parsed,
            init_result,
            hook_thread_id: raw_thread & !HOOK_COMPLETED_BIT,
            callback_completed: raw_thread & HOOK_COMPLETED_BIT != 0,
        }))
    }
}

/// Set the DLL state word to Enabled or Disabled. Failed is left alone.
pub fn write_enabled(pid: u32, enabled: bool) -> Result<(), String> {
    let name = pid_name(pid);
    unsafe {
        let handle = OpenFileMappingW(
            (FILE_MAP_READ | FILE_MAP_WRITE).0,
            false,
            PCWSTR::from_raw(name.as_ptr()),
        )
        .map_err(|error| format!("OpenFileMapping(DzsSpeedy.{pid}): {error:?}"))?;
        let mapped = map(handle, FILE_MAP_READ | FILE_MAP_WRITE, std::mem::size_of::<u32>())?;
        let state = &*(mapped.view.Value as *const AtomicU32);
        let desired = if enabled { STATE_ENABLED } else { STATE_DISABLED };
        loop {
            let current = state.load(Ordering::Acquire);
            if current == desired {
                return Ok(());
            }
            if current == STATE_FAILED {
                return Err(format!("pid={pid} is Failed; restart the target before changing state"));
            }
            match current {
                STATE_INITIALIZING | STATE_ENABLED | STATE_DISABLED => {
                    if state
                        .compare_exchange(current, desired, Ordering::AcqRel, Ordering::Acquire)
                        .is_ok()
                    {
                        return Ok(());
                    }
                }
                value => {
                    return Err(format!("DzsSpeedy.{pid} has unsupported state 0x{value:08x}"));
                }
            }
        }
    }
}
