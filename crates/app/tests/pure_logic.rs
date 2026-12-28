use dzs_app::model::{
    clamp_speed, filter_processes, nudge_speed, sort_modules, to_slider, to_speed, ModuleSort,
    ProcessFilter, ProcessIdentity, TargetTracker,
};
use dzs_core::{ModuleInfo, ProcessInfo, TargetState};

fn process(pid: u32, name: &str, arch: &str, title: Option<&str>) -> ProcessInfo {
    ProcessInfo {
        pid,
        name: name.into(),
        arch: arch.into(),
        window_title: title.map(str::to_owned),
        memory_kb: 0,
        exe_path: Some(format!(r"C:\games\{name}")),
        admin: false,
    }
}

fn identity(pid: u32, start_time: Option<u64>, name: &str) -> ProcessIdentity {
    ProcessIdentity {
        pid,
        start_time,
        name: name.into(),
        exe_path: Some(format!(r"C:\games\{name}")),
    }
}

fn module(name: &str) -> ModuleInfo {
    ModuleInfo {
        name: name.into(),
        path: format!(r"C:\windows\system32\{name}"),
        base_address: 0,
        size: 1,
    }
}

#[test]
fn slider_maps_nonlinear_range_around_one() {
    assert_eq!(to_speed(-999), 0.001);
    assert_eq!(to_speed(-500), 0.5);
    assert_eq!(to_speed(0), 1.0);
    assert_eq!(to_speed(1), 2.0);
    assert_eq!(to_speed(999), 1000.0);
}

#[test]
fn slider_inverse_round_trips_all_regions() {
    assert_eq!(to_slider(0.001), -999);
    assert_eq!(to_slider(0.5), -500);
    assert_eq!(to_slider(1.0), 0);
    assert_eq!(to_slider(2.0), 1);
    assert_eq!(to_slider(1000.0), 999);
}

#[test]
fn speed_is_clamped_and_rounded_to_three_decimals() {
    assert_eq!(clamp_speed(0.0), 0.001);
    assert_eq!(clamp_speed(0.0014), 0.001);
    assert_eq!(clamp_speed(1.23456), 1.235);
    assert_eq!(clamp_speed(5000.0), 1000.0);
    assert_eq!(clamp_speed(f64::NAN), 1.0);
}

#[test]
fn speed_nudge_uses_clamped_step() {
    assert_eq!(nudge_speed(1.0, 0.5), 1.5);
    assert_eq!(nudge_speed(1.0, -0.5), 0.5);
    assert_eq!(nudge_speed(0.001, -0.5), 0.001);
    assert_eq!(nudge_speed(1000.0, 0.5), 1000.0);
}

#[test]
fn process_search_matches_name_pid_and_window_title() {
    let processes = vec![
        process(4200, "Asura.exe", "x86", Some("斗战神")),
        process(81, "notepad.exe", "x64", Some("notes.txt")),
    ];

    let by_name = filter_processes(
        &processes,
        &ProcessFilter {
            query: " asura ".into(),
            ..Default::default()
        },
    );
    assert_eq!(
        by_name.iter().map(|item| item.pid).collect::<Vec<_>>(),
        [4200]
    );

    let by_pid = filter_processes(
        &processes,
        &ProcessFilter {
            query: "420".into(),
            ..Default::default()
        },
    );
    assert_eq!(
        by_pid.iter().map(|item| item.pid).collect::<Vec<_>>(),
        [4200]
    );

    let by_title = filter_processes(
        &processes,
        &ProcessFilter {
            query: "斗战神".into(),
            ..Default::default()
        },
    );
    assert_eq!(
        by_title.iter().map(|item| item.pid).collect::<Vec<_>>(),
        [4200]
    );
}

#[test]
fn asura_chip_and_32_bit_toggle_compose_with_search() {
    let processes = vec![
        process(1, "Asura.exe", "x86", Some("斗战神")),
        process(2, "AsuraHelper.exe", "x64", Some("Asura helper")),
        process(3, "landie.exe", "x86", Some("蓝蝶")),
    ];

    let filter = ProcessFilter {
        query: "asura".into(),
        asura_only: true,
        only_32_bit: true,
    };
    let filtered = filter_processes(&processes, &filter);
    assert_eq!(
        filtered.iter().map(|item| item.pid).collect::<Vec<_>>(),
        [1]
    );
}

#[test]
fn target_state_converges_for_same_process_identity() {
    let mut tracker = TargetTracker::new();
    let live = identity(42, Some(100), "Asura.exe");
    tracker.track(live.clone(), TargetState::Initializing);

    assert!(tracker.converge(42, &live, TargetState::Enabled));
    assert_eq!(tracker.state(42), Some(&TargetState::Enabled));

    assert!(!tracker.converge(42, &live, TargetState::NotInjected));
    assert_eq!(tracker.state(42), None);
}

#[test]
fn target_is_removed_when_pid_exits_or_is_reused() {
    let mut tracker = TargetTracker::new();
    let original = identity(42, Some(100), "Asura.exe");
    let reused = identity(42, Some(200), "Asura.exe");
    tracker.track(original.clone(), TargetState::Enabled);

    assert!(!tracker.converge(42, &reused, TargetState::Disabled));
    assert_eq!(tracker.state(42), None);

    tracker.track(original.clone(), TargetState::Enabled);
    let removed = tracker.reconcile(&[identity(42, None, "Asura.exe")]);
    assert!(removed.is_empty());
    assert_eq!(tracker.state(42), Some(&TargetState::Enabled));

    let removed = tracker.reconcile(&[]);
    assert_eq!(removed, [42]);
    assert_eq!(tracker.state(42), None);
}

#[test]
fn module_sort_is_case_insensitive_in_both_directions() {
    let mut modules = vec![
        module("ntdll.dll"),
        module("Asura.exe"),
        module("KERNEL32.dll"),
    ];
    sort_modules(&mut modules, ModuleSort::Ascending);
    assert_eq!(
        modules
            .iter()
            .map(|item| item.name.as_str())
            .collect::<Vec<_>>(),
        ["Asura.exe", "KERNEL32.dll", "ntdll.dll"]
    );

    sort_modules(&mut modules, ModuleSort::Descending);
    assert_eq!(
        modules
            .iter()
            .map(|item| item.name.as_str())
            .collect::<Vec<_>>(),
        ["ntdll.dll", "KERNEL32.dll", "Asura.exe"]
    );
}
