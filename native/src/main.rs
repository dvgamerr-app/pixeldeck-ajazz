#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod actions;
mod apps;
mod builtin;
mod core;
mod desktop;
mod device;
mod forms;
mod inspector;
mod model;
mod panels;
mod references;
mod render;
mod startup;
mod store;
mod ui;
mod usage;

use crate::core::Core;
use crate::store::Store;
use crate::ui::Workspace;

use gpui::{prelude::*, px, size, App, Application, Bounds, Entity, TitlebarOptions, WindowBounds, WindowOptions};
use tokio::sync::mpsc;

/// The AKP05E_552A is the primary device: 5 columns, 4 encoders.
const DEFAULT_COLUMNS: u8 = 5;
const DEFAULT_ENCODERS: u8 = 4;

fn init_logging(store: &Store) {
	let level = if cfg!(debug_assertions) { log::LevelFilter::Debug } else { log::LevelFilter::Info };
	let config = simplelog::ConfigBuilder::new()
		.add_filter_ignore_str("gpui")
		.add_filter_ignore_str("naga")
		.add_filter_ignore_str("wgpu")
		.build();
	let mut loggers: Vec<Box<dyn simplelog::SharedLogger>> = vec![simplelog::TermLogger::new(level, config.clone(), simplelog::TerminalMode::Mixed, simplelog::ColorChoice::Auto)];
	let log_dir = store.log_dir();
	match open_log(&log_dir) {
		Ok(file) => loggers.push(simplelog::WriteLogger::new(level, config, file)),
		Err(error) => eprintln!("Failed to open log file: {error}"),
	}
	let _ = simplelog::CombinedLogger::init(loggers);
	std::panic::set_hook(Box::new(|info| log::error!("{info}")));
}

fn open_log(directory: &std::path::Path) -> std::io::Result<std::fs::File> {
	use std::{fs, io};
	fs::create_dir_all(directory)?;
	let path = directory.join("pixeldeck-native.log");
	for index in (1..=5).rev() {
		let target = directory.join(format!("pixeldeck-native.log.{index}"));
		if index == 5 {
			match fs::remove_file(&target) {
				Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
				_ => {}
			}
		}
		let source = if index == 1 {
			path.clone()
		} else {
			directory.join(format!("pixeldeck-native.log.{}", index - 1))
		};
		match fs::rename(source, target) {
			Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
			_ => {}
		}
	}
	fs::File::create(path)
}

/// Start a fresh copy of the app and quit this one.
pub fn restart(cx: &mut App) {
	if let Ok(executable) = std::env::current_exe() {
		let _ = std::process::Command::new(executable).arg("--restarted").spawn();
	}
	cx.quit();
}

/// Open the main window around the long-lived workspace.
fn open_main_window(workspace: &Entity<Workspace>, has_tray: bool, cx: &mut App) {
	let width = ui::minimum_width(DEFAULT_COLUMNS, DEFAULT_ENCODERS);
	let bounds = Bounds::centered(None, size(px(width), px(760.0)), cx);
	let options = WindowOptions {
		window_bounds: Some(WindowBounds::Windowed(bounds)),
		window_min_size: Some(size(px(width), px(640.0))),
		titlebar: Some(TitlebarOptions {
			title: Some("PixelDeck".into()),
			..Default::default()
		}),
		..Default::default()
	};
	let closing = workspace.clone();
	let workspace = workspace.clone();
	if let Err(error) = cx.open_window(options, move |window, cx| {
		window.on_window_should_close(cx, move |window, cx| {
			if has_tray && closing.read(cx).settings().background {
				match desktop::set_window_visible(window, false) {
					Ok(()) => false,
					Err(error) => {
						log::warn!("Failed to hide the main window: {error:#}");
						true
					}
				}
			} else {
				true
			}
		});
		cx.new(|cx| gpui_component::Root::new(workspace, window, cx))
	}) {
		log::error!("Failed to open the main window: {error:#}");
	}
}

