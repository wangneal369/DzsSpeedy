use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use dzs_app::model::{
    clamp_speed, filter_processes, nudge_speed, sort_modules, to_slider, to_speed, ModuleSort,
    ProcessFilter, ProcessIdentity, TargetTracker, SPEED_PRESETS, SPEED_STEP,
};
use dzs_core::{
    enumerate_modules, enumerate_processes_full, get_process_icon_rgba, get_system_stats,
    process_start_time, Controller, InjectError, ModuleInfo, ProcessIcon, ProcessInfo, TargetState,
};
use slint::{
    Color, ComponentHandle, Image, ModelRc, Rgba8Pixel, SharedPixelBuffer, VecModel, Weak,
};
use windows::core::w;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

use crate::{AppWindow, ModuleRow, ProcessRow};

const GITHUB_URL: &str = "https://github.com/wangneal369/DzsSpeedy";

struct SharedState {
    processes: Vec<ProcessInfo>,
    icons: HashMap<u32, Option<ProcessIcon>>,
    icon_sources: HashMap<u32, String>,
    targets: TargetTracker,
    filter: ProcessFilter,
    selected_pid: Option<u32>,
    selected_identity: Option<ProcessIdentity>,
    modules: Vec<ModuleInfo>,
    module_sort: Option<ModuleSort>,
    speed: f64,
    loading: bool,
    error_message: Option<String>,
}

struct AppContext {
    controller: Arc<Controller>,
    state: Mutex<SharedState>,
}

