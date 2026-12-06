//! Plain data types shared by the store, the device loop, the actions and the UI.

use serde::{Deserialize, Serialize};

/// The two kinds of slots a device exposes. Touch-strip zones and knobs share `Encoder`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Controller {
	Keypad,
	Encoder,
}

/// What the app knows about a connected device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceInfo {
	pub id: String,
	pub name: String,
	pub rows: u8,
	pub columns: u8,
	pub encoders: u8,
	/// Size of the boot logo the device accepts, if it has one.
	pub startup_image: Option<(u32, u32)>,
}

impl DeviceInfo {
	pub fn key_count(&self) -> usize {
		usize::from(self.rows) * usize::from(self.columns)
	}
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Alignment {
	Top,
	#[default]
	Middle,
	Bottom,
}

/// How one state of an action looks on its key.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ActionState {
	/// Path to an image file or a `data:` URL. Empty means the action's default icon.
	pub image: String,
	pub text: String,
	pub show: bool,
	/// `#RRGGBB`.
	pub colour: String,
	pub alignment: Alignment,
	pub family: String,
	pub bold: bool,
	pub italic: bool,
	pub size: u16,
	pub underline: bool,
}

impl Default for ActionState {
	fn default() -> Self {
		Self {
			image: String::new(),
			text: String::new(),
			show: true,
			colour: "#FFFFFF".to_owned(),
			alignment: Alignment::Middle,
			family: "Pixeloid Sans".to_owned(),
			bold: false,
			italic: false,
			size: 16,
			underline: false,
		}
	}
}

/// Static description of a built-in action (what a plugin manifest used to say).
pub struct ActionSpec {
	pub name: &'static str,
	pub tooltip: &'static str,
	pub controllers: &'static [Controller],
	/// Library and default key icon: SVG or PNG bytes.
	pub icon: &'static [u8],
	/// Whether a fresh instance shows its title.
	pub show_title: bool,
	/// Whether it may be nested in a Multi or Toggle Action.
	pub nestable: bool,
	/// Default image per state when it differs from `icon` (Discord toggles).
	pub state_icons: &'static [&'static [u8]],
}

const KEYPAD: &[Controller] = &[Controller::Keypad];
const ENCODER: &[Controller] = &[Controller::Encoder];
const BOTH: &[Controller] = &[Controller::Keypad, Controller::Encoder];