/// Restore the main window from the tray or taskbar and bring it to the front.
fn show_main_window(workspace: &Entity<Workspace>, has_tray: bool, cx: &mut App) {
	match cx.windows().first().copied() {
		Some(window) => {
			let restored = window.update(cx, |_, window, _| {
				desktop::set_window_visible(window, true)?;
				window.activate_window();
				Ok(())
			});
			if let Err(error) = restored.and_then(|result| result) {
				log::warn!("Failed to restore the main window: {error:#}");
			}
		}
		None => open_main_window(workspace, has_tray, cx),
	}
	cx.activate(true);
}

/// `--hardware-check`: connect the first device, upload a numbered test image to every key and
/// touch zone, flush, report and exit. Checks the image path end to end without the UI.
fn hardware_check(runtime: &tokio::runtime::Runtime) -> anyhow::Result<()> {
	use crate::device::{DeviceEvent, DeviceManager, SlotImage};
	use crate::model::{ActionState, Controller};
	runtime.block_on(async {
		let (tx, mut rx) = mpsc::unbounded_channel();
		let devices = DeviceManager::new(tx);
		devices.scan(50).await;
		let info = loop {
			match tokio::time::timeout(std::time::Duration::from_secs(5), rx.recv()).await {
				Ok(Some(DeviceEvent::Connected(info))) => break info,
				Ok(Some(_)) => continue,
				_ => anyhow::bail!("no device connected within 5 seconds"),
			}
		};
		log::info!("Hardware check on {} ({}): {} keys, {} zones", info.name, info.id, info.key_count(), info.encoders);
		let renderer = crate::render::Renderer::default();
		let mut images = Vec::new();
		for (controller, count) in [(Controller::Keypad, info.key_count()), (Controller::Encoder, usize::from(info.encoders))] {
			for position in 0..count {
				let label = match controller {
					Controller::Keypad => format!("K{}", position + 1),
					Controller::Encoder => format!("Z{}", position + 1),
				};
				let state = ActionState {
					text: label,
					colour: "#00FF00".to_owned(),
					size: 20,
					..ActionState::default()
				};
				let image = renderer.render(controller, None, Some(&state), crate::render::Overlay::default());
				images.push(SlotImage {
					controller,
					position: position as u8,
					image: Some(image),
				});
			}
		}
		let count = images.len();
		let probe = images.first().map(|slot| SlotImage {
			controller: slot.controller,
			position: slot.position,
			image: slot.image.clone(),
		});
		let started = std::time::Instant::now();
		devices.push_images(&info.id, images).await?;
		log::info!("Hardware check: encoded and committed {count} slots in {:?}", started.elapsed());
		if let Some(probe) = probe {
			let started = std::time::Instant::now();
			for _ in 0..10 {
				devices
					.push_images(
						&info.id,
						vec![SlotImage {
							controller: probe.controller,
							position: probe.position,
							image: probe.image.clone(),
						}],
					)
					.await?;
			}
			log::info!("Hardware check: cached single-slot encode and commit averaged {:?} over 10 writes", started.elapsed() / 10);
			devices.queue_images(&info.id, vec![probe]).await;
		}
		log::info!(
			"Hardware check: uploaded and flushed {count} images (keys K1-K{}, zones Z1-Z{}); showing them for 30 seconds",
			info.key_count(),
			info.encoders
		);
		tokio::time::sleep(std::time::Duration::from_secs(30)).await;
		devices.shutdown().await?;
		log::info!("Hardware check passed");
		Ok(())
	})
}