impl AppContext {
    fn lock(&self) -> MutexGuard<'_, SharedState> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

enum ControlCommand {
    SetSpeed(f64),
    Enable(u32),
    Disable(u32),
    Shutdown,
}

enum ModuleRequest {
    Load(u32),
    Shutdown,
}

pub fn run() -> Result<(), String> {
    let controller = Arc::new(
        Controller::from_default_dll().unwrap_or_else(|_| Controller::new("speedpatch32.dll")),
    );
    let initial_speed = clamp_speed(controller.get_speed().unwrap_or(1.0));
    let context = Arc::new(AppContext {
        controller,
        state: Mutex::new(SharedState {
            processes: Vec::new(),
            icons: HashMap::new(),
            icon_sources: HashMap::new(),
            targets: TargetTracker::new(),
            filter: ProcessFilter::default(),
            selected_pid: None,
            selected_identity: None,
            modules: Vec::new(),
            module_sort: None,
            speed: initial_speed,
            loading: true,
            error_message: None,
        }),
    });

    let ui = AppWindow::new().map_err(|error| error.to_string())?;
    let weak = ui.as_weak();
    let stop = Arc::new(AtomicBool::new(false));
    let (control_tx, control_rx) = mpsc::channel();
    let (module_tx, module_rx) = mpsc::channel();

    install_callbacks(&ui, &context, &weak, &control_tx, &module_tx);

    apply_speed_ui(&ui, initial_speed);
    render_ui(&ui, &context);

    let workers = vec![
        spawn_stats_worker(weak.clone(), stop.clone()),
        spawn_process_worker(context.clone(), weak.clone(), stop.clone()),
        spawn_control_worker(context.clone(), weak.clone(), control_rx, stop.clone()),
        spawn_module_worker(context.clone(), weak.clone(), module_rx, stop.clone()),
    ];

    let run_result = ui.run().map_err(|error| error.to_string());

    stop.store(true, Ordering::Relaxed);
    let _ = control_tx.send(ControlCommand::Shutdown);
    let _ = module_tx.send(ModuleRequest::Shutdown);
    for worker in workers {
        let _ = worker.join();
    }
    context.controller.shutdown();

    run_result
}

fn install_callbacks(
    ui: &AppWindow,
    context: &Arc<AppContext>,
    weak: &Weak<AppWindow>,
    control_tx: &Sender<ControlCommand>,
    module_tx: &Sender<ModuleRequest>,
) {
    {
        let weak = weak.clone();
        ui.on_page_changed(move |page| {
            if let Some(ui) = weak.upgrade() {
                ui.set_current_page(page);
            }
        });
    }

    {
        let context = context.clone();
        let weak = weak.clone();
        let control_tx = control_tx.clone();
        ui.on_speed_slider_changed(move |slider| {
            let speed = to_speed(slider);
            apply_speed(&context, &weak, speed);
            let _ = control_tx.send(ControlCommand::SetSpeed(speed));
        });
    }

    {
        let context = context.clone();
        let weak = weak.clone();
        let control_tx = control_tx.clone();
        ui.on_speed_step_requested(move |direction| {
            let current = context.lock().speed;
            let speed = nudge_speed(current, direction as f64 * SPEED_STEP);
            apply_speed(&context, &weak, speed);
            let _ = control_tx.send(ControlCommand::SetSpeed(speed));
        });
    }

    {
        let context = context.clone();
        let weak = weak.clone();
        let control_tx = control_tx.clone();
        ui.on_speed_reset_requested(move || {
            apply_speed(&context, &weak, 1.0);
            let _ = control_tx.send(ControlCommand::SetSpeed(1.0));
        });
    }

    {
        let context = context.clone();
        let weak = weak.clone();
        let control_tx = control_tx.clone();
        ui.on_preset_requested(move |index| {
            let speed = SPEED_PRESETS
                .get(index.max(0) as usize)
                .copied()
                .unwrap_or(1.0);
            apply_speed(&context, &weak, speed);
            let _ = control_tx.send(ControlCommand::SetSpeed(speed));
        });
    }

    {
        let context = context.clone();
        let weak = weak.clone();
        ui.on_search_edited(move |text| {
            context.lock().filter.query = text.to_string();
            refresh_ui(&context, &weak);
        });
    }

    {
        let context = context.clone();
        let weak = weak.clone();
        ui.on_asura_toggled(move || {
            {
                let mut state = context.lock();
                state.filter.asura_only = !state.filter.asura_only;
            }
            refresh_ui(&context, &weak);
        });
    }

    {
        let context = context.clone();
        let weak = weak.clone();
        ui.on_only_32_bit_toggled(move || {
            {
                let mut state = context.lock();
                state.filter.only_32_bit = !state.filter.only_32_bit;
            }
            refresh_ui(&context, &weak);
        });
    }

    {
        let context = context.clone();
        let weak = weak.clone();
        let module_tx = module_tx.clone();
        ui.on_process_selected(move |pid| {
            let mut state = context.lock();
            let pid = pid.max(0) as u32;
            let Some(process) = state
                .processes
                .iter()
                .find(|process| process.pid == pid)
                .cloned()
            else {
                return;
            };
            state.selected_pid = Some(pid);
            state.selected_identity = Some(ProcessIdentity::from_info(&process));
            state.modules.clear();
            state.module_sort = None;
            drop(state);
            refresh_ui(&context, &weak);
            let _ = module_tx.send(ModuleRequest::Load(pid));
        });
    }

    {
        let context = context.clone();
        let control_tx = control_tx.clone();
        ui.on_target_toggle_requested(move |pid| {
            let pid = pid.max(0) as u32;
            let state = context.lock();
            let current = state
                .targets
                .state(pid)
                .cloned()
                .unwrap_or(TargetState::NotInjected);
            drop(state);
            let command = match current {
                TargetState::Initializing => None,
                TargetState::Enabled => Some(ControlCommand::Disable(pid)),
                _ => Some(ControlCommand::Enable(pid)),
            };
            if let Some(command) = command {
                let _ = control_tx.send(command);
            }
        });
    }

    {
        let control_tx = control_tx.clone();
        ui.on_target_retry_requested(move |pid| {
            let _ = control_tx.send(ControlCommand::Enable(pid.max(0) as u32));
        });
    }

    {
        let context = context.clone();
        let weak = weak.clone();
        ui.on_module_sort_requested(move || {
            {
                let mut state = context.lock();
                state.module_sort = match state.module_sort {
                    None | Some(ModuleSort::Descending) => Some(ModuleSort::Ascending),
                    Some(ModuleSort::Ascending) => Some(ModuleSort::Descending),
                };
            }
            refresh_ui(&context, &weak);
        });
    }

    {
        let weak = weak.clone();
        ui.on_minimize_requested(move || {
            if let Some(ui) = weak.upgrade() {
                ui.window().set_minimized(true);
            }
        });
    }

    {
        let weak = weak.clone();
        ui.on_maximize_requested(move || {
            if let Some(ui) = weak.upgrade() {
                let maximized = ui.window().is_maximized();
                ui.window().set_maximized(!maximized);
            }
        });
    }

    ui.on_close_window_requested(move || {
        let _ = slint::quit_event_loop();
    });

    {
        let weak = weak.clone();
        ui.on_open_github_requested(move || {
            if let Err(error) = open_in_browser(GITHUB_URL) {
                if let Some(ui) = weak.upgrade() {
                    ui.set_error_message(error.into());
                }
            }
        });
    }
}

fn apply_speed(context: &AppContext, weak: &Weak<AppWindow>, speed: f64) {
    let speed = clamp_speed(speed);
    context.lock().speed = speed;
    if let Some(ui) = weak.upgrade() {
        apply_speed_ui(&ui, speed);
    }
}

fn apply_speed_ui(ui: &AppWindow, speed: f64) {
    let text = if speed < 0.01 {
        format!("{speed:.3}×")
    } else if speed >= 100.0 {
        format!("{speed:.0}×")
    } else {
        format!("{speed:.2}×")
    };
    let (status, color) = if speed < 0.99 {
        ("减速", Color::from_rgb_u8(208, 169, 96))
    } else if speed > 1.01 {
        ("加速", Color::from_rgb_u8(214, 103, 92))
    } else {
        ("原速", Color::from_rgb_u8(201, 169, 110))
    };
    ui.set_speed_text(text.into());
    ui.set_speed_status(status.into());
    ui.set_speed_color(color);
    ui.set_slider_value(to_slider(speed) as f32);
}

fn refresh_ui(context: &AppContext, weak: &Weak<AppWindow>) {
    if let Some(ui) = weak.upgrade() {
        render_ui(&ui, context);
    }
}

fn schedule_refresh(context: Arc<AppContext>, weak: Weak<AppWindow>) {
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(ui) = weak.upgrade() {
            render_ui(&ui, &context);
        }
    });
}

