use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::io::Cursor;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use dzs_app::autostart;
use dzs_app::i18n::{translate, translate_format, Language};
use dzs_app::model::{
    clamp_speed, filter_processes, nudge_speed, sort_modules, to_slider, to_speed, ModuleSort,
    ProcessFilter, ProcessIdentity, TargetTracker,
};
use dzs_app::settings::{default_settings_path, load_settings_report, save_settings, SettingsState};
use dzs_app::shortcut::{parse_shortcut, shortcut_from_key_press};
use dzs_core::{
    enumerate_modules, enumerate_processes_fast, enumerate_processes_full, get_process_icon_rgba, get_system_stats,
    process_start_time, Controller, InjectError, ModuleInfo, ProcessIcon, ProcessInfo, TargetState,
};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use muda::{Menu, MenuEvent, MenuId, MenuItem};
use slint::{
    Color, ComponentHandle, Image, ModelRc, Rgba8Pixel, SharedPixelBuffer, VecModel, Weak,
};
use slint::winit_030::{winit, WinitWindowAccessor};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use windows::core::w;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

use crate::{AppText, AppWindow, ModuleRow, ProcessRow};

const GITHUB_URL: &str = "https://github.com/wangneal369/DzsSpeedy";
const APP_ICON_PNG: &[u8] = include_bytes!("../../../assets/icons/icon.png");
const TRAY_SHOW_ID: &str = "dzs-show";
const TRAY_QUIT_ID: &str = "dzs-quit";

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
    settings: SettingsState,
    notice_message: Option<String>,
    notice_is_error: bool,
}

struct AppContext {
    controller: Option<Arc<Controller>>,
    state: Mutex<SharedState>,
    settings_path: PathBuf,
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HotkeyAction {
    Increase,
    Decrease,
    Reset,
    Gear1,
    Gear2,
    Gear3,
    Gear4,
    Gear5,
}

impl HotkeyAction {
    const ALL: [Self; 8] = [
        Self::Increase,
        Self::Decrease,
        Self::Reset,
        Self::Gear1,
        Self::Gear2,
        Self::Gear3,
        Self::Gear4,
        Self::Gear5,
    ];

    fn from_index(index: i32) -> Option<Self> {
        Self::ALL.get(usize::try_from(index).ok()?).copied()
    }

    fn shortcut(self, settings: &SettingsState) -> &str {
        match self {
            Self::Increase => &settings.increase_speed_shortcut,
            Self::Decrease => &settings.decrease_speed_shortcut,
            Self::Reset => &settings.reset_speed_shortcut,
            Self::Gear1 => &settings.gear1_shortcut,
            Self::Gear2 => &settings.gear2_shortcut,
            Self::Gear3 => &settings.gear3_shortcut,
            Self::Gear4 => &settings.gear4_shortcut,
            Self::Gear5 => &settings.gear5_shortcut,
        }
    }

    fn set_shortcut(self, settings: &mut SettingsState, shortcut: String) {
        match self {
            Self::Increase => settings.increase_speed_shortcut = shortcut,
            Self::Decrease => settings.decrease_speed_shortcut = shortcut,
            Self::Reset => settings.reset_speed_shortcut = shortcut,
            Self::Gear1 => settings.gear1_shortcut = shortcut,
            Self::Gear2 => settings.gear2_shortcut = shortcut,
            Self::Gear3 => settings.gear3_shortcut = shortcut,
            Self::Gear4 => settings.gear4_shortcut = shortcut,
            Self::Gear5 => settings.gear5_shortcut = shortcut,
        }
    }
}

struct HotkeyRuntime {
    manager: GlobalHotKeyManager,
    mappings: Arc<Mutex<HashMap<u32, HotkeyAction>>>,
}

struct TrayUi {
    icon: TrayIcon,
    show_item: MenuItem,
    quit_item: MenuItem,
}

pub fn run() -> Result<(), String> {
    let settings_path = default_settings_path();
    let (loaded_settings, settings_load_warning) = load_settings_report(&settings_path);
    let mut settings = loaded_settings.clone();
    let initial_language = Language::parse(&settings.language);
    let mut startup_notices = Vec::new();
    if let Some(warning) = settings_load_warning {
        startup_notices.push(warning);
    }

    match autostart::is_enabled() {
        Ok(actual) => {
            if settings.auto_start != actual {
                settings.auto_start = actual;
                if let Err(error) = save_settings(&settings_path, &settings) {
                    startup_notices.push(translate_format(
                        initial_language,
                        "settings.saveFailed",
                        &[("error", &error.to_string())],
                    ));
                }
            }
        }
        Err(error) => startup_notices.push(translate_format(
            initial_language,
            "settings.autoStartFailed",
            &[("error", &error)],
        )),
    }

    let initial_speed = clamp_speed(settings.speed);
    let controller = match Controller::from_default_dll() {
        Ok(controller) => Some(Arc::new(controller)),
        Err(error) => {
            startup_notices.push(
                translate_format(
                    initial_language,
                    "errors.setSpeed",
                    &[
                        ("speed", &format!("{initial_speed:.3}")),
                        ("error", &error.to_string()),
                    ],
                ),
            );
            None
        }
    };
    let initial_error_message = match &controller {
        Some(controller) => controller.set_speed(initial_speed).err().map(|error| {
            translate_format(
                initial_language,
                "errors.setSpeed",
                &[
                    ("speed", &format!("{initial_speed:.3}")),
                    ("error", &error.to_string()),
                ],
            )
        }),
        None => startup_notices.first().cloned(),
    };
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
            error_message: initial_error_message,
            settings,
            notice_message: startup_notices.first().cloned(),
            notice_is_error: !startup_notices.is_empty(),
        }),
        settings_path,
    });

    let ui = AppWindow::new().map_err(|error| error.to_string())?;
    let weak = ui.as_weak();
    let stop = Arc::new(AtomicBool::new(false));
    let (control_tx, control_rx) = mpsc::channel();
    let (module_tx, module_rx) = mpsc::channel();

    let hotkey_runtime = build_hotkeys(&context, &mut startup_notices);
    let tray_ui = build_tray(&context, &mut startup_notices);

    {
        let mut state = context.lock();
        state.notice_message = startup_notices.first().cloned();
        state.notice_is_error = !startup_notices.is_empty();
    }

    install_callbacks(
        &ui,
        &context,
        &weak,
        &control_tx,
        &module_tx,
        hotkey_runtime.clone(),
        tray_ui.clone(),
    );
    install_close_handlers(&ui, &context, &weak, tray_ui.clone());

    apply_locale_ui(&ui, &context, &tray_ui);
    render_ui(&ui, &context);

    let event_timer = install_event_timer(
        context.clone(),
        weak.clone(),
        control_tx.clone(),
        module_tx.clone(),
        stop.clone(),
        hotkey_runtime.clone(),
        tray_ui.clone(),
    );

    let workers = vec![
        spawn_stats_worker(weak.clone(), stop.clone()),
        spawn_process_worker(context.clone(), weak.clone(), stop.clone()),
        spawn_control_worker(context.clone(), weak.clone(), control_rx, stop.clone()),
        spawn_module_worker(context.clone(), weak.clone(), module_rx, stop.clone()),
    ];

    ui.show().map_err(|error| error.to_string())?;
    let run_result = slint::run_event_loop_until_quit().map_err(|error| error.to_string());
    event_timer.stop();

    stop.store(true, Ordering::Relaxed);
    let _ = control_tx.send(ControlCommand::Shutdown);
    let _ = module_tx.send(ModuleRequest::Shutdown);
    let mut iter = workers.into_iter();
    let stats = iter.next();
    let process = iter.next();
    let control = iter.next();
    let module = iter.next();
    for worker in [control, module, stats, process].into_iter().flatten() {
        let _ = worker.join();
    }
    if let Some(controller) = &context.controller {
        controller.shutdown();
    }

    run_result
}