/// The built-in actions. The string form (the original action UUID) is what profiles store.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ActionKind {
	#[serde(rename = "opendeck.multiaction")]
	Multi,
	#[serde(rename = "opendeck.toggleaction")]
	Toggle,
	#[serde(rename = "com.amansprojects.starterpack.runcommand")]
	RunCommand,
	#[serde(rename = "com.amansprojects.starterpack.inputsimulation")]
	InputSimulation,
	#[serde(rename = "com.amansprojects.starterpack.switchprofile")]
	SwitchProfile,
	#[serde(rename = "com.amansprojects.starterpack.profilepagination")]
	ProfilePagination,
	#[serde(rename = "com.amansprojects.starterpack.devicebrightness")]
	DeviceBrightness,
	#[serde(rename = "com.amansprojects.starterpack.systemmonitor")]
	SystemMonitor,
	#[serde(rename = "com.amansprojects.starterpack.systemvolume")]
	SystemVolume,
	#[serde(rename = "com.dvgamerr.widgets.gold-price")]
	GoldPrice,
	#[serde(rename = "com.dvgamerr.widgets.currency-rate")]
	CurrencyRate,
	#[serde(rename = "com.dvgamerr.widgets.stock-price")]
	StockPrice,
	#[serde(rename = "com.dvgamerr.widgets.air-quality")]
	AirQuality,
	#[serde(rename = "com.dvgamerr.widgets.powershell")]
	PowerShell,
	#[serde(rename = "com.dvgamerr.widgets.weather")]
	Weather,
	#[serde(rename = "com.dvgamerr.widgets.work-hours")]
	WorkHours,
	#[serde(rename = "com.dvgamerr.widgets.ai-limit-usage", alias = "com.dvgamerr.widgets.token-usage")]
	AiLimitUsage,
	#[serde(rename = "me.amankhanna.oadiscord.togglemute")]
	DiscordMute,
	#[serde(rename = "me.amankhanna.oadiscord.toggledeafen")]
	DiscordDeafen,
	#[serde(rename = "me.amankhanna.oadiscord.pushtomute")]
	DiscordPushToMute,
	#[serde(rename = "me.amankhanna.oadiscord.pushtotalk")]
	DiscordPushToTalk,
	#[serde(rename = "me.amankhanna.oadiscord.togglevoiceinputmode")]
	DiscordVoiceInputMode,
	#[serde(rename = "me.amankhanna.oadiscord.togglevideo")]
	DiscordVideo,
	#[serde(rename = "me.amankhanna.oadiscord.togglescreenshare")]
	DiscordScreenShare,
	#[serde(rename = "me.amankhanna.oadiscord.volumecontrol")]
	DiscordVolume,
	#[serde(rename = "me.amankhanna.oadiscord.uservolumecontrol")]
	DiscordUserVolume,
	#[serde(rename = "me.amankhanna.oadiscord.setaudiodevice")]
	DiscordAudioDevice,
	#[serde(rename = "me.amankhanna.oadiscord.textchannel")]
	DiscordTextChannel,
	#[serde(rename = "me.amankhanna.oadiscord.voicechannel")]
	DiscordVoiceChannel,
	#[serde(rename = "me.amankhanna.oadiscord.soundboard")]
	DiscordSoundboard,
	#[serde(rename = "me.amankhanna.oadiscord.notifications")]
	DiscordNotifications,
	// Keep retired action IDs readable so existing profiles still load.
	#[serde(rename = "com.microsoft.teams.mute")]
	TeamsMute,
	#[serde(rename = "com.microsoft.teams.camera")]
	TeamsCamera,
	#[serde(rename = "com.microsoft.teams.blur")]
	TeamsBlur,
	#[serde(rename = "com.microsoft.teams.hand")]
	TeamsHand,
	#[serde(rename = "com.microsoft.teams.leave")]
	TeamsLeave,
	#[serde(rename = "com.microsoft.teams.reaction")]
	TeamsReaction,
	#[serde(rename = "com.microsoft.teams.chat")]
	TeamsChat,
}

impl ActionKind {
	pub const ALL: [ActionKind; 31] = [
		ActionKind::Multi,
		ActionKind::Toggle,
		ActionKind::RunCommand,
		ActionKind::InputSimulation,
		ActionKind::SwitchProfile,
		ActionKind::ProfilePagination,
		ActionKind::DeviceBrightness,
		ActionKind::SystemMonitor,
		ActionKind::SystemVolume,
		ActionKind::GoldPrice,
		ActionKind::CurrencyRate,
		ActionKind::StockPrice,
		ActionKind::AirQuality,
		ActionKind::PowerShell,
		ActionKind::Weather,
		ActionKind::WorkHours,
		ActionKind::AiLimitUsage,
		ActionKind::DiscordMute,
		ActionKind::DiscordDeafen,
		ActionKind::DiscordPushToMute,
		ActionKind::DiscordPushToTalk,
		ActionKind::DiscordVoiceInputMode,
		ActionKind::DiscordVideo,
		ActionKind::DiscordScreenShare,
		ActionKind::DiscordVolume,
		ActionKind::DiscordUserVolume,
		ActionKind::DiscordAudioDevice,
		ActionKind::DiscordTextChannel,
		ActionKind::DiscordVoiceChannel,
		ActionKind::DiscordSoundboard,
		ActionKind::DiscordNotifications,
	];

