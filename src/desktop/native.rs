use crate::{
    config::{self, Binding, Config},
    ddc::{
        controller::{Display, DisplayController, DisplayId},
        vcp,
    },
    platform,
};
use global_hotkey::{hotkey::HotKey, GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use std::{
    collections::HashMap,
    str::FromStr,
    sync::{mpsc, Arc},
    time::{Duration, Instant},
};
use tao::{
    event::{Event, StartCause},
    event_loop::{ControlFlow, EventLoopBuilder},
};
use tray_icon::{
    menu::{Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem, Submenu},
    Icon, TrayIconBuilder,
};

#[cfg(windows)]
#[path = "autostart_windows.rs"]
mod autostart_windows;

#[cfg(windows)]
pub use autostart_windows::autostart;

#[cfg(target_os = "macos")]
pub fn autostart(action: &str) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let exe = exe.to_str().ok_or("executable path is not UTF-8")?;
    let launcher = auto_launch::AutoLaunchBuilder::new()
        .set_app_name("Shift Monitor")
        .set_app_path(exe)
        .set_args(&["--tray"])
        .set_macos_launch_mode(auto_launch::MacOSLaunchMode::LaunchAgent)
        .build()
        .map_err(|e| e.to_string())?;
    match action {
        "enable" => launcher.enable().map_err(|e| e.to_string()),
        "disable" => launcher.disable().map_err(|e| e.to_string()),
        "status" => {
            println!(
                "{}",
                if launcher.is_enabled().map_err(|e| e.to_string())? {
                    "enabled"
                } else {
                    "disabled"
                }
            );
            Ok(())
        }
        _ => Err("--autostart expects enable, disable or status".into()),
    }
}

#[derive(Clone)]
struct Monitor {
    display: Display,
    current: Option<u16>,
    inputs: Vec<u16>,
}
#[derive(Clone, Copy)]
enum Refresh {
    Manual,
    Periodic,
}

struct Snapshot {
    monitors: Vec<Monitor>,
    warning: Option<String>,
}

#[derive(Default)]
struct DisplayCache {
    inputs: HashMap<DisplayId, Vec<u16>>,
    monitors: Vec<Monitor>,
}

impl DisplayCache {
    fn refresh(&mut self, ctrl: &dyn DisplayController, mode: Refresh) -> Result<Snapshot, String> {
        let displays = ctrl.enumerate().map_err(|e| e.to_string())?;
        self.inputs
            .retain(|id, _| displays.iter().any(|d| d.id == *id));
        let mut warning = None;
        self.monitors.clear();
        for display in displays {
            let mut report = |action: &str, error: crate::ddc::error::DdcError| {
                let detail = format!("{} {action}: {error}", display.name);
                eprintln!("{detail}");
                warning.get_or_insert(detail);
            };
            let current = ctrl
                .get_input(&display.id)
                .map_err(|e| report("input", e))
                .ok();
            if matches!(mode, Refresh::Manual) || !self.inputs.contains_key(&display.id) {
                match ctrl.capabilities(&display.id) {
                    Ok(caps) => {
                        self.inputs
                            .insert(display.id.clone(), caps.input_sources().to_vec());
                    }
                    Err(e) => report("capabilities", e),
                }
            }
            let inputs = self.inputs.get(&display.id).cloned().unwrap_or_default();
            self.monitors.push(Monitor {
                display,
                current,
                inputs,
            });
        }
        Ok(Snapshot {
            monitors: self.monitors.clone(),
            warning,
        })
    }

    // Avoid a second DDC read immediately after verification (or --no-verify).
    fn after_change(&mut self, binding: &Binding, change: super::Change) -> Snapshot {
        if let Some(monitor) = self
            .monitors
            .iter_mut()
            .find(|m| m.display.id.0.eq_ignore_ascii_case(&binding.display))
        {
            monitor.current = change.current;
        }
        Snapshot {
            monitors: self.monitors.clone(),
            warning: change.notice.then_some(change.message),
        }
    }
}

const REFRESH_INTERVAL: Duration = Duration::from_secs(30);
const TITLE: &str = "Shift Monitor";

#[derive(Default)]
struct Tooltip {
    warning: Option<String>,
    shown: String,
}