fn install_callbacks(
    ui: &AppWindow,
    context: &Arc<AppContext>,
    weak: &Weak<AppWindow>,
    control_tx: &Sender<ControlCommand>,
    module_tx: &Sender<ModuleRequest>,
    hotkey_runtime: Option<Rc<HotkeyRuntime>>,
    tray_ui: Rc<RefCell<Option<TrayUi>>>,
) {
    {
        let context = context.clone();
        let weak = weak.clone();
        ui.on_page_changed(move |page| {
            if let Some(ui) = weak.upgrade() {
                ui.set_current_page(page);
                if page == 1 {
                    sync_autostart(&context, &weak);
                    render_ui(&ui, &context);
                }
            }
        });
    }

    {
        let context = context.clone();
        let weak = weak.clone();
        let control_tx = control_tx.clone();
        ui.on_speed_slider_changed(move |slider| {
            let speed = to_speed(slider);
            change_speed(&context, &weak, &control_tx, speed);
        });
    }

    {
        let context = context.clone();
        let weak = weak.clone();
        let control_tx = control_tx.clone();
        ui.on_speed_step_requested(move |direction| {
            let speed = {
                let state = context.lock();
                let step = if direction >= 0 {
                    state.settings.increase_speed_step
                } else {
                    state.settings.decrease_speed_step
                };
                nudge_speed(state.speed, direction as f64 * step)
            };
            change_speed(&context, &weak, &control_tx, speed);
        });
    }

    {
        let context = context.clone();
        let weak = weak.clone();
        let control_tx = control_tx.clone();
        ui.on_speed_reset_requested(move || {
            change_speed(&context, &weak, &control_tx, 1.0);
        });
    }

    {
        let context = context.clone();
        let weak = weak.clone();
        let control_tx = control_tx.clone();
        ui.on_preset_requested(move |index| {
            let speed = {
                let state = context.lock();
                gear_speed(&state.settings, index.max(0) as usize)
            };
            change_speed(&context, &weak, &control_tx, speed);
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

    {
        let weak = weak.clone();
        ui.on_resize_border_requested(move |direction| {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            if ui.window().is_maximized() {
                return;
            }
            let resize_direction = match direction.as_str() {
                "n" => winit::window::ResizeDirection::North,
                "s" => winit::window::ResizeDirection::South,
                "e" => winit::window::ResizeDirection::East,
                "w" => winit::window::ResizeDirection::West,
                "ne" => winit::window::ResizeDirection::NorthEast,
                "nw" => winit::window::ResizeDirection::NorthWest,
                "se" => winit::window::ResizeDirection::SouthEast,
                "sw" => winit::window::ResizeDirection::SouthWest,
                _ => return,
            };
            ui.window().with_winit_window(|window| {
                if !window.is_maximized() {
                    let _ = window.drag_resize_window(resize_direction);
                }
            });
        });
    }

    {
        let context = context.clone();
        let weak = weak.clone();
        let tray_ui = tray_ui.clone();
        ui.on_close_window_requested(move || {
            if let Some(ui) = weak.upgrade() {
                hide_to_tray(&ui, &context, &tray_ui);
            }
        });
    }

    {
        let context = context.clone();
        let weak = weak.clone();
        ui.on_open_github_requested(move || {
            if let Err(error) = open_in_browser(GITHUB_URL) {
                let language = current_language(&context);
                notify(
                    &context,
                    &weak,
                    translate_format(language, "errors.openUrl", &[("error", &error)]),
                    true,
                );
            }
        });
    }

    {
        let context = context.clone();
        let weak = weak.clone();
        let hotkey_runtime = hotkey_runtime.clone();
        ui.on_shortcut_captured(move |index, text, control, shift, alt, meta| {
            let Some(action) = HotkeyAction::from_index(index) else {
                return false;
            };
            match shortcut_from_key_press(&text, control, shift, alt, meta) {
                Ok(Some(shortcut)) => {
                    update_shortcut(&context, &weak, hotkey_runtime.as_deref(), action, shortcut);
                    true
                }
                Ok(None) => false,
                Err(_) => {
                    let language = current_language(&context);
                    notify(
                        &context,
                        &weak,
                        translate(language, "settings.registerInvalid").to_owned(),
                        true,
                    );
                    false
                }
            }
        });
    }

    {
        let context = context.clone();
        let weak = weak.clone();
        let hotkey_runtime_cleared = hotkey_runtime.clone();
        ui.on_shortcut_cleared(move |index| {
            let Some(action) = HotkeyAction::from_index(index) else {
                return;
            };
            update_shortcut(
                &context,
                &weak,
                hotkey_runtime_cleared.as_deref(),
                action,
                String::new(),
            );
        });
    }

    {
        let context = context.clone();
        let weak = weak.clone();
        ui.on_speed_step_adjusted(move |which, increase| {
            let delta = if increase { 0.1 } else { -0.1 };
            let changed = {
                let mut state = context.lock();
                let field = if which == 0 {
                    &mut state.settings.increase_speed_step
                } else {
                    &mut state.settings.decrease_speed_step
                };
                let next = (*field + delta).clamp(0.05, 100.0);
                let next = (next * 1000.0).round() / 1000.0;
                if (*field - next).abs() < f64::EPSILON {
                    false
                } else {
                    *field = next;
                    true
                }
            };
            if changed && save_settings_or_notify(&context, &weak) {
                refresh_ui(&context, &weak);
            }
        });
    }

    {
        let context = context.clone();
        let weak = weak.clone();
        ui.on_gear_speed_adjusted(move |gear, increase| {
            let changed = {
                let mut state = context.lock();
                let Ok(index) = usize::try_from(gear) else {
                    return;
                };
                let Some(field) = gear_speed_mut(&mut state.settings, index) else {
                    return;
                };
                let current = *field;
                let delta = if current >= 100.0 {
                    10.0
                } else if current >= 10.0 {
                    1.0
                } else if current >= 2.0 {
                    0.5
                } else {
                    0.1
                };
                let next = clamp_speed(current + if increase { delta } else { -delta });
                let next = (next * 1000.0).round() / 1000.0;
                if (current - next).abs() < f64::EPSILON {
                    false
                } else {
                    *field = next;
                    true
                }
            };
            if changed && save_settings_or_notify(&context, &weak) {
                refresh_ui(&context, &weak);
            }
        });
    }

    {
        let context = context.clone();
        let weak = weak.clone();
        ui.on_auto_start_toggled(move || {
            let desired = !context.lock().settings.auto_start;
            let language = current_language(&context);
            let result = std::env::current_exe()
                .map_err(|error| error.to_string())
                .and_then(|executable| autostart::set_enabled(desired, &executable));
            match result {
                Ok(()) => {
                    context.lock().settings.auto_start = desired;
                    if save_settings_or_notify(&context, &weak) {
                        refresh_ui(&context, &weak);
                    }
                }
                Err(error) => notify(
                    &context,
                    &weak,
                    translate_format(language, "settings.autoStartFailed", &[("error", &error)]),
                    true,
                ),
            }
        });
    }

    {
        let context = context.clone();
        let weak = weak.clone();
        ui.on_always_on_top_toggled(move || {
            let enabled = {
                let mut state = context.lock();
                state.settings.always_on_top = !state.settings.always_on_top;
                state.settings.always_on_top
            };
            if let Some(ui) = weak.upgrade() {
                ui.set_settings_always_on_top(enabled);
            }
            save_settings_or_notify(&context, &weak);
        });
    }

    {
        let context = context.clone();
        let weak = weak.clone();
        let tray_ui = tray_ui.clone();
        ui.on_language_selected(move |index| {
            let language = Language::from_index(index);
            context.lock().settings.language = language.code().into();
            if save_settings_or_notify(&context, &weak) {
                if let Some(ui) = weak.upgrade() {
                    apply_locale_ui(&ui, &context, &tray_ui);
                    render_ui(&ui, &context);
                }
            }
        });
    }
}

fn current_language(context: &AppContext) -> Language {
    Language::parse(&context.lock().settings.language)
}

fn build_hotkeys(
    context: &Arc<AppContext>,
    startup_notices: &mut Vec<String>,
) -> Option<Rc<HotkeyRuntime>> {
    let manager = match GlobalHotKeyManager::new() {
        Ok(manager) => manager,
        Err(error) => {
            startup_notices.push(translate_format(
                current_language(context),
                "settings.hotkeyUnavailable",
                &[("error", &error.to_string())],
            ));
            return None;
        }
    };
    let mappings = Arc::new(Mutex::new(HashMap::new()));
    let runtime = Rc::new(HotkeyRuntime { manager, mappings });
    let (settings, language) = {
        let state = context.lock();
        (
            state.settings.clone(),
            Language::parse(&state.settings.language),
        )
    };

    for action in HotkeyAction::ALL {
        let shortcut = action.shortcut(&settings).to_owned();
        if shortcut.is_empty() {
            continue;
        }
        let parsed = match parse_shortcut(&shortcut) {
            Ok(Some(parsed)) => parsed,
            Ok(None) => continue,
            Err(_) => {
                startup_notices.push(translate(language, "settings.registerInvalid").to_owned());
                continue;
            }
        };
        let hotkey = parsed.hotkey();
        let duplicate = runtime
            .mappings
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .contains_key(&hotkey.id());
        if duplicate {
            startup_notices.push(translate_format(
                language,
                "settings.registerConflict",
                &[("shortcut", &shortcut)],
            ));
            continue;
        }
        match runtime.manager.register(hotkey) {
            Ok(()) => {
                runtime
                    .mappings
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .insert(hotkey.id(), action);
            }
            Err(_) => {
                startup_notices.push(translate_format(
                    language,
                    "settings.registerConflict",
                    &[("shortcut", &shortcut)],
                ));
            }
        }
    }
    Some(runtime)
}

fn build_tray(
    context: &Arc<AppContext>,
    startup_notices: &mut Vec<String>,
) -> Rc<RefCell<Option<TrayUi>>> {
    let tray_ui = Rc::new(RefCell::new(None));
    let language = current_language(context);
    let result = (|| -> Result<TrayUi, String> {
        let icon = decode_app_icon()?;
        let show_item = MenuItem::with_id(
            MenuId::new(TRAY_SHOW_ID),
            translate(language, "tray.hide"),
            true,
            None,
        );
        let quit_item = MenuItem::with_id(
            MenuId::new(TRAY_QUIT_ID),
            translate(language, "tray.quit"),
            true,
            None,
        );
        let menu =
            Menu::with_items(&[&show_item, &quit_item]).map_err(|error| error.to_string())?;
        let icon = TrayIconBuilder::new()
            .with_icon(icon)
            .with_tooltip(translate(language, "app.title"))
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .with_menu_on_right_click(true)
            .build()
            .map_err(|error| error.to_string())?;
        Ok(TrayUi {
            icon,
            show_item,
            quit_item,
        })
    })();

    match result {
        Ok(tray) => {
            *tray_ui.borrow_mut() = Some(tray);
            refresh_tray_labels(&tray_ui, language, true);
        }
        Err(error) => startup_notices.push(translate_format(
            language,
            "settings.trayUnavailable",
            &[("error", &error)],
        )),
    }
    tray_ui
}

fn decode_app_icon() -> Result<Icon, String> {
    let decoder = png::Decoder::new(Cursor::new(APP_ICON_PNG));
    let mut reader = decoder.read_info().map_err(|error| error.to_string())?;
    let mut buffer = vec![
        0;
        reader
            .output_buffer_size()
            .ok_or_else(|| "application icon dimensions are invalid".to_owned())?
    ];
    let info = reader
        .next_frame(&mut buffer)
        .map_err(|error| error.to_string())?;
    if info.color_type != png::ColorType::Rgba || info.bit_depth != png::BitDepth::Eight {
        return Err("application icon must be 8-bit RGBA".into());
    }
    buffer.truncate(info.buffer_size());
    Icon::from_rgba(buffer, info.width, info.height).map_err(|error| error.to_string())
}

fn refresh_tray_labels(
    tray_ui: &Rc<RefCell<Option<TrayUi>>>,
    language: Language,
    window_visible: bool,
) {
    if let Some(tray) = tray_ui.borrow().as_ref() {
        let toggle_key = if window_visible {
            "tray.hide"
        } else {
            "tray.show"
        };
        tray.show_item.set_text(translate(language, toggle_key));
        tray.quit_item.set_text(translate(language, "tray.quit"));
        let _ = tray
            .icon
            .set_tooltip(Some(translate(language, "app.title")));
    }
}

fn install_close_handlers(
    ui: &AppWindow,
    context: &Arc<AppContext>,
    weak: &Weak<AppWindow>,
    tray_ui: Rc<RefCell<Option<TrayUi>>>,
) {
    let weak = weak.clone();
    let context = context.clone();
    ui.window().on_close_requested(move || {
        if let Some(ui) = weak.upgrade() {
            hide_to_tray(&ui, &context, &tray_ui);
        }
        slint::CloseRequestResponse::KeepWindowShown
    });
}

fn hide_to_tray(ui: &AppWindow, context: &Arc<AppContext>, tray_ui: &Rc<RefCell<Option<TrayUi>>>) {
    let _ = ui.window().hide();
    refresh_tray_labels(tray_ui, current_language(context), false);
}

fn toggle_window(ui: &AppWindow, context: &Arc<AppContext>, tray_ui: &Rc<RefCell<Option<TrayUi>>>) {
    let visible = ui.window().is_visible();
    if visible {
        hide_to_tray(ui, context, tray_ui);
    } else {
        let _ = ui.window().show();
        ui.window().set_minimized(false);
        ui.window()
            .with_winit_window(|window| window.focus_window());
        refresh_tray_labels(tray_ui, current_language(context), true);
    }
}

fn install_event_timer(
    context: Arc<AppContext>,
    weak: Weak<AppWindow>,
    control_tx: Sender<ControlCommand>,
    module_tx: Sender<ModuleRequest>,
    stop: Arc<AtomicBool>,
    hotkey_runtime: Option<Rc<HotkeyRuntime>>,
    tray_ui: Rc<RefCell<Option<TrayUi>>>,
) -> slint::Timer {
    let timer = slint::Timer::default();
    timer.start(
        slint::TimerMode::Repeated,
        Duration::from_millis(40),
        move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };

            while let Ok(event) = GlobalHotKeyEvent::receiver().try_recv() {
                if event.state() != HotKeyState::Pressed {
                    continue;
                }
                let action = hotkey_runtime.as_ref().and_then(|runtime| {
                    runtime
                        .mappings
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner())
                        .get(&event.id())
                        .copied()
                });
                if let Some(action) = action {
                    trigger_hotkey_action(&context, &ui, &control_tx, action);
                }
            }

            while let Ok(event) = TrayIconEvent::receiver().try_recv() {
                if matches!(
                    event,
                    TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    }
                ) {
                    toggle_window(&ui, &context, &tray_ui);
                }
            }

            while let Ok(event) = MenuEvent::receiver().try_recv() {
                match event.id().0.as_str() {
                    TRAY_SHOW_ID => toggle_window(&ui, &context, &tray_ui),
                    TRAY_QUIT_ID => {
                        stop.store(true, Ordering::SeqCst);
                        let _ = control_tx.send(ControlCommand::Shutdown);
                        let _ = module_tx.send(ModuleRequest::Shutdown);
                        let _ = slint::quit_event_loop();
                        break;
                    }
                    _ => {}
                }
            }
        },
    );
    timer
}