	pub fn spec(self) -> &'static ActionSpec {
		macro_rules! spec {
			($name:literal, $tooltip:literal, $controllers:expr, $icon:literal, $show:literal, $nestable:literal) => {
				&ActionSpec {
					name: $name,
					tooltip: $tooltip,
					controllers: $controllers,
					icon: include_bytes!(concat!("../assets/", $icon)),
					show_title: $show,
					nestable: $nestable,
					state_icons: &[],
				}
			};
			($name:literal, $tooltip:literal, $controllers:expr, [$first:literal $(, $rest:literal)*], $nestable:literal) => {
				&ActionSpec {
					name: $name,
					tooltip: $tooltip,
					controllers: $controllers,
					icon: include_bytes!(concat!("../assets/", $first)),
					show_title: true,
					nestable: $nestable,
					state_icons: &[include_bytes!(concat!("../assets/", $first)) $(, include_bytes!(concat!("../assets/", $rest)))*],
				}
			};
		}
		match self {
			ActionKind::Multi => spec!("Multi Action", "Execute multiple actions", KEYPAD, "multi-action.png", true, false),
			ActionKind::Toggle => spec!("Toggle Action", "Cycle through multiple actions", KEYPAD, "toggle-action.png", true, false),
			ActionKind::RunCommand => spec!("Run Command", "Run a command", BOTH, "icons/runCommand.svg", true, true),
			ActionKind::InputSimulation => spec!("Input Simulation", "Simulate mouse or keyboard input", BOTH, "icons/inputSimulation.svg", true, true),
			ActionKind::SwitchProfile => spec!("Switch Profile", "Switch the selected profile", KEYPAD, "icons/switchProfile.svg", true, true),
			ActionKind::ProfilePagination => spec!(
				"Profile Pagination",
				"Turn the dial to switch between selected profile pages",
				ENCODER,
				"icons/switchProfile.svg",
				false,
				false
			),
			ActionKind::DeviceBrightness => spec!("Device Brightness", "Change the device brightness", BOTH, "icons/deviceBrightness.svg", true, true),
			ActionKind::SystemMonitor => spec!("System Monitor", "Realtime CPU, GPU, memory, and temperature monitor", ENCODER, "icons/systemMonitor.svg", false, false),
			ActionKind::SystemVolume => spec!(
				"Volume + Sound Device",
				"Turn for volume, press for next output, double-press for previous output",
				ENCODER,
				"icons/systemVolume.svg",
				false,
				false
			),
			ActionKind::GoldPrice => spec!("Gold Price", "YLG spot gold price in USD or THB", KEYPAD, "icons/widgets-gold.svg", false, false),
			ActionKind::CurrencyRate => spec!("Currency Rate", "Yahoo Finance currency exchange rate", KEYPAD, "icons/widgets-currency.svg", false, false),
			ActionKind::StockPrice => spec!("Stock Price", "Stock price and position profit/loss", KEYPAD, "icons/widgets-stock.svg", false, false),
			ActionKind::AirQuality => spec!("Air Quality", "US AQI from an IQAir location page", KEYPAD, "icons/widgets-air.svg", false, false),
			ActionKind::PowerShell => spec!("PowerShell", "Run a bundled PowerShell script", KEYPAD, "icons/widgets-powershell.svg", false, false),
			ActionKind::Weather => spec!("Weather", "Current weather from Open-Meteo", KEYPAD, "icons/widgets-weather.svg", false, false),
			ActionKind::WorkHours => spec!("Work Hours Clock", "Clock and weekday work-hours progress", KEYPAD, "icons/widgets-work.svg", false, false),
			ActionKind::AiLimitUsage => spec!(
				"AI Usage",
				"Codex and Claude quotas together, with remaining percentages and reset timers",
				ENCODER,
				"icons/ai-usage.svg",
				false,
				false
			),
			ActionKind::DiscordMute => spec!("Toggle Mute", "Mute and unmute yourself", KEYPAD, ["icons/discord/mute_0.svg", "icons/discord/mute_1.svg"], true),
			ActionKind::DiscordDeafen => spec!(
				"Toggle Deafen",
				"Deafen and undeafen yourself",
				KEYPAD,
				["icons/discord/deafen_0.svg", "icons/discord/deafen_1.svg"],
				true
			),
			ActionKind::DiscordPushToMute => spec!(
				"Push to Mute",
				"Mute and unmute yourself by holding down a key",
				KEYPAD,
				["icons/discord/pushtomute_0.svg", "icons/discord/pushtomute_1.svg"],
				false
			),
			ActionKind::DiscordPushToTalk => spec!(
				"Push to Talk",
				"Unmute and mute yourself by holding down a key",
				KEYPAD,
				["icons/discord/pushtotalk_0.svg", "icons/discord/pushtotalk_1.svg"],
				false
			),
			ActionKind::DiscordVoiceInputMode => spec!(
				"Toggle Voice Input Mode",
				"Switch between the Push to Talk and Voice Activity voice input modes",
				KEYPAD,
				["icons/discord/ptttoggle_0.svg", "icons/discord/ptttoggle_1.svg"],
				true
			),
			ActionKind::DiscordVideo => spec!(
				"Toggle Video",
				"Start or stop streaming video in the current voice call",
				KEYPAD,
				["icons/discord/video_0.svg", "icons/discord/video_1.svg"],
				true
			),
			ActionKind::DiscordScreenShare => spec!(
				"Toggle Screen Share",
				"Start or stop screen sharing in the current voice call",
				KEYPAD,
				["icons/discord/stream_0.svg", "icons/discord/stream_1.svg"],
				true
			),
			ActionKind::DiscordVolume => spec!(
				"Volume Control",
				"Control the volume levels of audio input and output devices",
				BOTH,
				["icons/discord/volumeControl.svg"],
				true
			),
			ActionKind::DiscordUserVolume => spec!(
				"User Volume Control",
				"Control the output volume level of another user",
				BOTH,
				["icons/discord/userVolumeControl.svg"],
				true
			),
			ActionKind::DiscordAudioDevice => spec!(
				"Set Audio Device",
				"Set the audio input and output devices used in voice calls",
				KEYPAD,
				["icons/discord/headphonesAndMicrophone.svg"],
				true
			),
			ActionKind::DiscordTextChannel => spec!("Text Channel", "Jump to a specific text channel", KEYPAD, ["icons/discord/textchannel.svg"], true),
			ActionKind::DiscordVoiceChannel => spec!(
				"Voice Channel",
				"Join or leave a specific voice channel",
				KEYPAD,
				["icons/discord/voicechannel_0.svg", "icons/discord/voicechannel_1.svg"],
				true
			),
			ActionKind::DiscordSoundboard => spec!(
				"Soundboard",
				"Play a sound from the soundboard in the current voice call",
				KEYPAD,
				["icons/discord/soundboard.svg"],
				true
			),
			ActionKind::DiscordNotifications => spec!(
				"Notifications",
				"Receive notifications and surface them in the Discord app",
				KEYPAD,
				["icons/discord/notifications.svg"],
				true
			),
			ActionKind::TeamsMute | ActionKind::TeamsCamera | ActionKind::TeamsBlur | ActionKind::TeamsHand | ActionKind::TeamsLeave | ActionKind::TeamsReaction | ActionKind::TeamsChat => spec!(
				"Teams (removed)",
				"Microsoft Teams integration is no longer available. Replace or remove this action.",
				KEYPAD,
				"alert.png",
				true,
				false
			),
		}
	}

	pub fn name(self) -> &'static str {
		self.spec().name
	}

	pub fn tooltip(self) -> &'static str {
		self.spec().tooltip
	}

	pub fn controllers(self) -> &'static [Controller] {
		self.spec().controllers
	}

	/// The original action UUID.
	pub fn uuid(self) -> &'static str {
		match self {
			ActionKind::Multi => "opendeck.multiaction",
			ActionKind::Toggle => "opendeck.toggleaction",
			ActionKind::RunCommand => "com.amansprojects.starterpack.runcommand",
			ActionKind::InputSimulation => "com.amansprojects.starterpack.inputsimulation",
			ActionKind::SwitchProfile => "com.amansprojects.starterpack.switchprofile",
			ActionKind::ProfilePagination => "com.amansprojects.starterpack.profilepagination",
			ActionKind::DeviceBrightness => "com.amansprojects.starterpack.devicebrightness",
			ActionKind::SystemMonitor => "com.amansprojects.starterpack.systemmonitor",
			ActionKind::SystemVolume => "com.amansprojects.starterpack.systemvolume",
			ActionKind::GoldPrice => "com.dvgamerr.widgets.gold-price",
			ActionKind::CurrencyRate => "com.dvgamerr.widgets.currency-rate",
			ActionKind::StockPrice => "com.dvgamerr.widgets.stock-price",
			ActionKind::AirQuality => "com.dvgamerr.widgets.air-quality",
			ActionKind::PowerShell => "com.dvgamerr.widgets.powershell",
			ActionKind::Weather => "com.dvgamerr.widgets.weather",
			ActionKind::WorkHours => "com.dvgamerr.widgets.work-hours",
			ActionKind::AiLimitUsage => "com.dvgamerr.widgets.ai-limit-usage",
			ActionKind::DiscordMute => "me.amankhanna.oadiscord.togglemute",
			ActionKind::DiscordDeafen => "me.amankhanna.oadiscord.toggledeafen",
			ActionKind::DiscordPushToMute => "me.amankhanna.oadiscord.pushtomute",
			ActionKind::DiscordPushToTalk => "me.amankhanna.oadiscord.pushtotalk",
			ActionKind::DiscordVoiceInputMode => "me.amankhanna.oadiscord.togglevoiceinputmode",
			ActionKind::DiscordVideo => "me.amankhanna.oadiscord.togglevideo",
			ActionKind::DiscordScreenShare => "me.amankhanna.oadiscord.togglescreenshare",
			ActionKind::DiscordVolume => "me.amankhanna.oadiscord.volumecontrol",
			ActionKind::DiscordUserVolume => "me.amankhanna.oadiscord.uservolumecontrol",
			ActionKind::DiscordAudioDevice => "me.amankhanna.oadiscord.setaudiodevice",
			ActionKind::DiscordTextChannel => "me.amankhanna.oadiscord.textchannel",
			ActionKind::DiscordVoiceChannel => "me.amankhanna.oadiscord.voicechannel",
			ActionKind::DiscordSoundboard => "me.amankhanna.oadiscord.soundboard",
			ActionKind::DiscordNotifications => "me.amankhanna.oadiscord.notifications",
			ActionKind::TeamsMute => "com.microsoft.teams.mute",
			ActionKind::TeamsCamera => "com.microsoft.teams.camera",
			ActionKind::TeamsBlur => "com.microsoft.teams.blur",
			ActionKind::TeamsHand => "com.microsoft.teams.hand",
			ActionKind::TeamsLeave => "com.microsoft.teams.leave",
			ActionKind::TeamsReaction => "com.microsoft.teams.reaction",
			ActionKind::TeamsChat => "com.microsoft.teams.chat",
		}
	}

	/// Number of visual states a fresh instance starts with.
	pub fn state_count(self) -> usize {
		match self {
			ActionKind::Toggle => 2,
			_ => self.spec().state_icons.len().max(1),
		}
	}

	/// Multi and Toggle advance their own state; the generic two-state flip must not run for them.
	pub fn disable_automatic_states(self) -> bool {
		// Discord controls its state; retired Teams actions stay inert.
		self.has_children() || self.uuid().starts_with("me.amankhanna.oadiscord.") || self.uuid().starts_with("com.microsoft.teams.")
	}

	pub fn has_children(self) -> bool {
		matches!(self, ActionKind::Multi | ActionKind::Toggle)
	}

	pub fn supported_in_multi_actions(self) -> bool {
		self.spec().nestable
	}
}

