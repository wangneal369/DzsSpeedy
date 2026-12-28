use dzs_core::{ModuleInfo, ProcessInfo, TargetState};

pub const SPEED_MIN: f64 = 0.001;
pub const SPEED_MAX: f64 = 1000.0;
pub const SPEED_STEP: f64 = 0.5;
pub const SPEED_PRESETS: [f64; 5] = [1.0, 2.0, 5.0, 10.0, 100.0];

pub fn to_speed(slider: i32) -> f64 {
    let value = slider.clamp(-999, 999);
    let speed = if value <= 0 {
        1.0 + value as f64 * 0.001
    } else {
        1.0 + value as f64
    };
    clamp_speed(speed)
}

pub fn to_slider(speed: f64) -> i32 {
    let speed = clamp_speed(speed);
    let value = if speed <= 1.0 {
        ((speed - 1.0) / 0.001).round() as i32
    } else {
        (speed - 1.0).round() as i32
    };
    value.clamp(-999, 999)
}

pub fn clamp_speed(speed: f64) -> f64 {
    if !speed.is_finite() {
        return 1.0;
    }
    let rounded = (speed.clamp(SPEED_MIN, SPEED_MAX) * 1000.0).round() / 1000.0;
    rounded.clamp(SPEED_MIN, SPEED_MAX)
}

pub fn nudge_speed(speed: f64, delta: f64) -> f64 {
    clamp_speed(clamp_speed(speed) + delta)
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProcessFilter {
    pub query: String,
    pub asura_only: bool,
    pub only_32_bit: bool,
}

pub fn filter_processes<'a>(
    processes: &'a [ProcessInfo],
    filter: &ProcessFilter,
) -> Vec<&'a ProcessInfo> {
    let query = filter.query.trim().to_lowercase();
    processes
        .iter()
        .filter(|process| {
            let name = process.name.to_lowercase();
            let title = process
                .window_title
                .as_deref()
                .unwrap_or_default()
                .to_lowercase();
            let query_matches = query.is_empty()
                || name.contains(&query)
                || process.pid.to_string().contains(&query)
                || title.contains(&query);
            let asura_matches =
                !filter.asura_only || name.contains("asura") || title.contains("asura");
            let architecture_matches = !filter.only_32_bit || process.arch == "x86";
            query_matches && asura_matches && architecture_matches
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProcessIdentity {
    pub pid: u32,
    pub start_time: Option<u64>,
    pub name: String,
    pub exe_path: Option<String>,
}

impl ProcessIdentity {
    pub fn from_info(process: &ProcessInfo) -> Self {
        Self {
            pid: process.pid,
            start_time: None,
            name: process.name.clone(),
            exe_path: process.exe_path.clone(),
        }
    }

    pub fn matches(&self, live: &Self) -> bool {
        same_process(self, live)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrackedTarget {
    pub identity: ProcessIdentity,
    pub state: TargetState,
}

#[derive(Default)]
pub struct TargetTracker {
    targets: std::collections::BTreeMap<u32, TrackedTarget>,
}

impl TargetTracker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn track(&mut self, identity: ProcessIdentity, state: TargetState) {
        let pid = identity.pid;
        self.targets.insert(pid, TrackedTarget { identity, state });
    }

    pub fn state(&self, pid: u32) -> Option<&TargetState> {
        self.targets.get(&pid).map(|target| &target.state)
    }

    pub fn identity(&self, pid: u32) -> Option<&ProcessIdentity> {
        self.targets.get(&pid).map(|target| &target.identity)
    }

    pub fn remove(&mut self, pid: u32) -> Option<TrackedTarget> {
        self.targets.remove(&pid)
    }

    pub fn entries(&self) -> Vec<TrackedTarget> {
        self.targets.values().cloned().collect()
    }

    pub fn converge(&mut self, pid: u32, live: &ProcessIdentity, state: TargetState) -> bool {
        let Some(target) = self.targets.get(&pid) else {
            return false;
        };
        if !same_process(&target.identity, live) || state == TargetState::NotInjected {
            self.targets.remove(&pid);
            return false;
        }
        if let Some(target) = self.targets.get_mut(&pid) {
            target.state = state;
            true
        } else {
            false
        }
    }

    pub fn reconcile(&mut self, live: &[ProcessIdentity]) -> Vec<u32> {
        let live_by_pid: std::collections::HashMap<u32, &ProcessIdentity> = live
            .iter()
            .map(|identity| (identity.pid, identity))
            .collect();
        let stale: Vec<u32> = self
            .targets
            .iter()
            .filter(|(pid, target)| {
                live_by_pid
                    .get(pid)
                    .map(|identity| !same_process(&target.identity, identity))
                    .unwrap_or(true)
            })
            .map(|(pid, _)| *pid)
            .collect();
        for pid in &stale {
            self.targets.remove(pid);
        }
        stale
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModuleSort {
    Ascending,
    Descending,
}

pub fn sort_modules(modules: &mut [ModuleInfo], sort: ModuleSort) {
    modules.sort_by(|left, right| {
        let ordering = left
            .name
            .to_lowercase()
            .cmp(&right.name.to_lowercase())
            .then_with(|| left.path.to_lowercase().cmp(&right.path.to_lowercase()))
            .then_with(|| left.base_address.cmp(&right.base_address))
            .then_with(|| left.size.cmp(&right.size));
        match sort {
            ModuleSort::Ascending => ordering,
            ModuleSort::Descending => ordering.reverse(),
        }
    });
}

fn same_process(tracked: &ProcessIdentity, live: &ProcessIdentity) -> bool {
    if tracked.pid != live.pid || !tracked.name.eq_ignore_ascii_case(&live.name) {
        return false;
    }
    if let (Some(tracked_start), Some(live_start)) = (tracked.start_time, live.start_time) {
        if tracked_start != live_start {
            return false;
        }
    }
    if let (Some(tracked_path), Some(live_path)) = (&tracked.exe_path, &live.exe_path) {
        if !tracked_path.eq_ignore_ascii_case(live_path) {
            return false;
        }
    }
    true
}