fn trigger_hotkey_action(
    context: &Arc<AppContext>,
    ui: &AppWindow,
    control_tx: &Sender<ControlCommand>,
    action: HotkeyAction,
) {
    let speed = {
        let state = context.lock();
        match action {
            HotkeyAction::Increase => nudge_speed(state.speed, state.settings.increase_speed_step),
            HotkeyAction::Decrease => nudge_speed(state.speed, -state.settings.decrease_speed_step),
            HotkeyAction::Reset => 1.0,
            HotkeyAction::Gear1 => state.settings.gear1_speed,
            HotkeyAction::Gear2 => state.settings.gear2_speed,
            HotkeyAction::Gear3 => state.settings.gear3_speed,
            HotkeyAction::Gear4 => state.settings.gear4_speed,
            HotkeyAction::Gear5 => state.settings.gear5_speed,
        }
    };
    let weak = ui.as_weak();
    change_speed(context, &weak, control_tx, speed);
}

fn update_shortcut(
    context: &Arc<AppContext>,
    weak: &Weak<AppWindow>,
    runtime: Option<&HotkeyRuntime>,
    action: HotkeyAction,
    new_shortcut: String,
) {
    let language = current_language(context);
    let old_shortcut = action.shortcut(&context.lock().settings).to_owned();
    if old_shortcut == new_shortcut {
        return;
    }
    let Some(runtime) = runtime else {
        notify(
            context,
            weak,
            translate_format(
                language,
                "settings.hotkeyUnavailable",
                &[("error", "global hotkey manager is unavailable")],
            ),
            true,
        );
        return;
    };

    if new_shortcut.is_empty() {
        if let Ok(Some(old)) = parse_shortcut(&old_shortcut) {
            let old_hotkey = old.hotkey();
            let _ = runtime.manager.unregister(old_hotkey);
            let mut mappings = runtime
                .mappings
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if mappings.get(&old_hotkey.id()) == Some(&action) {
                mappings.remove(&old_hotkey.id());
            }
        }
        action.set_shortcut(&mut context.lock().settings, String::new());
        if save_settings_or_notify(context, weak) {
            refresh_ui(context, weak);
            let label = translate(language, "shortcut.notSet");
            notify(
                context,
                weak,
                translate_format(language, "settings.registerSuccess", &[("shortcut", label)]),
                false,
            );
        }
        return;
    }

    let parsed = match parse_shortcut(&new_shortcut) {
        Ok(Some(parsed)) => parsed,
        Ok(None) => return,
        Err(_) => {
            notify(
                context,
                weak,
                translate(language, "settings.registerInvalid").to_owned(),
                true,
            );
            return;
        }
    };
    let new_hotkey = parsed.hotkey();
    let new_shortcut = parsed.normalized;
    if new_shortcut == old_shortcut {
        return;
    }
    let new_id = new_hotkey.id();
    {
        let mappings = runtime
            .mappings
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if mappings
            .get(&new_id)
            .is_some_and(|registered| *registered != action)
        {
            drop(mappings);
            notify(
                context,
                weak,
                translate_format(
                    language,
                    "settings.registerConflict",
                    &[("shortcut", &new_shortcut)],
                ),
                true,
            );
            return;
        }
    }

    let old_hotkey = parse_shortcut(&old_shortcut)
        .ok()
        .flatten()
        .map(|parsed| parsed.hotkey());
    if let Some(old_hotkey) = old_hotkey {
        if old_hotkey.id() != new_id {
            let _ = runtime.manager.unregister(old_hotkey);
        }
    }

    match runtime.manager.register(new_hotkey) {
        Ok(()) => {
            let mut mappings = runtime
                .mappings
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if let Some(old_hotkey) = old_hotkey {
                if old_hotkey.id() != new_id && mappings.get(&old_hotkey.id()) == Some(&action) {
                    mappings.remove(&old_hotkey.id());
                }
            }
            mappings.insert(new_id, action);
            drop(mappings);
            action.set_shortcut(&mut context.lock().settings, new_shortcut.clone());
            if save_settings_or_notify(context, weak) {
                refresh_ui(context, weak);
                notify(
                    context,
                    weak,
                    translate_format(
                        language,
                        "settings.registerSuccess",
                        &[("shortcut", &new_shortcut)],
                    ),
                    false,
                );
            }
        }
        Err(_) => {
            if let Some(old_hotkey) = old_hotkey {
                if runtime.manager.register(old_hotkey).is_err() {
                    let mut mappings = runtime
                        .mappings
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    if mappings.get(&old_hotkey.id()) == Some(&action) {
                        mappings.remove(&old_hotkey.id());
                    }
                }
            }
            notify(
                context,
                weak,
                translate_format(
                    language,
                    "settings.registerConflict",
                    &[("shortcut", &new_shortcut)],
                ),
                true,
            );
        }
    }
}