fn render_ui(ui: &AppWindow, context: &AppContext) {
    let state = context.lock();
    ui.set_loading_processes(state.loading);
    ui.set_asura_active(state.filter.asura_only);
    ui.set_only_32_bit(state.filter.only_32_bit);
    ui.set_error_message(state.error_message.clone().unwrap_or_default().into());

    let filtered = filter_processes(&state.processes, &state.filter);
    let rows = filtered
        .iter()
        .map(|process| process_row(process, &state))
        .collect::<Vec<_>>();
    ui.set_processes(ModelRc::new(VecModel::from(rows)));
    ui.set_process_count_text(format!("{} / {}", filtered.len(), state.processes.len()).into());

    let selected = state.selected_pid.and_then(|selected_pid| {
        state
            .processes
            .iter()
            .find(|process| process.pid == selected_pid)
    });
    if let Some(process) = selected {
        ui.set_has_selection(true);
        ui.set_selected_pid(process.pid as i32);
        ui.set_detail_icon(
            state
                .icons
                .get(&process.pid)
                .and_then(|icon| icon.as_ref())
                .map(process_icon_to_image)
                .unwrap_or_else(empty_icon),
        );
        ui.set_detail_name(process.name.clone().into());
        ui.set_detail_pid(process.pid as i32);
        ui.set_detail_arch(if process.arch.is_empty() {
            "unknown".into()
        } else {
            process.arch.clone().into()
        });
        ui.set_detail_memory(format_memory(process.memory_kb).into());
        ui.set_detail_path(
            process
                .exe_path
                .clone()
                .unwrap_or_else(|| "—".into())
                .into(),
        );
        if process.admin {
            ui.set_detail_admin_text("管理员".into());
            ui.set_detail_admin_color(Color::from_rgb_u8(224, 143, 131));
        } else {
            ui.set_detail_admin_text("普通用户".into());
            ui.set_detail_admin_color(Color::from_rgb_u8(168, 152, 122));
        }

        let target = state.targets.state(process.pid);
        let (state_text, state_color) = detail_state(target);
        ui.set_detail_state_text(state_text.into());
        ui.set_detail_state_color(state_color);
        let injected = match target {
            Some(TargetState::Initializing) => "正在注入",
            Some(TargetState::Enabled | TargetState::Disabled) => "是",
            Some(TargetState::NotInjected | TargetState::Failed(_)) | None => "否",
        };
        ui.set_detail_injected_text(injected.into());
        let error = match target {
            Some(TargetState::Failed(error)) => error.clone(),
            _ => String::new(),
        };
        ui.set_detail_error(error.into());

        let mut modules = state.modules.clone();
        if let Some(sort) = state.module_sort {
            sort_modules(&mut modules, sort);
        }
        let module_rows = modules.iter().map(module_row).collect::<Vec<_>>();
        ui.set_modules_count_text(format!("{} 个模块", modules.len()).into());
        ui.set_module_sort_label(
            match state.module_sort {
                None => "模块名称 —",
                Some(ModuleSort::Ascending) => "模块名称 ▲",
                Some(ModuleSort::Descending) => "模块名称 ▼",
            }
            .into(),
        );
        ui.set_module_rows(ModelRc::new(VecModel::from(module_rows)));
    } else {
        ui.set_has_selection(false);
        ui.set_selected_pid(-1);
        ui.set_detail_icon(empty_icon());
        ui.set_detail_name("".into());
        ui.set_detail_pid(0);
        ui.set_detail_arch("".into());
        ui.set_detail_memory("—".into());
        ui.set_detail_path("—".into());
        ui.set_detail_admin_text("否".into());
        ui.set_detail_admin_color(Color::from_rgb_u8(168, 152, 122));
        ui.set_detail_state_text("未注入".into());
        ui.set_detail_state_color(Color::from_rgb_u8(168, 152, 122));
        ui.set_detail_injected_text("否".into());
        ui.set_detail_error("".into());
        ui.set_modules_count_text("0 个模块".into());
        ui.set_module_sort_label("模块名称 —".into());
        ui.set_module_rows(ModelRc::new(VecModel::from(Vec::<ModuleRow>::new())));
    }
}