impl Tooltip {
    fn update(&mut self, busy: bool) -> Option<&str> {
        let next = if busy {
            "Shift Monitor — working…"
        } else {
            self.warning.as_deref().unwrap_or(TITLE)
        };
        if next == self.shown {
            return None;
        }
        self.shown = next.to_owned();
        Some(&self.shown)
    }
}

enum Job {
    Refresh(Refresh),
    Switch(Binding),
    Stop,
}
enum UiEvent {
    Menu(MenuEvent),
    Hotkey(GlobalHotKeyEvent),
    Monitors(Result<Snapshot, String>),
}

fn build_menu(
    monitors: &[Monitor],
    config: &Config,
) -> Result<(Menu, HashMap<MenuId, Binding>, MenuItem, MenuItem), String> {
    let menu = Menu::new();
    let mut actions = HashMap::new();
    if monitors.is_empty() {
        menu.append(&MenuItem::new("No displays found", false, None))
            .map_err(|e| e.to_string())?;
    }
    for monitor in monitors {
        let display = &monitor.display;
        let submenu = Submenu::new(format!("{} [{}]", display.name, display.id.0), true);
        let mut inputs = monitor.inputs.clone();
        // Configured aliases are also explicit opt-in choices when capabilities are unavailable.
        for alias in &config.aliases {
            if alias.display.eq_ignore_ascii_case(&display.id.0) {
                if let Some(input) = vcp::parse_input(&alias.input) {
                    if !inputs.contains(&input) {
                        inputs.push(input);
                    }
                }
            }
        }
        if inputs.is_empty() {
            submenu
                .append(&MenuItem::new(
                    "Inputs unavailable — configure aliases",
                    false,
                    None,
                ))
                .map_err(|e| e.to_string())?;
        }
        for value in inputs {
            let label = config
                .alias(&display.id.0, value)
                .map(str::to_string)
                .unwrap_or_else(|| vcp::describe_input(value));
            let label = format!(
                "{}{}",
                if monitor.current == Some(value) {
                    "✓ "
                } else {
                    ""
                },
                label
            );
            let item = MenuItem::new(label, true, None);
            actions.insert(
                item.id().clone(),
                Binding {
                    shortcut: String::new(),
                    display: display.id.0.clone(),
                    input: Some(vcp::format_value(value)),
                    toggle: None,
                },
            );
            submenu.append(&item).map_err(|e| e.to_string())?;
        }
        menu.append(&submenu).map_err(|e| e.to_string())?;
    }
    let refresh = MenuItem::new("Refresh displays", true, None);
    let quit = MenuItem::new("Quit Shift Monitor", true, None);
    menu.append_items(&[&PredefinedMenuItem::separator(), &refresh, &quit])
        .map_err(|e| e.to_string())?;
    Ok((menu, actions, refresh, quit))
}

fn icon() -> Result<Icon, String> {
    let mut pixels = vec![0u8; 32 * 32 * 4];
    for y in 4..27 {
        for x in 3..29 {
            if y < 23 || (13..19).contains(&x) {
                let i = (y * 32 + x) * 4;
                pixels[i..i + 4].copy_from_slice(&[40, 130, 220, 255]);
            }
        }
    }
    Icon::from_rgba(pixels, 32, 32).map_err(|e| e.to_string())
}

pub fn run() -> Result<(), String> {
    let config = config::load()?;
    let lock_path = config::path()?.with_extension("lock");
    if let Some(parent) = lock_path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let instance_lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&lock_path)
        .map_err(|e| format!("cannot open desktop lock: {e}"))?;
    instance_lock.try_lock().map_err(|e| {
        format!("another tray instance is running, or the lock is unavailable: {e}")
    })?;
    let result = run_resident(config, platform::make_controller, |_, _, _, _| {});
    drop(instance_lock);
    result
}

