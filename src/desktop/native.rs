use crate::{
    config::{self, Binding, Config},
    ddc::{controller::Display, vcp},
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
    current: Option<u8>,
    inputs: Vec<u8>,
}
enum Job {
    Refresh,
    Switch(Binding),
    Stop,
}
enum UiEvent {
    Menu(MenuEvent),
    Hotkey(GlobalHotKeyEvent),
    Monitors(Result<Vec<Monitor>, String>),
    Done(Result<String, String>),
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
    let worker = std::thread::spawn(move || {
        let ctrl = platform::make_controller();
        while let Ok(job) = rx.recv() {
            match job {
                Job::Stop => break,
                Job::Refresh => {
                    let result = ctrl.enumerate().map_err(|e| e.to_string()).map(|displays| {
                        displays
                            .into_iter()
                            .map(|display| {
                                let current = ctrl.get_input(&display.id).ok();
                                let inputs = ctrl
                                    .capabilities(&display.id)
                                    .map(|c| c.input_sources().to_vec())
                                    .unwrap_or_default();
                                Monitor {
                                    display,
                                    current,
                                    inputs,
                                }
                            })
                            .collect()
                    });
                    let _ = proxy.send_event(UiEvent::Monitors(result));
                }
                Job::Switch(binding) => {
                    let result = super::apply_binding(&*ctrl, &binding);
                    if notifications {
                        let message = match &result {
                            Ok(m) => m.clone(),
                            Err(e) => format!("Switch failed: {e}"),
                        };
                        if let Err(e) = notify_rust::Notification::new()
                            .summary("Shift Monitor")
                            .body(&message)
                            .show()
                        {
                            eprintln!("notification unavailable: {e}");
                        }
                    }
                    let _ = proxy.send_event(UiEvent::Done(result));
                }
            }
        }
    });
    let (mut menu, mut actions, mut refresh, mut quit) = build_menu(&[], &config)?;
    let mut tray = None;
    let mut busy = false;
    let mut last_refresh = Instant::now();
    use tao::platform::run_return::EventLoopExtRunReturn;
    let mut failure = None;
    event_loop.run_return(|event, _, flow| {
        *flow = ControlFlow::WaitUntil(Instant::now() + Duration::from_secs(2));
        match event {
            Event::NewEvents(StartCause::Init) => {
                match icon().and_then(|icon| {
                    TrayIconBuilder::new()
                        .with_menu(Box::new(menu.clone()))
                        .with_icon(icon)
                        .with_tooltip("Shift Monitor")
                        .build()
                        .map_err(|e| e.to_string())
                }) {
                    Ok(value) => {
                        tray = Some(value);
                        if tx.try_send(Job::Refresh).is_ok() {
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
                        Some(Job::Refresh)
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
                match result.and_then(|monitors| build_menu(&monitors, &config)) {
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
                        eprintln!("refresh failed: {e}");
                        if let Some(tray) = &tray {
                            let _ = tray.set_tooltip(Some(format!("Shift Monitor: {e}")));
                        }
                    }
                }
            }
            Event::UserEvent(UiEvent::Done(result)) => {
                if let Err(e) = result {
                    eprintln!("{e}");
                }
                busy = tx.try_send(Job::Refresh).is_ok();
            }
            Event::MainEventsCleared
                if !busy && last_refresh.elapsed() >= Duration::from_secs(30) =>
            {
                busy = tx.try_send(Job::Refresh).is_ok();
            }
            _ => {}
        }
        if let Some(tray) = &tray {
            let _ = tray.set_tooltip(Some(if busy {
                "Shift Monitor — working…"
            } else {
                "Shift Monitor"
            }));
        }
    });
    tray.take();
    MenuEvent::set_event_handler(None::<Arc<dyn Fn(MenuEvent) + Send + Sync>>);
    GlobalHotKeyEvent::set_event_handler(None::<fn(GlobalHotKeyEvent)>);
    let _ = manager.unregister_all(&registered);
    let _ = tx.send(Job::Stop);
    let _ = worker.join();
    drop(instance_lock);
    if let Some(error) = failure {
        Err(error)
    } else {
        Ok(())
    }
}