fn process_row(process: &ProcessInfo, state: &SharedState) -> ProcessRow {
    let target = state.targets.state(process.pid);
    let (state_name, status_text, status_color, checked, can_retry) = match target {
        None | Some(TargetState::NotInjected) => (
            "not-injected",
            "未注入",
            Color::from_rgb_u8(120, 108, 92),
            false,
            false,
        ),
        Some(TargetState::Initializing) => (
            "initializing",
            "初始化…",
            Color::from_rgb_u8(208, 169, 96),
            false,
            false,
        ),
        Some(TargetState::Enabled) => (
            "enabled",
            "已启用",
            Color::from_rgb_u8(201, 169, 110),
            true,
            false,
        ),
        Some(TargetState::Disabled) => (
            "disabled",
            "已禁用",
            Color::from_rgb_u8(168, 152, 122),
            false,
            false,
        ),
        Some(TargetState::Failed(_)) => (
            "failed",
            "失败 · 重试",
            Color::from_rgb_u8(224, 143, 131),
            false,
            true,
        ),
    };
    let is_x86 = process.arch == "x86";
    ProcessRow {
        pid: process.pid as i32,
        name: process.name.clone().into(),
        window_title: process.window_title.clone().unwrap_or_default().into(),
        arch: process.arch.clone().into(),
        icon: state
            .icons
            .get(&process.pid)
            .and_then(|icon| icon.as_ref())
            .map(process_icon_to_image)
            .unwrap_or_else(empty_icon),
        state: state_name.into(),
        status_text: status_text.into(),
        status_color,
        checked: is_x86 && checked,
        can_toggle: is_x86 && !matches!(target, Some(TargetState::Initializing)),
        can_retry: is_x86 && can_retry,
    }
}

fn detail_state(state: Option<&TargetState>) -> (&'static str, Color) {
    match state {
        None | Some(TargetState::NotInjected) => ("未注入", Color::from_rgb_u8(168, 152, 122)),
        Some(TargetState::Initializing) => ("正在初始化", Color::from_rgb_u8(208, 169, 96)),
        Some(TargetState::Enabled) => ("加速已启用", Color::from_rgb_u8(201, 169, 110)),
        Some(TargetState::Disabled) => ("加速已禁用", Color::from_rgb_u8(168, 152, 122)),
        Some(TargetState::Failed(_)) => ("注入失败", Color::from_rgb_u8(224, 143, 131)),
    }
}

fn module_row(module: &ModuleInfo) -> ModuleRow {
    ModuleRow {
        name: module.name.clone().into(),
        path: module.path.clone().into(),
        base: format!("0x{:08X}", module.base_address).into(),
        size: format_size(module.size as u64).into(),
    }
}

fn process_icon_to_image(icon: &ProcessIcon) -> Image {
    let buffer =
        SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(&icon.rgba, icon.width, icon.height);
    Image::from_rgba8(buffer)
}

fn empty_icon() -> Image {
    Image::from_rgba8(SharedPixelBuffer::<Rgba8Pixel>::new(1, 1))
}