// Dependency injection keeps native lifecycle acceptance independent of physical monitors.
fn run_resident(
    config: Config,
    make_controller: impl FnOnce() -> Box<dyn crate::ddc::controller::DisplayController>
        + Send
        + 'static,
    mut on_refreshed: impl FnMut(bool, MenuId, MenuId, tao::event_loop::EventLoopProxy<UiEvent>),
) -> Result<(), String> {
    // Parse before starting the event loop so bad configuration fails without a resident process.
    let mut parsed = Vec::new();
    let mut ids = std::collections::HashSet::new();
    for binding in &config.hotkeys {
        let key = HotKey::from_str(&binding.shortcut)
            .map_err(|e| format!("invalid hotkey {}: {e}", binding.shortcut))?;
        if !ids.insert(key.id()) {
            return Err(format!("duplicate hotkey: {}", binding.shortcut));
        }
        parsed.push((key, binding.clone()));
    }
    let mut event_loop = EventLoopBuilder::<UiEvent>::with_user_event().build();
    #[cfg(target_os = "macos")]
    {
        use tao::platform::macos::{ActivationPolicy, EventLoopExtMacOS};
        event_loop.set_activation_policy(ActivationPolicy::Accessory);
    }
    let manager = GlobalHotKeyManager::new().map_err(|e| e.to_string())?;
    let mut keys = HashMap::new();
    let mut registered = Vec::new();
    for (key, binding) in parsed {
        if let Err(e) = manager.register(key) {
            let _ = manager.unregister_all(&registered);
            return Err(format!("cannot register {}: {e}", binding.shortcut));
        }
        registered.push(key);
        keys.insert(key.id(), binding);
    }
    let proxy = event_loop.create_proxy();
    MenuEvent::set_event_handler(Some(Arc::new(move |e| {
        let _ = proxy.send_event(UiEvent::Menu(e));
    })));
    let proxy = event_loop.create_proxy();
    GlobalHotKeyEvent::set_event_handler(Some(move |e| {
        let _ = proxy.send_event(UiEvent::Hotkey(e));
    }));
    let proxy = event_loop.create_proxy();
    let (tx, rx) = mpsc::sync_channel(1);
    let notifications = config.notifications;
    let verify = config.verify_input;
    let worker = std::thread::spawn(move || {
        let ctrl = make_controller();
        let mut cache = DisplayCache::default();
        while let Ok(job) = rx.recv() {
            match job {
                Job::Stop => break,
                Job::Refresh(mode) => {
                    let result = cache.refresh(&*ctrl, mode);
                    let _ = proxy.send_event(UiEvent::Monitors(result));
                }
                Job::Switch(binding) => {
                    let result = super::apply_binding(&*ctrl, &binding, verify);
                    if notifications {
                        let message = match &result {
                            Ok(change) => change.message.clone(),
                            Err(e) => format!("Input change: {e}"),
                        };
                        if let Err(e) = notify_rust::Notification::new()
                            .summary("Shift Monitor")
                            .body(&message)
                            .show()
                        {
                            eprintln!("notification unavailable: {e}");
                        }
                    }
                    let snapshot = result.map(|change| cache.after_change(&binding, change));
                    let _ = proxy.send_event(UiEvent::Monitors(snapshot));
                }
            }
        }
    });
    let (mut menu, mut actions, mut refresh, mut quit) = build_menu(&[], &config)?;
    let mut tray = None;
    let mut busy = false;
    let mut last_refresh = Instant::now();
    let mut tooltip = Tooltip {
        shown: TITLE.into(),
        ..Default::default()
    };
    use tao::platform::run_return::EventLoopExtRunReturn;
    let mut failure = None;
    let ready_proxy = event_loop.create_proxy();
    event_loop.run_return(|event, _, flow| {
        match event {
            Event::NewEvents(StartCause::Init) => {
                match icon().and_then(|icon| {
                    TrayIconBuilder::new()
                        .with_menu(Box::new(menu.clone()))
                        .with_icon(icon)
                        .with_tooltip(TITLE)
                        .build()
                        .map_err(|e| e.to_string())
                }) {
                    Ok(value) => {
                        tray = Some(value);
                        if tx.try_send(Job::Refresh(Refresh::Manual)).is_ok() {
                            busy = true;
                        }
                    }
                    Err(e) => {
                        failure = Some(e);
                        *flow = ControlFlow::Exit;
                    }
                }
            }
            Event::UserEvent(UiEvent::Menu(event)) => {
                if event.id == quit.id() {
                    *flow = ControlFlow::Exit;
                } else if !busy {
                    let job = if event.id == refresh.id() {
                        Some(Job::Refresh(Refresh::Manual))
                    } else {
                        actions.get(&event.id).cloned().map(Job::Switch)
                    };
                    if let Some(job) = job {
                        if tx.try_send(job).is_ok() {
                            busy = true;
                        }
                    }
                }
            }
            Event::UserEvent(UiEvent::Hotkey(event))
                if event.state == HotKeyState::Pressed && !busy =>
            {
                if let Some(binding) = keys.get(&event.id) {
                    if tx.try_send(Job::Switch(binding.clone())).is_ok() {
                        busy = true;
                    }
                }
            }
            Event::UserEvent(UiEvent::Monitors(result)) => {
                busy = false;
                last_refresh = Instant::now();
                let updated = result.and_then(|snapshot| {
                    tooltip.warning = snapshot.warning.map(|w| format!("{TITLE}: {w}"));
                    build_menu(&snapshot.monitors, &config)
                });
                let refreshed = updated.is_ok();
                match updated {
                    Ok((new_menu, new_actions, new_refresh, new_quit)) => {
                        if let Some(tray) = &tray {
                            tray.set_menu(Some(Box::new(new_menu.clone())));
                        }
                        menu = new_menu;
                        actions = new_actions;
                        refresh = new_refresh;
                        quit = new_quit;
                    }
                    Err(e) => {
                        eprintln!("display operation failed: {e}");
                        tooltip.warning = Some(format!("{TITLE}: {e}"));
                    }
                }
                on_refreshed(
                    refreshed,
                    refresh.id().clone(),
                    quit.id().clone(),
                    ready_proxy.clone(),
                );
            }
            Event::MainEventsCleared if !busy && last_refresh.elapsed() >= REFRESH_INTERVAL => {
                busy = tx.try_send(Job::Refresh(Refresh::Periodic)).is_ok();
                if !busy {
                    last_refresh = Instant::now();
                }
            }
            _ => {}
        }
        if !matches!(*flow, ControlFlow::ExitWithCode(_)) {
            *flow = if busy {
                ControlFlow::Wait
            } else {
                ControlFlow::WaitUntil(last_refresh + REFRESH_INTERVAL)
            };
        }
        if let Some(tray) = &tray {
            if let Some(text) = tooltip.update(busy) {
                let _ = tray.set_tooltip(Some(text));
            }
        }
    });
    tray.take();
    MenuEvent::set_event_handler(None::<Arc<dyn Fn(MenuEvent) + Send + Sync>>);
    GlobalHotKeyEvent::set_event_handler(None::<fn(GlobalHotKeyEvent)>);
    let _ = manager.unregister_all(&registered);
    let _ = tx.send(Job::Stop);
    let _ = worker.join();
    if let Some(error) = failure {
        Err(error)
    } else {
        Ok(())
    }
}

