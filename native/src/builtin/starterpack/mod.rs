//! The Starter Pack actions, formerly the `com.amansprojects.starterpack` plugin.
//! The handlers below are the plugin's `main.rs` dispatch, unchanged apart from the entry points.

mod audio;
mod compat;
mod device_brightness;
mod input_simulation;
mod live;
mod profile_pagination;
mod run_command;
mod switch_profile;
mod system_monitor;

pub use super::pixel;
pub use compat::ActionEvent;

use super::{Event, Input};
use compat::{DialPressEvent, DialRotateEvent, EventHandlerResult, EventPayload, KeyEvent, OutboundEventManager, PluginEvent};

fn plugin_event(event: &Event, ticks: i16) -> PluginEvent {
	PluginEvent {
		action: event.kind.uuid().to_owned(),
		context: event.context.clone(),
		device: event.device.clone(),
		payload: EventPayload {
			settings: event.settings.clone(),
			ticks,
		},
	}
}

pub async fn input(event: &Event, input: Input) {
	let mut outbound = OutboundEventManager;
	let result = match input {
		Input::KeyDown => key_down(plugin_event(event, 0)),
		Input::KeyUp => key_up(plugin_event(event, 0), &mut outbound).await,
		Input::DialDown => dial_down(plugin_event(event, 0)),
		Input::DialUp => dial_up(plugin_event(event, 0), &mut outbound).await,
		Input::DialRotate(ticks) => dial_rotate(plugin_event(event, ticks), &mut outbound).await,
	};
	report(event, result);
}

pub async fn will_appear(event: &Event) {
	let mut outbound = OutboundEventManager;
	report(event, sync_instance(plugin_event(event, 0), &mut outbound, InstancePhase::Appear).await);
}

pub fn will_disappear(event: &Event) {
	match event.kind.uuid() {
		audio::ACTION => audio::disappear(&event.context),
		system_monitor::ACTION => system_monitor::disappear(&event.context),
		_ => {}
	}
}

pub async fn did_receive_settings(event: &Event) {
	let mut outbound = OutboundEventManager;
	report(event, sync_instance(plugin_event(event, 0), &mut outbound, InstancePhase::Refresh).await);
}

fn report(event: &Event, result: EventHandlerResult) {
	if let Err(error) = result {
		log::warn!("{} action failed: {error:#}", event.kind.uuid());
	}
}

fn key_down(event: KeyEvent) -> EventHandlerResult {
	match event.action.as_str() {
		"com.amansprojects.starterpack.runcommand" => run_command::down_up("down", event),
		"com.amansprojects.starterpack.inputsimulation" => {
			tokio::spawn(async move {
				if let Err(error) = input_simulation::down_up("down", event).await {
					log::warn!("Input simulation failed: {error:#}");
				}
			});
			Ok(())
		}
		_ => Ok(()),
	}
}

async fn key_up(event: KeyEvent, outbound: &mut OutboundEventManager) -> EventHandlerResult {
	match event.action.as_str() {
		"com.amansprojects.starterpack.runcommand" => run_command::down_up("up", event),
		"com.amansprojects.starterpack.inputsimulation" => input_simulation::down_up("up", event).await,
		"com.amansprojects.starterpack.switchprofile" => switch_profile::key_up(event, outbound).await,
		"com.amansprojects.starterpack.devicebrightness" => device_brightness::up(event, outbound).await,
		_ => Ok(()),
	}
}

fn dial_down(event: DialPressEvent) -> EventHandlerResult {
	match event.action.as_str() {
		"com.amansprojects.starterpack.runcommand" => run_command::down_up("down", event),
		"com.amansprojects.starterpack.inputsimulation" => {
			tokio::spawn(async move {
				if let Err(error) = input_simulation::down_up("down", event).await {
					log::warn!("Input simulation failed: {error:#}");
				}
			});
			Ok(())
		}
		_ => Ok(()),
	}
}

async fn dial_up(event: DialPressEvent, outbound: &mut OutboundEventManager) -> EventHandlerResult {
	match event.action.as_str() {
		"com.amansprojects.starterpack.runcommand" => run_command::down_up("up", event),
		"com.amansprojects.starterpack.inputsimulation" => input_simulation::down_up("up", event).await,
		"com.amansprojects.starterpack.devicebrightness" => device_brightness::up(event, outbound).await,
		"com.amansprojects.starterpack.systemvolume" => audio::press_device(event, outbound).await,
		_ => Ok(()),
	}
}

async fn dial_rotate(event: DialRotateEvent, outbound: &mut OutboundEventManager) -> EventHandlerResult {
	match event.action.as_str() {
		profile_pagination::ACTION => profile_pagination::rotate(event, outbound).await,
		"com.amansprojects.starterpack.runcommand" => run_command::rotate(event),
		"com.amansprojects.starterpack.inputsimulation" => input_simulation::rotate(event).await,
		"com.amansprojects.starterpack.devicebrightness" => device_brightness::rotate(event, outbound).await,
		"com.amansprojects.starterpack.systemvolume" => audio::rotate_volume(event, outbound).await,
		_ => Ok(()),
	}
}

#[derive(Clone, Copy)]
enum InstancePhase {
	Appear,
	Refresh,
}

async fn sync_instance(event: PluginEvent, outbound: &mut OutboundEventManager, phase: InstancePhase) -> EventHandlerResult {
	let PluginEvent { action, context, payload, .. } = event;
	match (action.as_str(), phase) {
		(audio::ACTION, InstancePhase::Appear) => audio::appear(context, outbound).await,
		(audio::ACTION, InstancePhase::Refresh) => audio::refresh(context, outbound).await,
		(profile_pagination::ACTION, InstancePhase::Appear) => profile_pagination::appear(context, payload.settings, outbound).await,
		(profile_pagination::ACTION, InstancePhase::Refresh) => profile_pagination::refresh(context, payload.settings, outbound).await,
		(system_monitor::ACTION, InstancePhase::Appear) => system_monitor::appear(context, payload.settings, outbound).await,
		(system_monitor::ACTION, InstancePhase::Refresh) => system_monitor::refresh(context, payload.settings, outbound).await,
		_ => Ok(()),
	}
}