fn format_memory(kb: u64) -> String {
    if kb == 0 {
        "—".into()
    } else if kb >= 1024 * 1024 {
        format!("{:.1} GB", kb as f64 / (1024.0 * 1024.0))
    } else if kb >= 1024 {
        format!("{:.1} MB", kb as f64 / 1024.0)
    } else {
        format!("{kb} KB")
    }
}

fn format_size(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else if bytes >= 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{bytes} B")
    }
}

fn spawn_stats_worker(weak: Weak<AppWindow>, stop: Arc<AtomicBool>) -> JoinHandle<()> {
    thread::spawn(move || {
        while !stop.load(Ordering::Relaxed) {
            let stats = get_system_stats();
            let cpu_text = format!("CPU {:.0}%", stats.cpu_pct);
            let ram_text = format!("RAM {:.0}%", stats.memory_pct);
            let gpu_text = stats
                .gpu
                .as_ref()
                .map(|gpu| {
                    let pct = if gpu.total_mb > 0 {
                        gpu.used_mb as f64 * 100.0 / gpu.total_mb as f64
                    } else {
                        0.0
                    };
                    format!("GPU {pct:.0}%")
                })
                .unwrap_or_else(|| "GPU —".into());
            let os_version = stats.os_version;
            let weak = weak.clone();
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(ui) = weak.upgrade() {
                    ui.set_os_version(os_version.into());
                    ui.set_cpu_text(cpu_text.into());
                    ui.set_ram_text(ram_text.into());
                    ui.set_gpu_text(gpu_text.into());
                }
            });
            wait_or_stop(&stop, Duration::from_secs(5));
        }
    })
}

fn spawn_process_worker(
    context: Arc<AppContext>,
    weak: Weak<AppWindow>,
    stop: Arc<AtomicBool>,
) -> JoinHandle<()> {
    thread::spawn(move || {
        while !stop.load(Ordering::Relaxed) {
            let processes = enumerate_processes_full();
            let identities = processes
                .iter()
                .map(ProcessIdentity::from_info)
                .collect::<Vec<_>>();
            let live_pids = processes
                .iter()
                .map(|process| process.pid)
                .collect::<HashSet<_>>();
            {
                let mut state = context.lock();
                state.loading = false;
                state.processes = processes.clone();
                state.targets.reconcile(&identities);
                state.icons.retain(|pid, _| live_pids.contains(pid));
                state.icon_sources.retain(|pid, _| live_pids.contains(pid));
                for process in &processes {
                    if let Some(old_path) = state.icon_sources.get(&process.pid) {
                        if process
                            .exe_path
                            .as_ref()
                            .map(|path| !path.eq_ignore_ascii_case(old_path))
                            .unwrap_or(false)
                        {
                            state.icons.remove(&process.pid);
                            state.icon_sources.remove(&process.pid);
                        }
                    }
                }
                let selected_live = state
                    .selected_pid
                    .and_then(|pid| {
                        let selected = state.selected_identity.as_ref()?;
                        let live = processes
                            .iter()
                            .find(|process| process.pid == pid)
                            .map(ProcessIdentity::from_info)?;
                        Some(selected.matches(&live))
                    })
                    .unwrap_or(false);
                if !selected_live {
                    state.selected_pid = None;
                    state.selected_identity = None;
                    state.modules.clear();
                    state.module_sort = None;
                }
            }
            schedule_refresh(context.clone(), weak.clone());

            let pending_icons = processes
                .iter()
                .filter(|process| {
                    !context.lock().icons.contains_key(&process.pid) && process.exe_path.is_some()
                })
                .map(|process| (process.pid, process.exe_path.clone().unwrap_or_default()))
                .collect::<Vec<_>>();
            let mut icons_changed = false;
            for (pid, exe_path) in pending_icons {
                let icon = get_process_icon_rgba(pid);
                let mut state = context.lock();
                let still_same = state
                    .processes
                    .iter()
                    .find(|process| process.pid == pid)
                    .and_then(|process| process.exe_path.as_deref())
                    .map(|current| current.eq_ignore_ascii_case(&exe_path))
                    .unwrap_or(false);
                if still_same {
                    state.icons.insert(pid, icon);
                    state.icon_sources.insert(pid, exe_path);
                    icons_changed = true;
                }
            }
            if icons_changed {
                schedule_refresh(context.clone(), weak.clone());
            }
            wait_or_stop(&stop, Duration::from_secs(3));
        }
    })
}