/// Called only by the main-thread native acceptance test executable.
#[cfg(test)]
#[allow(dead_code)] // Invoked by the separate main-thread acceptance harness.
pub(super) fn acceptance() {
    use crate::{
        config::Alias,
        ddc::{
            capabilities::Capabilities,
            controller::{DisplayController, DisplayId},
            error::DdcError,
        },
    };
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    let display = Display {
        id: DisplayId("TEST-1234-5678".into()),
        name: "Native acceptance monitor".into(),
        index: 9,
    };
    let config = Config {
        aliases: vec![
            Alias {
                display: display.id.0.to_lowercase(),
                input: "0x11".into(),
                name: "Work laptop".into(),
            },
            Alias {
                display: display.id.0.clone(),
                input: "dp1".into(),
                name: "Desktop".into(),
            },
            Alias {
                display: "OTHER-0000-0000".into(),
                input: "hdmi2".into(),
                name: "Other display".into(),
            },
        ],
        notifications: false,
        ..Config::default()
    };
    let (menu, actions, refresh, quit) = build_menu(
        &[Monitor {
            display: display.clone(),
            current: Some(0x11),
            inputs: vec![0x11, 0x12],
        }],
        &config,
    )
    .unwrap();
    let items = menu.items();
    let submenu = items[0].as_submenu().expect("monitor submenu");
    assert!(submenu.text().contains("TEST-1234-5678"));
    let children = submenu.items();
    assert_eq!(children.len(), 3, "advertised inputs plus one alias fallback, without duplicate aliases or other-display inputs");
    let labels: Vec<_> = children
        .iter()
        .map(|item| item.as_menuitem().unwrap().text())
        .collect();
    assert_eq!(labels, ["✓ Work laptop", "HDMI-2 (0x12)", "Desktop"]);
    for (item, input) in children.iter().zip(["0x11", "0x12", "0x0F"]) {
        let item = item.as_menuitem().unwrap();
        assert!(item.is_enabled());
        let binding = actions.get(item.id()).expect("visible item dispatches");
        assert_eq!(
            binding.display, display.id.0,
            "persistent stable ID, never transient index 9"
        );
        assert_eq!(binding.input.as_deref(), Some(input));
        assert!(binding.toggle.is_none());
    }
    assert_eq!(items[2].as_menuitem().unwrap().id(), refresh.id());
    assert_eq!(items[3].as_menuitem().unwrap().id(), quit.id());
    assert_ne!(refresh.id(), quit.id());
    assert!(!actions.contains_key(refresh.id()));
    assert!(!actions.contains_key(quit.id()));

    let (empty, actions, _, _) = build_menu(&[], &Config::default()).unwrap();
    let empty_items = empty.items();
    let placeholder = empty_items[0].as_menuitem().unwrap();
    assert_eq!(placeholder.text(), "No displays found");
    assert!(!placeholder.is_enabled());
    assert!(actions.is_empty());
    let (unknown, actions, _, _) = build_menu(
        &[Monitor {
            display,
            current: None,
            inputs: vec![],
        }],
        &Config::default(),
    )
    .unwrap();
    let unknown_items = unknown.items();
    let unknown_inputs = unknown_items[0].as_submenu().unwrap().items();
    assert!(!unknown_inputs[0].as_menuitem().unwrap().is_enabled());
    assert!(
        actions.is_empty(),
        "capability failure must not invent writable inputs"
    );
    drop((menu, empty, unknown));
    println!("native acceptance: native menu labels, current marker, advertised/alias inputs, IDs and unavailable states passed");

    struct Mock {
        enumerations: Arc<AtomicUsize>,
        dropped: Arc<AtomicBool>,
    }
    impl Drop for Mock {
        fn drop(&mut self) {
            self.dropped.store(true, Ordering::SeqCst);
        }
    }
    impl DisplayController for Mock {
        fn enumerate(&self) -> Result<Vec<Display>, DdcError> {
            if self.enumerations.fetch_add(1, Ordering::SeqCst) == 0 {
                Ok(vec![])
            } else {
                Err(DdcError::Platform(
                    "acceptance: display disconnected during refresh".into(),
                ))
            }
        }
        fn capabilities(&self, _: &DisplayId) -> Result<Capabilities, DdcError> {
            Err(DdcError::NotSupported)
        }
        fn get_input(&self, _: &DisplayId) -> Result<u16, DdcError> {
            Err(DdcError::NotSupported)
        }
        fn set_input(
            &self,
            _: &DisplayId,
            _: u16,
            _: bool,
        ) -> Result<crate::ddc::controller::SwitchOutcome, DdcError> {
            panic!("native lifecycle acceptance must never write monitor inputs")
        }
    }
    let enumerations = Arc::new(AtomicUsize::new(0));
    let dropped = Arc::new(AtomicBool::new(false));
    let worker_enumerations = enumerations.clone();
    let worker_dropped = dropped.clone();
    let mut refreshes = 0;
    run_resident(
        Config {
            notifications: false,
            ..Config::default()
        },
        move || {
            Box::new(Mock {
                enumerations: worker_enumerations,
                dropped: worker_dropped,
            })
        },
        |refreshed, refresh, quit, proxy| {
            refreshes += 1;
            assert_eq!(
                refreshed,
                refreshes == 1,
                "failed refresh preserves a live application and Quit action"
            );
            // Application events exercise the same dispatch as native callbacks; no OS input synthesis.
            let id = if refreshes == 1 { refresh } else { quit };
            assert!(proxy.send_event(UiEvent::Menu(MenuEvent { id })).is_ok());
        },
    )
    .expect("resident application loop exits cleanly through its Quit action");
    assert_eq!(refreshes, 2);
    assert_eq!(
        enumerations.load(Ordering::SeqCst),
        2,
        "Refresh menu action reached DDC worker"
    );
    assert!(
        dropped.load(Ordering::SeqCst),
        "Quit joined worker and released controller"
    );
    println!("native acceptance: real tray/event-loop startup, Refresh failure recovery, application Quit dispatch and worker cleanup passed; physical menu clicking was not tested");
}