fn sync_autostart(context: &Arc<AppContext>, weak: &Weak<AppWindow>) {
    let language = current_language(context);
    match autostart::is_enabled() {
        Ok(actual) => {
            let changed = {
                let mut state = context.lock();
                if state.settings.auto_start == actual {
                    false
                } else {
                    state.settings.auto_start = actual;
                    true
                }
            };
            if changed {
                let _ = save_settings_or_notify(context, weak);
            }
        }
        Err(error) => notify(
            context,
            weak,
            translate_format(language, "settings.autoStartFailed", &[("error", &error)]),
            true,
        ),
    }
}

fn change_speed(
    context: &Arc<AppContext>,
    weak: &Weak<AppWindow>,
    control_tx: &Sender<ControlCommand>,
    speed: f64,
) {
    let speed = clamp_speed(speed);
    let (changed, settings) = {
        let mut state = context.lock();
        let changed = (state.speed - speed).abs() > f64::EPSILON
            || (state.settings.speed - speed).abs() > f64::EPSILON;
        state.speed = speed;
        state.settings.speed = speed;
        (changed, state.settings.clone())
    };
    if changed {
        if let Err(error) = save_settings(&context.settings_path, &settings) {
            notify(
                context,
                weak,
                translate_format(
                    Language::parse(&settings.language),
                    "settings.saveFailed",
                    &[("error", &error.to_string())],
                ),
                true,
            );
        }
    }
    let _ = control_tx.send(ControlCommand::SetSpeed(speed));
    if let Some(ui) = weak.upgrade() {
        apply_speed_ui(&ui, speed, Language::parse(&settings.language));
    }
}