fn spawn_control_worker(
    context: Arc<AppContext>,
    weak: Weak<AppWindow>,
    receiver: Receiver<ControlCommand>,
    stop: Arc<AtomicBool>,
) -> JoinHandle<()> {
    thread::spawn(move || {
        let mut last_poll = Instant::now();
        while !stop.load(Ordering::Relaxed) {
            match receiver.recv_timeout(Duration::from_millis(200)) {
                Ok(ControlCommand::SetSpeed(speed)) => {
                    match context.controller.set_speed(speed) {
                        Ok(()) => context.lock().error_message = None,
                        Err(error) => {
                            context.lock().error_message =
                                Some(format!("设置倍速 {speed:.3}× 失败：{error}"));
                        }
                    }
                    schedule_refresh(context.clone(), weak.clone());
                }
                Ok(ControlCommand::Enable(pid)) => {
                    handle_enable(&context, &weak, pid);
                }
                Ok(ControlCommand::Disable(pid)) => {
                    handle_disable(&context, &weak, pid);
                }
                Ok(ControlCommand::Shutdown) => break,
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }

            if last_poll.elapsed() >= Duration::from_secs(1) {
                poll_targets(&context, &weak);
                last_poll = Instant::now();
            }
        }
    })
}

fn handle_enable(context: &Arc<AppContext>, weak: &Weak<AppWindow>, pid: u32) {
    let process = {
        let state = context.lock();
        state
            .processes
            .iter()
            .find(|process| process.pid == pid)
            .cloned()
    };
    let Some(process) = process else {
        return;
    };
    if process.arch != "x86" {
        context.lock().error_message = Some("仅支持 32 位进程".into());
        schedule_refresh(context.clone(), weak.clone());
        return;
    }

    let mut identity = ProcessIdentity::from_info(&process);
    identity.start_time = process_start_time(pid);
    {
        let mut state = context.lock();
        state
            .targets
            .track(identity.clone(), TargetState::Initializing);
        state.error_message = None;
    }
    schedule_refresh(context.clone(), weak.clone());

    let result: Result<(), InjectError> = match context.controller.inject(pid) {
        Ok(_) => {
            if identity_still_current(context, &identity) {
                context.controller.enable(pid)
            } else {
                remove_stale_target(context, pid, &identity, weak);
                return;
            }
        }
        Err(error) => Err(error),
    };
    let current = identity_still_current(context, &identity);
    let final_state = match result {
        Ok(()) if current => context
            .controller
            .status(pid)
            .unwrap_or(TargetState::Enabled),
        Ok(()) => TargetState::NotInjected,
        Err(error) => TargetState::Failed(error.to_string()),
    };
    {
        let mut state = context.lock();
        if current && final_state != TargetState::NotInjected {
            state.targets.converge(pid, &identity, final_state.clone());
        } else {
            state.targets.remove(pid);
        }
        state.error_message = match &final_state {
            TargetState::Failed(error) => Some(format!("注入 PID {pid} 失败：{error}")),
            _ => None,
        };
    }
    schedule_refresh(context.clone(), weak.clone());
}

fn handle_disable(context: &Arc<AppContext>, weak: &Weak<AppWindow>, pid: u32) {
    let identity = context.lock().targets.identity(pid).cloned();
    let Some(identity) = identity else {
        return;
    };
    if !identity_still_current(context, &identity) {
        remove_stale_target(context, pid, &identity, weak);
        return;
    }
    {
        let mut state = context.lock();
        state
            .targets
            .track(identity.clone(), TargetState::Initializing);
        state.error_message = None;
    }
    schedule_refresh(context.clone(), weak.clone());

    let result = context.controller.disable(pid);
    let current = identity_still_current(context, &identity);
    let final_state = match result {
        Ok(()) if current => context
            .controller
            .status(pid)
            .unwrap_or(TargetState::Disabled),
        Ok(()) => TargetState::NotInjected,
        Err(error) => TargetState::Failed(error.to_string()),
    };
    {
        let mut state = context.lock();
        if current && final_state != TargetState::NotInjected {
            state.targets.converge(pid, &identity, final_state.clone());
        } else {
            state.targets.remove(pid);
        }
        state.error_message = match &final_state {
            TargetState::Failed(error) => Some(format!("禁用 PID {pid} 失败：{error}")),
            _ => None,
        };
    }
    schedule_refresh(context.clone(), weak.clone());
}