/// An action placed on a slot.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActionInstance {
	pub kind: ActionKind,
	pub states: Vec<ActionState>,
	#[serde(default)]
	pub current_state: u16,
	#[serde(default)]
	pub settings: serde_json::Value,
	/// Only Multi and Toggle actions have children.
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub children: Vec<ActionInstance>,
}

impl ActionInstance {
	pub fn new(kind: ActionKind) -> Self {
		Self {
			kind,
			states: vec![
				ActionState {
					show: kind.spec().show_title,
					..ActionState::default()
				};
				kind.state_count()
			],
			current_state: 0,
			settings: crate::forms::defaults(kind),
			children: Vec::new(),
		}
	}

	pub fn state(&self) -> Option<&ActionState> {
		self.states.get(usize::from(self.current_state))
	}

	pub fn visual(&self) -> &Self {
		if self.kind == ActionKind::Toggle {
			self.children.get(usize::from(self.current_state)).unwrap_or(self)
		} else {
			self
		}
	}

	/// The flip every two-state action gets on key up unless it manages its own state.
	pub fn advance_automatic_state(&mut self) {
		if self.states.len() == 2 && !self.kind.disable_automatic_states() {
			self.current_state = (self.current_state + 1) % 2;
		}
	}
}

/// One page of slots for one device.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Profile {
	pub keys: Vec<Option<ActionInstance>>,
	pub sliders: Vec<Option<ActionInstance>>,
}