fn main() -> anyhow::Result<()> {
	let mut arguments = std::env::args().skip(1);
	if arguments.next().as_deref() == Some("--pixeldeck-usage-hook") {
		return usage::collect(&arguments.next().ok_or_else(|| anyhow::anyhow!("Missing usage collector provider"))?);
	}
	if std::env::args().any(|argument| argument == "--hardware-check") {
		let store = Store::new(Store::default_root()?);
		init_logging(&store);
		let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build()?;
		return hardware_check(&runtime);
	}
	let restarted = std::env::args().any(|argument| argument == "--restarted");
	let hidden = std::env::args().any(|argument| argument == "--hidden");
	let listener = match desktop::claim_instance(restarted, hidden) {
		Ok(desktop::Instance::Primary(listener)) => Some(listener),
		Ok(desktop::Instance::Secondary) => return Ok(()),
		// Another program holds the port: run anyway rather than refusing to start.
		Err(_) => None,
	};

	let store = Store::new(Store::default_root()?);
	init_logging(&store);
	match store.settings() {
		Ok(settings) if settings.autolaunch => {
			if let Err(error) = desktop::set_autolaunch(true) {
				log::warn!("Failed to refresh launch at login: {error:#}");
			}
		}
		Err(error) => log::warn!("Could not read launch at login setting: {error:#}"),
		_ => {}
	}
	if listener.is_none() {
		log::warn!("Single-instance port is unavailable; running without it");
	}

	// GPUI owns the main thread; devices and actions run on Tokio worker threads.
	let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build()?;
	let (ui_tx, mut ui_rx) = mpsc::unbounded_channel();
	let (desktop_tx, mut desktop_rx) = mpsc::unbounded_channel();
	if let Some(listener) = listener {
		desktop::serve_instance(listener, desktop_tx.clone());
	}
	let core = {
		let _guard = runtime.enter();
		Core::start(store, ui_tx)
	};
	let handle = runtime.handle().clone();

	Application::new().run(move |cx: &mut App| {
		gpui_component::init(cx);
		let workspace = cx.new(|_| Workspace::new(core.clone(), handle));
		// Kept alive for the life of the app.
		let tray = match desktop::create_tray(desktop_tx) {
			Ok(tray) => Some(tray),
			Err(error) => {
				log::warn!("Failed to create the tray icon: {error:#}");
				None
			}
		};
		let has_tray = tray.is_some();
		let show_on_start = !hidden || !has_tray;
		if show_on_start {
			open_main_window(&workspace, has_tray, cx);
		}

		// Drain core events into the workspace, in order.
		let pump = workspace.clone();
		cx.spawn(async move |cx| {
			while let Some(event) = ui_rx.recv().await {
				if pump.update(cx, |workspace, cx| workspace.apply(event, cx)).is_err() {
					break;
				}
			}
		})
		.detach();

		let shown = workspace.clone();
		cx.spawn(async move |cx| {
			while let Some(command) = desktop_rx.recv().await {
				let _ = cx.update(|cx| match command {
					desktop::DesktopCommand::Show => show_main_window(&shown, has_tray, cx),
					desktop::DesktopCommand::Quit => cx.quit(),
				});
			}
		})
		.detach();

		cx.on_window_closed(|cx| {
			if cx.windows().is_empty() {
				cx.quit();
			}
		})
		.detach();

		let shutdown_core = core.clone();
		cx.on_app_quit(move |_| {
			let core = shutdown_core.clone();
			async move { core.shutdown().await }
		})
		.detach();
		if show_on_start {
			cx.activate(true);
		}
		std::mem::forget(tray);
	});

	runtime.shutdown_timeout(std::time::Duration::from_secs(2));
	Ok(())
}

#[cfg(test)]
mod tests {
	#[test]
	fn logging_keeps_five_previous_sessions() {
		use std::{fs, io::Write as _};
		let directory = tempfile::tempdir().unwrap();
		for session in 0..8 {
			let mut file = super::open_log(directory.path()).unwrap();
			write!(file, "session {session}").unwrap();
		}
		assert_eq!(fs::read_to_string(directory.path().join("pixeldeck-native.log")).unwrap(), "session 7");
		for index in 1..=5 {
			assert_eq!(
				fs::read_to_string(directory.path().join(format!("pixeldeck-native.log.{index}"))).unwrap(),
				format!("session {}", 7 - index)
			);
		}
		assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 6);
	}
}
