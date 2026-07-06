//! Handy control plane (Phase 1 skeleton).
//!
//! Owns the activation state machine and the winit event loop, and wires up:
//! - a tray icon (Linux: on a dedicated GTK thread, since winit doesn't drive
//!   GTK — the pattern recommended by tray-icon's own examples),
//! - a global hotkey toggle (X11/Windows/macOS; usually silent on native
//!   Wayland — see the startup warning),
//! - a dev stdin fallback (`t` toggle, `m` switch activation mode, `q` quit)
//!   so the loop is fully drivable on Wayland today,
//! - a fake intent producer standing in for the future vision/voice threads.
//!
//! Producers stay winit-agnostic: they send [`Intent`]s on a crossbeam
//! channel and ping the event loop awake with a `UserEvent::IntentsReady`.

mod intent;
mod state;

use std::io::BufRead;
use std::time::Duration;

use anyhow::{Context, Result};
use config::{ActivationMode, Config};
use crossbeam_channel::{Receiver, Sender};
use global_hotkey::{
    hotkey::HotKey, GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState,
};
use tracing::{debug, info, warn};
use tray_icon::menu::MenuEvent;
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, EventLoop, EventLoopProxy};
use winit::window::WindowId;

use intent::Intent;
use state::{ActivationController, AppState};

/// Events that wake the winit loop from other threads / callbacks.
#[derive(Debug)]
enum UserEvent {
    Menu(MenuEvent),
    HotKey(GlobalHotKeyEvent),
    Stdin(String),
    /// One or more intents are waiting on the crossbeam channel.
    IntentsReady,
}

struct App {
    controller: ActivationController,
    intent_rx: Receiver<Intent>,
    hotkey_id: Option<u32>,
    /// Kept alive for the lifetime of the app; dropping it unregisters hotkeys.
    _hotkey_manager: Option<GlobalHotKeyManager>,
}

impl App {
    /// Drain pending intents; act on them only when Active (the gating that
    /// later phases rely on so the mouse never moves while Idle).
    fn drain_intents(&mut self) {
        for intent in self.intent_rx.try_iter() {
            match self.controller.state() {
                AppState::Active => info!(?intent, "intent"),
                AppState::Idle => debug!(?intent, "intent dropped (idle)"),
            }
        }
    }

    fn switch_mode(&mut self) {
        let next = match self.controller.mode() {
            ActivationMode::Toggle => ActivationMode::Gesture,
            ActivationMode::Gesture => ActivationMode::Toggle,
        };
        self.controller.set_mode(next);
    }
}

impl ApplicationHandler<UserEvent> for App {
    fn resumed(&mut self, _event_loop: &ActiveEventLoop) {}

    fn window_event(
        &mut self,
        _event_loop: &ActiveEventLoop,
        _window_id: WindowId,
        _event: WindowEvent,
    ) {
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: UserEvent) {
        match event {
            UserEvent::Menu(menu_event) => match menu_event.id.as_ref() {
                "toggle" => self.controller.toggle(),
                "mode" => self.switch_mode(),
                "quit" => {
                    info!("quit requested from tray menu");
                    event_loop.exit();
                }
                other => debug!(id = other, "unhandled menu event"),
            },
            UserEvent::HotKey(hotkey_event) => {
                if Some(hotkey_event.id) == self.hotkey_id
                    && hotkey_event.state == HotKeyState::Pressed
                {
                    self.controller.toggle();
                }
            }
            UserEvent::Stdin(line) => match line.as_str() {
                "t" => self.controller.toggle(),
                "m" => self.switch_mode(),
                "q" => {
                    info!("quit requested from stdin");
                    event_loop.exit();
                }
                other => info!(input = other, "unknown command (use t/m/q)"),
            },
            UserEvent::IntentsReady => self.drain_intents(),
        }
    }
}

/// Create the tray icon with its menu. On Linux this must run on a thread
/// with a GTK main loop, so we spawn one; tray failures are non-fatal (e.g.
/// no StatusNotifier host on the current Wayland desktop).
fn spawn_tray(proxy: EventLoopProxy<UserEvent>) {
    // Forward menu activations (from any platform's tray thread) into the
    // winit loop. Registered once, before the tray exists.
    MenuEvent::set_event_handler(Some(move |event| {
        let _ = proxy.send_event(UserEvent::Menu(event));
    }));

    #[cfg(target_os = "linux")]
    std::thread::spawn(|| {
        use tray_icon::menu::{Menu, MenuItem};
        use tray_icon::TrayIconBuilder;

        if gtk::init().is_err() {
            warn!("failed to init GTK; running without a tray icon");
            return;
        }

        let menu = Menu::new();
        let toggle = MenuItem::with_id("toggle", "Toggle Active/Idle", true, None);
        let mode = MenuItem::with_id("mode", "Switch activation mode", true, None);
        let quit = MenuItem::with_id("quit", "Quit", true, None);
        for item in [&toggle, &mode, &quit] {
            if let Err(error) = menu.append(item) {
                warn!(%error, "failed to append tray menu item");
            }
        }

        match TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_tooltip("Handy")
            .with_icon(tray_placeholder_icon())
            .build()
        {
            Ok(_tray) => {
                info!("tray icon created");
                // Keeps `_tray` alive and services the icon until process exit.
                gtk::main();
            }
            Err(error) => {
                warn!(%error, "tray icon unavailable (no StatusNotifier host?); continuing headless");
            }
        }
    });

    #[cfg(not(target_os = "linux"))]
    warn!("tray icon not wired up on this OS yet (Phase 7: polish)");
}