fn apply_speed_ui(ui: &AppWindow, speed: f64, language: Language) {
    let text = if speed < 0.01 {
        format!("{speed:.3}")
    } else if speed >= 100.0 {
        format!("{speed:.0}")
    } else {
        format!("{speed:.2}")
    };
    let (status, color) = if speed < 0.99 {
        (
            translate(language, "speed.slow"),
            Color::from_rgb_u8(208, 169, 96),
        )
    } else if speed > 1.01 {
        (
            translate(language, "speed.fast"),
            Color::from_rgb_u8(214, 103, 92),
        )
    } else {
        (
            translate(language, "speed.normal"),
            Color::from_rgb_u8(201, 169, 110),
        )
    };
    ui.set_speed_text(text.into());
    ui.set_speed_status(status.into());
    ui.set_speed_color(color);
    ui.set_speed_value(speed as f32);
    ui.set_slider_value(to_slider(speed) as f32);
}

fn notify(context: &Arc<AppContext>, weak: &Weak<AppWindow>, message: String, is_error: bool) {
    {
        let mut state = context.lock();
        state.notice_message = Some(message);
        state.notice_is_error = is_error;
    }
    refresh_ui(context, weak);
}

fn save_settings_or_notify(context: &Arc<AppContext>, weak: &Weak<AppWindow>) -> bool {
    let settings = context.lock().settings.clone();
    match save_settings(&context.settings_path, &settings) {
        Ok(()) => true,
        Err(error) => {
            notify(
                context,
                weak,
                translate_format(
                    Language::parse(&settings.language),
                    "settings.saveFailed",
                    &[("error", &error.to_string())],
                ),
                true,
            );
            false
        }
    }
}

fn apply_locale_ui(
    ui: &AppWindow,
    context: &Arc<AppContext>,
    tray_ui: &Rc<RefCell<Option<TrayUi>>>,
) {
    let language = current_language(context);
    let (settings, speed, loading) = {
        let state = context.lock();
        (state.settings.clone(), state.speed, state.loading)
    };
    ui.set_text(build_app_text(language, &settings));
    apply_speed_ui(ui, speed, language);
    refresh_tray_labels(tray_ui, language, ui.window().is_visible() || loading);
}

