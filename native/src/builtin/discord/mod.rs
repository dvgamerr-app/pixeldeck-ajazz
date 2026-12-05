//! The Discord actions, formerly the `me.amankhanna.oadiscord` plugin
//! (<https://github.com/OpenActionPlugins/discord>). Action code is copied unchanged; this file
//! replaces the plugin's `main.rs`.

mod actions;
mod cache;
mod client;
mod oauth;
mod rpc_events;

use actions::*;
use client::schedule_reconnect;

use super::openaction::{dispatch, Action, ActionEvent, Instance, OpenActionResult};

use std::sync::OnceLock;

use serde::{Deserialize, Serialize};
use tokio::sync::RwLock;

/// Namespace of the plugin's global settings in the store.
pub const PLUGIN: &str = "me.amankhanna.oadiscord";

/// The persisted Discord configuration (client id/secret from the inspector, token from OAuth).
#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default)]
pub struct DiscordSettings {
	#[serde(rename = "clientId")]
	pub client_id: String,
	#[serde(rename = "clientSecret")]
	pub client_secret: String,
	#[serde(rename = "accessToken")]
	pub access_token: String,
	pub error: Option<String>,
}

pub fn current_settings() -> &'static RwLock<DiscordSettings> {
	static SETTINGS: OnceLock<RwLock<DiscordSettings>> = OnceLock::new();
	SETTINGS.get_or_init(|| RwLock::new(DiscordSettings::default()))
}

/// The plugin's `did_receive_global_settings`: reconnect only when the stored settings changed.
pub async fn apply_global_settings(value: serde_json::Value) {
	let settings: DiscordSettings = serde_json::from_value(value).unwrap_or_default();
	let current = current_settings().read().await;
	let changed = current.client_id != settings.client_id
		|| current.client_secret != settings.client_secret
		|| current.access_token != settings.access_token
		|| current.client_id.is_empty()
		|| current.client_secret.is_empty()
		|| current.access_token.is_empty();
	drop(current);
	if changed {
		log::info!("Global settings changed, reinitializing Discord client");
		*current_settings().write().await = settings;
		schedule_reconnect();
	}
}

/// Route an event to the action with this UUID.
pub async fn handle(uuid: &str, instance: &Instance, settings: &serde_json::Value, event: ActionEvent<'_>) -> OpenActionResult<()> {
	macro_rules! route {
		($($action:ident),* $(,)?) => {
			$(if uuid == $action::UUID {
				return dispatch(&$action, instance, settings, event).await;
			})*
		};
	}
	route!(
		ToggleMuteAction,
		ToggleDeafenAction,
		PushToMuteAction,
		PushToTalkAction,
		ToggleVoiceInputModeAction,
		ToggleVideoAction,
		ToggleScreenshareAction,
		VolumeControlAction,
		UserVolumeControlAction,
		SetAudioDeviceAction,
		TextChannelAction,
		VoiceChannelAction,
		SoundboardAction,
		NotificationsAction,
	);
	Ok(())
}