impl Profile {
	pub fn for_device(device: &DeviceInfo) -> Self {
		let mut profile = Self::default();
		profile.fit(device);
		profile
	}

	/// Grow or shrink the slot lists to the device's layout.
	pub fn fit(&mut self, device: &DeviceInfo) {
		self.keys.resize(device.key_count(), None);
		self.sliders.resize(usize::from(device.encoders), None);
	}

	pub fn slots(&self, controller: Controller) -> &[Option<ActionInstance>] {
		match controller {
			Controller::Keypad => &self.keys,
			Controller::Encoder => &self.sliders,
		}
	}

	pub fn slots_mut(&mut self, controller: Controller) -> &mut Vec<Option<ActionInstance>> {
		match controller {
			Controller::Keypad => &mut self.keys,
			Controller::Encoder => &mut self.sliders,
		}
	}

	pub fn slot_mut(&mut self, controller: Controller, position: u8) -> Option<&mut Option<ActionInstance>> {
		self.slots_mut(controller).get_mut(usize::from(position))
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	fn akp05e() -> DeviceInfo {
		DeviceInfo {
			id: "sd-test".to_owned(),
			name: "Ajazz AKP05E_552A".to_owned(),
			rows: 2,
			columns: 5,
			encoders: 4,
			startup_image: Some((810, 470)),
		}
	}

	#[test]
	fn profile_fits_akp05e_layout() {
		let profile = Profile::for_device(&akp05e());
		assert_eq!(profile.keys.len(), 10);
		assert_eq!(profile.sliders.len(), 4);
	}

	#[test]
	fn two_state_action_flips_unless_it_manages_its_state() {
		let mut toggle = ActionInstance::new(ActionKind::Toggle);
		toggle.advance_automatic_state();
		assert_eq!(toggle.current_state, 0, "Toggle advances its own state");
		for kind in [ActionKind::RunCommand, ActionKind::SwitchProfile, ActionKind::SystemVolume] {
			toggle.children.push(ActionInstance::new(kind));
		}
		toggle.current_state = 2;
		assert_eq!(toggle.visual().kind, ActionKind::SystemVolume);
	}

	#[test]
	fn stored_name_is_the_original_uuid() {
		for kind in ActionKind::ALL {
			assert_eq!(serde_json::to_value(kind).unwrap(), serde_json::Value::String(kind.uuid().to_owned()));
		}
	}

	#[test]
	fn action_kind_round_trips_through_json() {
		for kind in ActionKind::ALL {
			let json = serde_json::to_string(&kind).unwrap();
			assert_eq!(serde_json::from_str::<ActionKind>(&json).unwrap(), kind);
		}
	}

	#[test]
	fn profile_round_trips_through_json() {
		let mut profile = Profile::for_device(&akp05e());
		let mut multi = ActionInstance::new(ActionKind::Multi);
		multi.children.push(ActionInstance::new(ActionKind::Toggle));
		profile.keys[3] = Some(multi);
		let json = serde_json::to_string(&profile).unwrap();
		assert_eq!(serde_json::from_str::<Profile>(&json).unwrap(), profile);
	}
}