#[cfg(test)]
mod refresh_tests {
    use super::*;
    use crate::ddc::{capabilities::Capabilities, controller::SwitchOutcome, error::DdcError};
    use std::cell::Cell;

    #[derive(Default)]
    struct Fake {
        reads: Cell<usize>,
        caps: Cell<usize>,
        disconnected: Cell<bool>,
        fail: Cell<bool>,
    }
    impl DisplayController for Fake {
        fn enumerate(&self) -> Result<Vec<Display>, DdcError> {
            if self.disconnected.get() {
                return Ok(vec![]);
            }
            Ok(vec![Display {
                id: DisplayId("FAKE".into()),
                name: "Test".into(),
                index: 1,
            }])
        }
        fn capabilities(&self, _: &DisplayId) -> Result<Capabilities, DdcError> {
            self.caps.set(self.caps.get() + 1);
            if self.fail.get() {
                return Err(DdcError::Timeout);
            }
            Ok(Capabilities::parse("(vcp(60(11 010F)))").unwrap())
        }
        fn get_input(&self, _: &DisplayId) -> Result<u16, DdcError> {
            self.reads.set(self.reads.get() + 1);
            if self.fail.get() {
                return Err(DdcError::NoDevice);
            }
            Ok(0x11)
        }
        fn set_input(&self, _: &DisplayId, _: u16, _: bool) -> Result<SwitchOutcome, DdcError> {
            panic!("refresh must not write")
        }
    }