/// Solid-color placeholder until we have real state-dependent icons.
fn tray_placeholder_icon() -> tray_icon::Icon {
    const SIZE: u32 = 32;
    let rgba: Vec<u8> = (0..SIZE * SIZE)
        .flat_map(|_| [0x2e, 0xb8, 0x8a, 0xff]) // teal, fully opaque
        .collect();
    tray_icon::Icon::from_rgba(rgba, SIZE, SIZE).expect("static icon dimensions are valid")
}

/// Register the configured activation hotkey. Returns the hotkey id used to
/// match incoming events. Non-fatal on failure (typical on native Wayland).
fn register_hotkey(
    config: &Config,
    proxy: EventLoopProxy<UserEvent>,
) -> (Option<GlobalHotKeyManager>, Option<u32>) {
    GlobalHotKeyEvent::set_event_handler(Some(move |event| {
        let _ = proxy.send_event(UserEvent::HotKey(event));
    }));

    let hotkey: HotKey = match config.activation.hotkey.parse() {
        Ok(hotkey) => hotkey,
        Err(error) => {
            warn!(%error, hotkey = %config.activation.hotkey, "invalid hotkey in config; hotkey disabled");
            return (None, None);
        }
    };

    match GlobalHotKeyManager::new() {
        Ok(manager) => match manager.register(hotkey) {
            Ok(()) => {
                info!(hotkey = %config.activation.hotkey, "global hotkey registered");
                if std::env::var("WAYLAND_DISPLAY").is_ok() {
                    warn!(
                        "session looks like Wayland: global hotkeys go through X11 and may only \
                         fire when an XWayland window is focused — use the stdin fallback (t/m/q)"
                    );
                }
                (Some(manager), Some(hotkey.id()))
            }
            Err(error) => {
                warn!(%error, "failed to register global hotkey; use the stdin fallback (t/m/q)");
                (Some(manager), None)
            }
        },
        Err(error) => {
            warn!(%error, "global hotkey manager unavailable; use the stdin fallback (t/m/q)");
            (None, None)
        }
    }
}

/// Dev fallback so the app is controllable on any session type:
/// `t` = toggle Active/Idle, `m` = switch activation mode, `q` = quit.
fn spawn_stdin_listener(proxy: EventLoopProxy<UserEvent>) {
    std::thread::spawn(move || {
        let stdin = std::io::stdin();
        for line in stdin.lock().lines() {
            let Ok(line) = line else { break };
            let trimmed = line.trim().to_string();
            if trimmed.is_empty() {
                continue;
            }
            if proxy.send_event(UserEvent::Stdin(trimmed)).is_err() {
                break; // event loop is gone; stop reading
            }
        }
    });
}

/// Stand-in for the future vision/gesture pipeline: emits a demo intent every
/// second. Producers only need the intent channel + the wake ping, so the
/// real pipeline can replace this thread without touching the event loop.
fn spawn_fake_intent_producer(intent_tx: Sender<Intent>, proxy: EventLoopProxy<UserEvent>) {
    std::thread::spawn(move || {
        let mut tick: u32 = 0;
        loop {
            std::thread::sleep(Duration::from_secs(1));
            let intent = match tick % 3 {
                0 => Intent::CursorMove { dx: 4.0, dy: -2.0 },
                1 => Intent::LeftClick,
                _ => Intent::ModifierClick {
                    modifier: intent::Modifier::Ctrl,
                },
            };
            tick = tick.wrapping_add(1);
            if intent_tx.send(intent).is_err() {
                break;
            }
            if proxy.send_event(UserEvent::IntentsReady).is_err() {
                break;
            }
        }
    });
}

fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let config_path = config::default_config_path();
    let config = Config::load_or_create(&config_path)
        .with_context(|| format!("loading config from {}", config_path.display()))?;
    info!(
        path = %config_path.display(),
        mode = ?config.activation.mode,
        hotkey = %config.activation.hotkey,
        "config loaded"
    );

    let (intent_tx, intent_rx) = crossbeam_channel::unbounded::<Intent>();

    let event_loop = EventLoop::<UserEvent>::with_user_event()
        .build()
        .context("building winit event loop")?;

    spawn_tray(event_loop.create_proxy());
    let (hotkey_manager, hotkey_id) = register_hotkey(&config, event_loop.create_proxy());
    spawn_stdin_listener(event_loop.create_proxy());
    spawn_fake_intent_producer(intent_tx, event_loop.create_proxy());

    info!("Handy skeleton running — stdin commands: t = toggle, m = switch mode, q = quit");

    let mut app = App {
        controller: ActivationController::new(config.activation.mode),
        intent_rx,
        hotkey_id,
        _hotkey_manager: hotkey_manager,
    };

    event_loop.run_app(&mut app).context("running event loop")?;
    info!("shutting down");
    Ok(())
}
