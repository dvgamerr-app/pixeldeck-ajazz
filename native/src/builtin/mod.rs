//! The built-in actions and the glue that drives them from the core.

mod discord;
pub mod openaction;
pub mod pixel;
mod starterpack;
mod svg_text;
mod widgets;

use crate::model::{ActionKind, Controller};

pub use discord::{apply_global_settings as apply_discord_settings, PLUGIN as DISCORD_PLUGIN};
pub use openaction::HostCommand;

use openaction::ActionEvent;
use std::sync::Arc;

/// Input on a slot, as the plugins received it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Input {
	KeyDown,
	KeyUp,
	DialDown,
	DialUp,
	DialRotate(i16),
}

/// Everything an action handler is told about an instance.
#[derive(Debug, Clone)]
pub struct Event {
	pub kind: ActionKind,
	pub context: String,
	pub device: String,
	pub settings: serde_json::Value,
	/// The instance's current state index.
	pub state: u16,
}

impl Event {
	fn instance(&self) -> openaction::Instance {
		openaction::Instance::new(self.context.clone(), self.kind.uuid().to_owned(), self.state)
	}

	/// The registered instance (so actions see one shared object), or a fresh one.
	fn live(&self) -> Arc<openaction::Instance> {
		openaction::live(&self.context, self.state).unwrap_or_else(|| Arc::new(self.instance()))
	}
}

/// The context string the plugins saw: `device.profile.controller.position.index`.
/// Profile Pagination reads the profile back out of it, so the format is behaviour.
pub fn context_string(device: &str, profile: &str, controller: Controller, position: u8, index: u16) -> String {
	format!("{device}.{profile}.{controller:?}.{position}.{index}")
}

fn is_starterpack(kind: ActionKind) -> bool {
	kind.uuid().starts_with("com.amansprojects.starterpack.")
}

fn is_widget(kind: ActionKind) -> bool {
	kind.uuid().starts_with("com.dvgamerr.widgets.")
}

fn is_discord(kind: ActionKind) -> bool {
	kind.uuid().starts_with("me.amankhanna.oadiscord.")
}

async fn discord_event(event: &Event, action_event: ActionEvent<'_>) {
	let instance = event.live();
	if let Err(error) = discord::handle(event.kind.uuid(), &instance, &event.settings, action_event).await {
		log::warn!("{} action failed: {error:#}", event.kind.uuid());
	}
}

pub async fn input(event: &Event, input: Input) {
	if is_starterpack(event.kind) {
		starterpack::input(event, input).await;
	} else if is_widget(event.kind) && matches!(input, Input::KeyUp | Input::DialUp) {
		widgets::key_up(event).await;
	} else if is_discord(event.kind) {
		let action_event = match input {
			Input::KeyDown => ActionEvent::KeyDown,
			Input::KeyUp => ActionEvent::KeyUp,
			Input::DialDown => ActionEvent::DialDown,
			Input::DialUp => ActionEvent::DialUp,
			Input::DialRotate(ticks) => ActionEvent::DialRotate(ticks),
		};
		discord_event(event, action_event).await;
	}
}

pub async fn will_appear(event: &Event) {
	openaction::register(event.instance());
	if is_starterpack(event.kind) {
		starterpack::will_appear(event).await;
	} else if is_widget(event.kind) {
		widgets::will_appear(event).await;
	} else if is_discord(event.kind) {
		discord_event(event, ActionEvent::WillAppear).await;
	}
}

pub async fn will_disappear(event: &Event) {
	if is_starterpack(event.kind) {
		starterpack::will_disappear(event);
	} else if is_widget(event.kind) {
		widgets::will_disappear(event);
	} else if is_discord(event.kind) {
		discord_event(event, ActionEvent::WillDisappear).await;
	}
	openaction::unregister(&event.context);
}

pub async fn did_receive_settings(event: &Event) {
	if is_starterpack(event.kind) {
		starterpack::did_receive_settings(event).await;
	} else if is_widget(event.kind) {
		widgets::did_receive_settings(event).await;
	} else if is_discord(event.kind) {
		discord_event(event, ActionEvent::DidReceiveSettings).await;
	}
}

/// The inspector opened for this instance (Discord actions then send their option lists).
pub async fn inspector_appeared(event: &Event) {
	if is_discord(event.kind) {
		discord_event(event, ActionEvent::InspectorDidAppear).await;
	}
}

/// A message from the inspector to the action (Discord channel lookups).
pub async fn send_to_plugin(event: &Event, payload: &serde_json::Value) {
	if is_discord(event.kind) {
		discord_event(event, ActionEvent::SendToPlugin(payload)).await;
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn context_string_keeps_the_profile_in_the_second_field() {
		let context = context_string("sd-1", "Work", Controller::Encoder, 2, 0);
		assert_eq!(context, "sd-1.Work.Encoder.2.0");
		assert_eq!(context.split('.').nth(1), Some("Work"));
	}

	#[test]
	fn every_action_belongs_to_exactly_one_group() {
		for kind in ActionKind::ALL {
			let groups = [kind.has_children(), is_starterpack(kind), is_widget(kind), is_discord(kind)];
			assert_eq!(groups.iter().filter(|&&group| group).count(), 1, "{kind:?}");
		}
	}
}
