//! Desktop integration: single instance, tray icon and launch at login.

use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::time::Duration;

use tokio::sync::mpsc;

/// Local port the running instance listens on so a second launch can hand over and exit.
const INSTANCE_PORT: u16 = 57_116;
const SHOW_MESSAGE: &[u8] = b"pixeldeck:show";

/// What the tray or a second launch asks the running app to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DesktopCommand {
	Show,
	Quit,
}

/// Change visibility without destroying the window or its editor state.
pub fn set_window_visible(window: &gpui::Window, visible: bool) -> anyhow::Result<()> {
	#[cfg(windows)]
	{
		use raw_window_handle::{HasWindowHandle, RawWindowHandle};
		use windows::Win32::Foundation::HWND;
		use windows::Win32::UI::WindowsAndMessaging::{ShowWindowAsync, SW_HIDE, SW_SHOW};

		let handle = HasWindowHandle::window_handle(window).map_err(|error| anyhow::anyhow!("Could not access the main window handle: {error}"))?;
		let RawWindowHandle::Win32(handle) = handle.as_raw() else {
			anyhow::bail!("The main window has no Win32 handle");
		};
		let hwnd = HWND(handle.hwnd.get() as *mut std::ffi::c_void);
		// SAFETY: GPUI owns this live window; the caller runs on its UI thread.
		unsafe {
			ShowWindowAsync(hwnd, if visible { SW_SHOW } else { SW_HIDE }).ok()?;
		}
		Ok(())
	}
	#[cfg(not(windows))]
	{
		let _ = (window, visible);
		anyhow::bail!("Window visibility is only supported on Windows");
	}
}

pub enum Instance {
	/// This process is the only instance; keep the listener alive.
	Primary(TcpListener),
	/// Another instance is already running.
	Secondary,
}

/// Claim the single-instance port, or ask the running instance to show itself.
/// After a restart the previous process may still be exiting, so keep trying for a few seconds.
pub fn claim_instance(restarted: bool, hidden: bool) -> std::io::Result<Instance> {
	let attempts = if restarted { 50 } else { 1 };
	for attempt in 0..attempts {
		match TcpListener::bind((Ipv4Addr::LOCALHOST, INSTANCE_PORT)) {
			Ok(listener) => return Ok(Instance::Primary(listener)),
			Err(error) if attempt + 1 == attempts => {
				if !restarted && let Ok(mut stream) = TcpStream::connect_timeout(&(Ipv4Addr::LOCALHOST, INSTANCE_PORT).into(), Duration::from_secs(1)) {
					if !hidden {
						stream.write_all(SHOW_MESSAGE)?;
					}
					return Ok(Instance::Secondary);
				}
				return Err(error);
			}
			Err(_) => std::thread::sleep(Duration::from_millis(100)),
		}
	}
	unreachable!("the loop returns on its last attempt")
}

/// Forward show requests from later launches to the app.
pub fn serve_instance(listener: TcpListener, commands: mpsc::UnboundedSender<DesktopCommand>) {
	std::thread::spawn(move || {
		for stream in listener.incoming() {
			let Ok(mut stream) = stream else { continue };
			let _ = stream.set_read_timeout(Some(Duration::from_secs(1)));
			let mut message = [0u8; 32];
			let length = stream.read(&mut message).unwrap_or(0);
			if &message[..length] == SHOW_MESSAGE && commands.send(DesktopCommand::Show).is_err() {
				return;
			}
		}
	});
}

/// The tray icon with Show and Quit. Must be created on the UI thread and kept alive.
pub fn create_tray(commands: mpsc::UnboundedSender<DesktopCommand>) -> anyhow::Result<tray_icon::TrayIcon> {
	use tray_icon::menu::{Menu, MenuEvent, MenuItem};
	use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

	let show = MenuItem::new("Show PixelDeck", true, None);
	let quit = MenuItem::new("Quit", true, None);
	let menu = Menu::new();
	menu.append(&show)?;
	menu.append(&quit)?;
	let (show_id, quit_id) = (show.id().clone(), quit.id().clone());

	let menu_commands = commands.clone();
	MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |event: MenuEvent| {
		let command = if event.id == show_id {
			DesktopCommand::Show
		} else if event.id == quit_id {
			DesktopCommand::Quit
		} else {
			return;
		};
		let _ = menu_commands.send(command);
	})));
	TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
		if let TrayIconEvent::Click {
			button: MouseButton::Left,
			button_state: MouseButtonState::Up,
			..
		} = event
		{
			let _ = commands.send(DesktopCommand::Show);
		}
	}));

	let icon = crate::render::app_icon(32);
	let icon = Icon::from_rgba(icon.into_raw(), 32, 32)?;
	Ok(TrayIconBuilder::new()
		.with_menu(Box::new(menu))
		.with_menu_on_left_click(false)
		.with_tooltip("PixelDeck — running in background")
		.with_icon(icon)
		.build()?)
}

/// Turn launch at login on or off to match the setting.
pub fn set_autolaunch(enabled: bool) -> anyhow::Result<()> {
	let executable = std::env::current_exe()?;
	let launcher = auto_launch::AutoLaunchBuilder::new()
		.set_app_name("PixelDeck")
		.set_app_path(&executable.to_string_lossy())
		.set_args(&["--hidden"])
		.build()?;
	if enabled {
		// Refresh existing entries so older installations also launch hidden.
		launcher.enable()?;
	} else if launcher.is_enabled()? {
		launcher.disable()?;
	}
	Ok(())
}