fn poll_targets(context: &Arc<AppContext>, weak: &Weak<AppWindow>) {
    let active = {
        let state = context.lock();
        state
            .targets
            .entries()
            .into_iter()
            .filter(|target| matches!(target.state, TargetState::Enabled | TargetState::Disabled))
            .collect::<Vec<_>>()
    };
    let mut changed = false;
    for target in active {
        let pid = target.identity.pid;
        if !identity_still_current(context, &target.identity) {
            context.lock().targets.remove(pid);
            changed = true;
            continue;
        }
        let before = context.lock().targets.state(pid).cloned();
        let observed = context
            .controller
            .status(pid)
            .unwrap_or_else(|error| TargetState::Failed(error.to_string()));
        let mut state = context.lock();
        state.targets.converge(pid, &target.identity, observed);
        let after = state.targets.state(pid).cloned();
        if before != after {
            changed = true;
        }
    }
    if changed {
        schedule_refresh(context.clone(), weak.clone());
    }
}

fn remove_stale_target(
    context: &Arc<AppContext>,
    pid: u32,
    identity: &ProcessIdentity,
    weak: &Weak<AppWindow>,
) {
    if context.lock().targets.identity(pid) == Some(identity) {
        context.lock().targets.remove(pid);
        schedule_refresh(context.clone(), weak.clone());
    }
}

fn identity_still_current(context: &AppContext, identity: &ProcessIdentity) -> bool {
    let current_start = process_start_time(identity.pid);
    if let Some(expected) = identity.start_time {
        return current_start == Some(expected);
    }
    if current_start.is_none() {
        return false;
    }
    let state = context.lock();
    state
        .processes
        .iter()
        .find(|process| process.pid == identity.pid)
        .map(ProcessIdentity::from_info)
        .map(|live| identity.matches(&live))
        .unwrap_or(false)
}

fn spawn_module_worker(
    context: Arc<AppContext>,
    weak: Weak<AppWindow>,
    receiver: Receiver<ModuleRequest>,
    stop: Arc<AtomicBool>,
) -> JoinHandle<()> {
    thread::spawn(move || {
        while !stop.load(Ordering::Relaxed) {
            let mut pid = match receiver.recv() {
                Ok(ModuleRequest::Load(pid)) => pid,
                Ok(ModuleRequest::Shutdown) => break,
                Err(_) => break,
            };
            let mut shutdown = false;
            while let Ok(next) = receiver.try_recv() {
                match next {
                    ModuleRequest::Load(next_pid) => pid = next_pid,
                    ModuleRequest::Shutdown => {
                        shutdown = true;
                        break;
                    }
                }
            }
            if shutdown {
                break;
            }

            let selected = {
                let state = context.lock();
                if state.selected_pid != Some(pid) {
                    continue;
                }
                state.selected_identity.clone()
            };
            let Some(mut identity) = selected else {
                continue;
            };
            if !identity_still_current(&context, &identity) {
                continue;
            }
            identity.start_time = process_start_time(pid);
            let modules = enumerate_modules(pid);
            if !identity_still_current(&context, &identity) {
                continue;
            }
            let mut state = context.lock();
            if state.selected_pid == Some(pid)
                && state
                    .selected_identity
                    .as_ref()
                    .map(|current| current.matches(&identity))
                    .unwrap_or(false)
            {
                state.selected_identity = Some(identity);
                state.modules = modules;
                drop(state);
                schedule_refresh(context.clone(), weak.clone());
            }
        }
    })
}

fn wait_or_stop(stop: &AtomicBool, duration: Duration) {
    let deadline = Instant::now() + duration;
    while !stop.load(Ordering::Relaxed) {
        let now = Instant::now();
        if now >= deadline {
            break;
        }
        thread::sleep((deadline - now).min(Duration::from_millis(100)));
    }
}

fn open_in_browser(url: &str) -> Result<(), String> {
    let wide: Vec<u16> = url.encode_utf16().chain(std::iter::once(0)).collect();
    let result = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            windows::core::PCWSTR(wide.as_ptr()),
            None,
            None,
            SW_SHOWNORMAL,
        )
    };
    if result.0 as isize <= 32 {
        Err(format!(
            "无法打开默认浏览器（ShellExecuteW 返回 {}）",
            result.0 as isize
        ))
    } else {
        Ok(())
    }
}