fn build_app_text(language: Language, settings: &SettingsState) -> AppText {
    AppText {
        app_title: translate(language, "app.title").into(),
        app_direct32: translate(language, "app.direct32").into(),
        titlebar_cpu: translate(language, "titleBar.cpu").into(),
        titlebar_ram: translate(language, "titleBar.ram").into(),
        tab_speed: translate(language, "app.tabs.speed").into(),
        tab_settings: translate(language, "app.tabs.settings").into(),
        tab_about: translate(language, "app.tabs.about").into(),
        system_detecting: translate(language, "system.detecting").into(),
        speed_step_down: format!("− {}", format_editable_number(settings.decrease_speed_step))
            .into(),
        speed_step_up: format!("+ {}", format_editable_number(settings.increase_speed_step)).into(),
        speed_reset_button: format!("{} 1.0×", translate(language, "speed.reset")).into(),
        speed_title: translate(language, "speed.title").into(),
        speed_reset_label: translate(language, "speed.reset").into(),
        speed_gears: translate(language, "speed.gears").into(),
        gear1_label: format!("G1 {}", format_multiplier(settings.gear1_speed)).into(),
        gear2_label: format!("G2 {}", format_multiplier(settings.gear2_speed)).into(),
        gear3_label: format!("G3 {}", format_multiplier(settings.gear3_speed)).into(),
        gear4_label: format!("G4 {}", format_multiplier(settings.gear4_speed)).into(),
        gear5_label: format!("G5 {}", format_multiplier(settings.gear5_speed)).into(),
        process_title: translate(language, "process.title").into(),
        process_search: translate(language, "process.search").into(),
        process_asura: translate(language, "process.asura").into(),
        process_only32: translate(language, "process.only32").into(),
        process_unsupported64: translate(language, "process.unsupported64").into(),
        process_col_pid: translate(language, "process.pid").into(),
        process_col_name: translate(language, "process.name").into(),
        process_col_arch: translate(language, "process.arch").into(),
        process_col_enable: translate(language, "process.enable").into(),
        process_loading: translate(language, "process.loading").into(),
        process_no_results: translate(language, "process.noResults").into(),
        detail_no_selection: translate(language, "process.detail.noSelection").into(),
        detail_title: translate(language, "process.detail.title").into(),
        detail_arch_label: translate(language, "process.detail.arch").into(),
        detail_last_error: translate(language, "process.detail.lastError").into(),
        detail_memory: translate(language, "process.detail.memory").into(),
        detail_exe_path: translate(language, "process.detail.exePath").into(),
        detail_admin: translate(language, "process.detail.admin").into(),
        detail_speed_status: translate(language, "process.detail.speedStatus").into(),
        detail_injected: translate(language, "process.detail.injected").into(),
        detail_last_error_prefix: translate(language, "process.lastErrorPrefix").into(),
        detail_modules: translate(language, "process.detail.modules").into(),
        detail_module_path: translate(language, "process.detail.modulePath").into(),
        detail_module_base: translate(language, "process.detail.moduleBase").into(),
        detail_module_size: translate(language, "process.detail.moduleSize").into(),
        settings_title: translate(language, "settings.title").into(),
        settings_subtitle: translate(language, "settings.subtitle").into(),
        settings_speed_shortcuts: translate(language, "settings.speedShortcuts").into(),
        settings_shortcut: translate(language, "settings.shortcut").into(),
        settings_step: translate(language, "settings.step").into(),
        settings_increase: translate(language, "settings.increase").into(),
        settings_decrease: translate(language, "settings.decrease").into(),
        settings_reset: translate(language, "settings.reset").into(),
        settings_gears: translate(language, "settings.gears").into(),
        settings_gear: translate(language, "settings.gear").into(),
        settings_multiplier: translate(language, "settings.multiplier").into(),
        settings_general: translate(language, "settings.general").into(),
        settings_auto_start: translate(language, "settings.autoStart").into(),
        settings_always_on_top: translate(language, "settings.alwaysOnTop").into(),
        settings_language: translate(language, "settings.language").into(),
        settings_capture: translate(language, "settings.capture").into(),
        settings_clear: translate(language, "settings.clear").into(),
        shortcut_not_set: translate(language, "shortcut.notSet").into(),
        shortcut_press: translate(language, "shortcut.press").into(),
        about_title: translate(language, "about.title").into(),
        about_description: translate(language, "about.description").into(),
        about_author: translate(language, "about.author").into(),
        about_license: translate(language, "about.license").into(),
        about_version: translate(language, "about.version").into(),
        about_system: translate(language, "about.system").into(),
    }
}

fn format_editable_number(value: f64) -> String {
    let rounded = (value * 1000.0).round() / 1000.0;
    format!("{rounded}")
}

fn format_multiplier(speed: f64) -> String {
    if speed >= 100.0 {
        format!("{speed:.0}")
    } else if (speed.fract()).abs() < 1e-9 {
        format!("{speed:.1}")
    } else {
        format!("{speed:.2}")
    }
}

fn format_gear_mult(speed: f64) -> String {
    if speed >= 10.0 {
        format!("{speed:.0}×")
    } else {
        format!("{speed:.1}×")
    }
}

fn gear_speed(settings: &SettingsState, index: usize) -> f64 {
    match index {
        0 => settings.gear1_speed,
        1 => settings.gear2_speed,
        2 => settings.gear3_speed,
        3 => settings.gear4_speed,
        4 => settings.gear5_speed,
        _ => 1.0,
    }
}

