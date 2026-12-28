//! In-process speedpatch32 controller, process enumeration, and system stats.
//!
//! There is no resident bridge and no named pipe. The controller talks to
//! speedpatch32.dll through shared memory and a WH_GETMESSAGE hook.

mod controller;
mod process;
mod shared;
mod stats;
mod winutil;

pub use controller::{Controller, InjectError, TargetState};
pub use process::{ModuleInfo, ProcessIcon, ProcessInfo};
pub use stats::{GpuStats, SystemStats};

pub use process::{
    enumerate_modules, enumerate_processes_fast, enumerate_processes_full, get_process_icon,
    get_process_icon_rgba, process_start_time,
};
pub use stats::get_system_stats;