    #[test]
    fn periodic_refresh_reuses_caps_and_evicts_disconnected_displays() {
        let fake = Fake::default();
        let mut cache = DisplayCache::default();
        for mode in [Refresh::Manual, Refresh::Periodic] {
            let snapshot = cache.refresh(&fake, mode).unwrap();
            assert_eq!(snapshot.monitors[0].inputs, [17, 271]);
        }
        assert_eq!((fake.reads.get(), fake.caps.get()), (2, 1));
        fake.fail.set(true);
        let failed = cache.refresh(&fake, Refresh::Manual).unwrap();
        assert!(failed.warning.is_some());
        assert_eq!(failed.monitors[0].inputs, [17, 271]);
        assert_eq!(failed.monitors[0].current, None);
        assert_eq!(fake.caps.get(), 2);
        fake.disconnected.set(true);
        cache.refresh(&fake, Refresh::Periodic).unwrap();
        assert!(cache.inputs.is_empty());
        fake.disconnected.set(false);
        cache.refresh(&fake, Refresh::Periodic).unwrap();
        assert!(cache.inputs.is_empty());
        fake.fail.set(false);
        assert!(cache
            .refresh(&fake, Refresh::Periodic)
            .unwrap()
            .warning
            .is_none());
        assert_eq!(fake.caps.get(), 4);
    }

    #[test]
    fn change_uses_result_without_probing_again() {
        let fake = Fake::default();
        let mut cache = DisplayCache::default();
        cache.refresh(&fake, Refresh::Manual).unwrap();
        let binding = Binding {
            display: "fake".into(),
            shortcut: String::new(),
            input: Some("0x010F".into()),
            toggle: None,
        };
        for current in [Some(271), None] {
            let snapshot = cache.after_change(
                &binding,
                crate::desktop::Change {
                    message: "status".into(),
                    notice: current.is_none(),
                    current,
                },
            );
            assert_eq!(snapshot.monitors[0].current, current);
            assert_eq!(snapshot.warning.is_some(), current.is_none());
        }
        assert_eq!((fake.reads.get(), fake.caps.get()), (1, 1));
    }

    #[test]
    fn tooltip_only_changes_on_transitions() {
        let mut tip = Tooltip::default();
        assert_eq!(tip.update(false), Some(TITLE));
        assert!(tip.update(true).is_some());
        tip.warning = Some("disconnected".into());
        assert_eq!(tip.update(false), Some("disconnected"));
        assert_eq!(tip.update(false), None);
        tip.warning = None;
        assert_eq!(tip.update(false), Some(TITLE));
        assert_eq!(tip.update(false), None);
    }
}