fn gear_speed_mut(settings: &mut SettingsState, index: usize) -> Option<&mut f64> {
    match index {
        0 => Some(&mut settings.gear1_speed),
        1 => Some(&mut settings.gear2_speed),
        2 => Some(&mut settings.gear3_speed),
        3 => Some(&mut settings.gear4_speed),
        4 => Some(&mut settings.gear5_speed),
        _ => None,
    }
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
    ui.set_app_version(format!("v{}", env!("CARGO_PKG_VERSION")).into());
    let state = context.lock();
    let language = Language::parse(&state.settings.language);
    ui.set_loading_processes(state.loading);
    ui.set_asura_active(state.filter.asura_only);
    ui.set_only_32_bit(state.filter.only_32_bit);
    ui.set_error_message(state.error_message.clone().unwrap_or_default().into());
    ui.set_notice_message(state.notice_message.clone().unwrap_or_default().into());
    ui.set_notice_is_error(state.notice_is_error);
    render_settings_ui(ui, &state.settings, language);

    let filtered = filter_processes(&state.processes, &state.filter);
    let rows = filtered
        .iter()
        .map(|process| process_row(process, &state, language))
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
            "—".into()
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
            ui.set_detail_admin_text(translate(language, "process.detail.yes").into());
            ui.set_detail_admin_color(Color::from_rgb_u8(224, 143, 131));
        } else {
            ui.set_detail_admin_text(translate(language, "process.detail.no").into());
            ui.set_detail_admin_color(Color::from_rgb_u8(168, 152, 122));
        }
        ui.set_detail_is_admin(process.admin);

        let target = state.targets.state(process.pid);
        let (state_text, state_color) = detail_state(target, language);
        ui.set_detail_state_text(state_text.into());
        ui.set_detail_state_color(state_color);
        let injected = match target {
            Some(TargetState::Initializing) => {
                translate(language, "process.detail.statusInitializing")
            }
            Some(TargetState::Enabled | TargetState::Disabled) => {
                translate(language, "process.detail.statusInjected")
            }
            Some(TargetState::NotInjected | TargetState::Failed(_)) | None => {
                translate(language, "process.detail.no")
            }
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
        let count_text = modules.len().to_string();
        ui.set_modules_count_text(
            translate_format(
                language,
                "process.detail.modulesCount",
                &[("count", &count_text)],
            )
            .into(),
        );
        ui.set_module_sort_label(
            match state.module_sort {
                None => translate(language, "process.detail.moduleName").to_string(),
                Some(ModuleSort::Ascending) => {
                    format!("{} ▲", translate(language, "process.detail.moduleName"))
                }
                Some(ModuleSort::Descending) => {
                    format!("{} ▼", translate(language, "process.detail.moduleName"))
                }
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
        ui.set_detail_admin_text(translate(language, "process.detail.no").into());
        ui.set_detail_admin_color(Color::from_rgb_u8(168, 152, 122));
        ui.set_detail_is_admin(false);
        ui.set_detail_state_text(translate(language, "process.detail.statusNotInjected").into());
        ui.set_detail_state_color(Color::from_rgb_u8(168, 152, 122));
        ui.set_detail_injected_text(translate(language, "process.detail.no").into());
        ui.set_detail_error("".into());
        ui.set_modules_count_text(
            translate_format(language, "process.detail.modulesCount", &[("count", "0")]).into(),
        );
        ui.set_module_sort_label(
            translate(language, "process.detail.moduleName").to_string().into(),
        );
        ui.set_module_rows(ModelRc::new(VecModel::from(Vec::<ModuleRow>::new())));
    }
}

fn render_settings_ui(ui: &AppWindow, settings: &SettingsState, language: Language) {
    ui.set_increase_shortcut(settings.increase_speed_shortcut.clone().into());
    ui.set_decrease_shortcut(settings.decrease_speed_shortcut.clone().into());
    ui.set_reset_shortcut(settings.reset_speed_shortcut.clone().into());
    ui.set_gear1_shortcut(settings.gear1_shortcut.clone().into());
    ui.set_gear2_shortcut(settings.gear2_shortcut.clone().into());
    ui.set_gear3_shortcut(settings.gear3_shortcut.clone().into());
    ui.set_gear4_shortcut(settings.gear4_shortcut.clone().into());
    ui.set_gear5_shortcut(settings.gear5_shortcut.clone().into());
    ui.set_increase_step_text(format_editable_number(settings.increase_speed_step).into());
    ui.set_decrease_step_text(format_editable_number(settings.decrease_speed_step).into());
    ui.set_gear1_speed_text(format_multiplier(settings.gear1_speed).into());
    ui.set_gear2_speed_text(format_multiplier(settings.gear2_speed).into());
    ui.set_gear3_speed_text(format_multiplier(settings.gear3_speed).into());
    ui.set_gear4_speed_text(format_multiplier(settings.gear4_speed).into());
    ui.set_gear5_speed_text(format_multiplier(settings.gear5_speed).into());
    ui.set_gear1_mult(format_gear_mult(settings.gear1_speed).into());
    ui.set_gear2_mult(format_gear_mult(settings.gear2_speed).into());
    ui.set_gear3_mult(format_gear_mult(settings.gear3_speed).into());
    ui.set_gear4_mult(format_gear_mult(settings.gear4_speed).into());
    ui.set_gear5_mult(format_gear_mult(settings.gear5_speed).into());
    ui.set_gear1_value(settings.gear1_speed as f32);
    ui.set_gear2_value(settings.gear2_speed as f32);
    ui.set_gear3_value(settings.gear3_speed as f32);
    ui.set_gear4_value(settings.gear4_speed as f32);
    ui.set_gear5_value(settings.gear5_speed as f32);
    ui.set_settings_auto_start(settings.auto_start);
    ui.set_settings_always_on_top(settings.always_on_top);
    ui.set_language_index(Language::parse(&settings.language).index());
    ui.set_text(build_app_text(language, settings));
    set_shortcut_parts(ui);
}

fn set_shortcut_parts(ui: &AppWindow) {
    let parts = |value: slint::SharedString| -> ModelRc<slint::SharedString> {
        let list: Vec<slint::SharedString> = if value.is_empty() {
            Vec::new()
        } else {
            value
                .split('+')
                .map(|part| slint::SharedString::from(part.trim()))
                .collect()
        };
        ModelRc::new(VecModel::from(list))
    };
    ui.set_increase_shortcut_parts(parts(ui.get_increase_shortcut()));
    ui.set_decrease_shortcut_parts(parts(ui.get_decrease_shortcut()));
    ui.set_reset_shortcut_parts(parts(ui.get_reset_shortcut()));
    ui.set_gear1_shortcut_parts(parts(ui.get_gear1_shortcut()));
    ui.set_gear2_shortcut_parts(parts(ui.get_gear2_shortcut()));
    ui.set_gear3_shortcut_parts(parts(ui.get_gear3_shortcut()));
    ui.set_gear4_shortcut_parts(parts(ui.get_gear4_shortcut()));
    ui.set_gear5_shortcut_parts(parts(ui.get_gear5_shortcut()));
}

fn process_row(process: &ProcessInfo, state: &SharedState, language: Language) -> ProcessRow {
    let target = state.targets.state(process.pid);
    let (state_name, status_text, status_color, checked, can_retry) = match target {
        None | Some(TargetState::NotInjected) => (
            "not-injected",
            translate(language, "process.statusNotInjected"),
            Color::from_rgb_u8(120, 108, 92),
            false,
            false,
        ),
        Some(TargetState::Initializing) => (
            "initializing",
            translate(language, "process.statusInitializing"),
            Color::from_rgb_u8(208, 169, 96),
            false,
            false,
        ),
        Some(TargetState::Enabled) => (
            "enabled",
            translate(language, "process.statusEnabled"),
            Color::from_rgb_u8(201, 169, 110),
            true,
            false,
        ),
        Some(TargetState::Disabled) => (
            "disabled",
            translate(language, "process.statusDisabled"),
            Color::from_rgb_u8(168, 152, 122),
            false,
            false,
        ),
        Some(TargetState::Failed(_)) => (
            "failed",
            translate(language, "process.statusFailedRetry"),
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

fn detail_state(state: Option<&TargetState>, language: Language) -> (&'static str, Color) {
    match state {
        None | Some(TargetState::NotInjected) => (
            translate(language, "process.detail.statusNotInjected"),
            Color::from_rgb_u8(168, 152, 122),
        ),
        Some(TargetState::Initializing) => (
            translate(language, "process.detail.statusInitializing"),
            Color::from_rgb_u8(208, 169, 96),
        ),
        Some(TargetState::Enabled) => (
            translate(language, "process.detail.statusEnabled"),
            Color::from_rgb_u8(201, 169, 110),
        ),
        Some(TargetState::Disabled) => (
            translate(language, "process.detail.statusDisabled"),
            Color::from_rgb_u8(168, 152, 122),
        ),
        Some(TargetState::Failed(_)) => (
            translate(language, "process.detail.statusFailed"),
            Color::from_rgb_u8(224, 143, 131),
        ),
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
            let cpu_pct = stats.cpu_pct as f32;
            let ram_pct = stats.memory_pct as f32;
            let cpu_text = format!("{:.0}%", stats.cpu_pct);
            let ram_text = format!("{:.0}%", stats.memory_pct);
            let (gpu_pct, gpu_name, gpu_mem_text) = stats
                .gpu
                .as_ref()
                .map(|gpu| {
                    let pct = if gpu.total_mb > 0 {
                        (gpu.used_mb as f64 * 100.0 / gpu.total_mb as f64) as f32
                    } else {
                        0.0
                    };
                    (pct, gpu.name.clone(), format_gpu_mem(gpu.used_mb, gpu.total_mb))
                })
                .unwrap_or_else(|| (0.0, String::new(), String::new()));
            let os_version = stats.os_version;
            let weak = weak.clone();
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(ui) = weak.upgrade() {
                    ui.set_os_version(os_version.into());
                    ui.set_cpu_pct(cpu_pct);
                    ui.set_ram_pct(ram_pct);
                    ui.set_gpu_pct(gpu_pct);
                    ui.set_gpu_name(gpu_name.into());
                    ui.set_gpu_mem_text(gpu_mem_text.into());
                    ui.set_cpu_text(cpu_text.into());
                    ui.set_ram_text(ram_text.into());
                }
            });
            wait_or_stop(&stop, Duration::from_secs(5));
        }
    })
}

fn format_gpu_mem(used_mb: u64, total_mb: u64) -> String {
    fn fmt_mb(mb: u64) -> String {
        if mb >= 1024 {
            format!("{:.1} GB", mb as f64 / 1024.0)
        } else {
            format!("{mb} MB")
        }
    }
    format!("{} / {}", fmt_mb(used_mb), fmt_mb(total_mb))
}

fn spawn_process_worker(
    context: Arc<AppContext>,
    weak: Weak<AppWindow>,
    stop: Arc<AtomicBool>,
) -> JoinHandle<()> {
    thread::spawn(move || {
        let mut full_refresh_due = true;
        while !stop.load(Ordering::Relaxed) {
            let processes = if full_refresh_due {
                enumerate_processes_full()
            } else {
                enumerate_processes_fast()
            };
            full_refresh_due = !full_refresh_due;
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
        while !stop.load(Ordering::SeqCst) {
            match receiver.recv_timeout(Duration::from_millis(200)) {
                Ok(ControlCommand::SetSpeed(speed)) if !stop.load(Ordering::SeqCst) => {
                    let Some(controller) = &context.controller else {
                        continue;
                    };
                    match controller.set_speed(speed) {
                        Ok(()) => context.lock().error_message = None,
                        Err(error) => {
                            let language = current_language(&context);
                            let message = translate_format(
                                language,
                                "errors.setSpeed",
                                &[
                                    ("speed", &format!("{speed:.3}")),
                                    ("error", &error.to_string()),
                                ],
                            );
                            context.lock().error_message = Some(message);
                        }
                    }
                    schedule_refresh(context.clone(), weak.clone());
                }
                Ok(ControlCommand::Enable(pid)) if !stop.load(Ordering::SeqCst) => {
                    handle_enable(&context, &weak, pid);
                }
                Ok(ControlCommand::Disable(pid)) if !stop.load(Ordering::SeqCst) => {
                    handle_disable(&context, &weak, pid);
                }
                Ok(ControlCommand::Shutdown) => break,
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
                Ok(ControlCommand::SetSpeed(_)) | Ok(ControlCommand::Enable(_)) | Ok(ControlCommand::Disable(_)) => {}
            }

            if last_poll.elapsed() >= Duration::from_secs(1) && !stop.load(Ordering::SeqCst) {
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
        context.lock().error_message =
            Some(translate(current_language(context), "errors.only32").to_owned());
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

    let Some(controller) = &context.controller else {
        return;
    };
    let result: Result<(), InjectError> = match controller.inject(pid) {
        Ok(_) => {
            if identity_still_current(context, &identity) {
                controller.enable(pid)
            } else {
                remove_stale_target(context, pid, &identity, weak);
                return;
            }
        }
        Err(error) => Err(error),
    };
    let current = identity_still_current(context, &identity);
    let final_state = match result {
        Ok(()) if current => controller
            .status(pid)
            .unwrap_or_else(|error| TargetState::Failed(error.to_string())),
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
            TargetState::Failed(error) => {
                let pid_text = pid.to_string();
                Some(translate_format(
                    Language::parse(&state.settings.language),
                    "errors.injectPid",
                    &[("pid", &pid_text), ("error", error)],
                ))
            }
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

    let Some(controller) = &context.controller else {
        return;
    };
    let result = controller.disable(pid);
    let current = identity_still_current(context, &identity);
    let final_state = match result {
        Ok(()) if current => controller
            .status(pid)
            .unwrap_or_else(|error| TargetState::Failed(error.to_string())),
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
            TargetState::Failed(error) => {
                let pid_text = pid.to_string();
                Some(translate_format(
                    Language::parse(&state.settings.language),
                    "errors.disablePid",
                    &[("pid", &pid_text), ("error", error)],
                ))
            }
            _ => None,
        };
    }
    schedule_refresh(context.clone(), weak.clone());
}

fn poll_targets(context: &Arc<AppContext>, weak: &Weak<AppWindow>) {
    let Some(controller) = &context.controller else {
        return;
    };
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
        let observed = controller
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
        Err(format!("ShellExecuteW returned {}", result.0 as isize))
    } else {
        Ok(())
    }
}
