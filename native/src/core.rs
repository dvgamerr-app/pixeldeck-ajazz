//! The app's state machine: devices, their selected profiles, input handling, action lifecycle,
//! rendering. Runs on Tokio. The UI sends commands and receives `Snapshot`s, in order, on one channel.

use crate::actions::{self, InputEvent, LeafRunner};
use crate::apps::{self, ApplicationProfiles};
use crate::builtin::{self, Event as ActionEvent, HostCommand};
use crate::device::{DeviceEvent, DeviceManager, SlotImage};
use crate::model::{ActionInstance, ActionKind, Controller, DeviceInfo, Profile};
use crate::render::{Overlay, Renderer};
use crate::store::{Settings, Store, DEFAULT_PROFILE};

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use ajazz_sdk::Event;
use image::RgbaImage;
use tokio::sync::{mpsc, Mutex};

const DEVICE_SCAN_INTERVAL: Duration = Duration::from_secs(10);
/// How long the ok/alert overlay stays on a key, as in the original.
const OVERLAY_DURATION: Duration = Duration::from_millis(1500);

/// Everything the UI needs to draw one device.
#[derive(Clone)]
pub struct Snapshot {
	pub info: DeviceInfo,
	pub profile_id: String,
	pub profiles: Vec<String>,
	pub profile: Profile,
	pub keys: Vec<Arc<RgbaImage>>,
	pub sliders: Vec<Arc<RgbaImage>>,
}

pub enum UiEvent {
	Device(Box<Snapshot>),
	DeviceRemoved(String),
	Settings(Settings),
	/// Applications seen in the foreground, and the application-to-profile mapping.
	Applications {
		seen: Vec<String>,
		profiles: ApplicationProfiles,
	},
	/// An action sent new data to its inspector.
	InspectorData,
	/// A plugin's global settings (Discord connection details).
	GlobalSettings {
		plugin: &'static str,
		value: serde_json::Value,
	},
	Error(String),
}

/// Where an instance lives, plus what its handler last saw.
#[derive(Clone, PartialEq)]
struct Visible {
	kind: ActionKind,
	settings: serde_json::Value,
	controller: Controller,
	position: u8,
	/// 0 for the slot itself, `n + 1` for child `n`.
	index: u16,
	state: u16,
}

#[derive(Clone, Copy, PartialEq)]
enum Flash {
	Ok,
	Alert,
}

struct Session {
	generation: Arc<()>,
	info: DeviceInfo,
	profile_id: String,
	profile: Profile,
	pressed: HashSet<(Controller, u8)>,
	/// Instances whose handlers have seen `will_appear`, by context.
	visible: HashMap<String, Visible>,
	/// Ok/alert overlays and the generation that set them, by slot.
	flashes: HashMap<(Controller, u8), (Flash, u64)>,
	images: HashMap<(Controller, u8), Arc<RgbaImage>>,
}

enum Lifecycle {
	Appear(ActionEvent),
	Disappear(ActionEvent),
	Settings(ActionEvent),
}

/// Calls the built-in action for an instance on a slot.
struct BuiltinRunner<'a> {
	device: &'a str,
	profile: &'a str,
	controller: Controller,
	position: u8,
}

impl LeafRunner for BuiltinRunner<'_> {
	async fn run(&self, index: u16, instance: &mut ActionInstance, event: InputEvent) {
		let event_for = ActionEvent {
			kind: instance.kind,
			context: builtin::context_string(self.device, self.profile, self.controller, self.position, index),
			device: self.device.to_owned(),
			settings: instance.settings.clone(),
			state: instance.current_state,
		};
		builtin::input(&event_for, event).await;
	}
}

/// Every instance of a profile with its context.
fn collect_visible(device: &str, profile_id: &str, profile: &Profile) -> HashMap<String, Visible> {
	let mut visible = HashMap::new();
	for controller in [Controller::Keypad, Controller::Encoder] {
		for (position, slot) in profile.slots(controller).iter().enumerate() {
			let Some(instance) = slot else { continue };
			let position = position as u8;
			let mut add = |index: u16, instance: &ActionInstance| {
				visible.insert(
					builtin::context_string(device, profile_id, controller, position, index),
					Visible {
						kind: instance.kind,
						settings: instance.settings.clone(),
						controller,
						position,
						index,
						state: instance.current_state,
					},
				);
			};
			add(0, instance);
			for (child, nested) in instance.children.iter().enumerate() {
				add(u16::try_from(child + 1).unwrap_or(u16::MAX), nested);
			}
		}
	}
	visible
}

/// Diff what handlers saw against the profile now: disappear first, then appear and settings.
fn lifecycle_changes(device: &str, before: &HashMap<String, Visible>, after: &HashMap<String, Visible>) -> Vec<Lifecycle> {
	let event = |context: &str, visible: &Visible| ActionEvent {
		kind: visible.kind,
		context: context.to_owned(),
		device: device.to_owned(),
		settings: visible.settings.clone(),
		state: visible.state,
	};
	let mut changes = Vec::new();
	for (context, old) in before {
		if after.get(context).is_none_or(|new| new.kind != old.kind) {
			changes.push(Lifecycle::Disappear(event(context, old)));
		}
	}
	for (context, new) in after {
		match before.get(context) {
			Some(old) if old.kind == new.kind => {
				if old.settings != new.settings {
					changes.push(Lifecycle::Settings(event(context, new)));
				}
			}
			_ => changes.push(Lifecycle::Appear(event(context, new))),
		}
	}
	changes
}

async fn run_lifecycle(changes: Vec<Lifecycle>) {
	for change in changes {
		match change {
			Lifecycle::Appear(event) => builtin::will_appear(&event).await,
			Lifecycle::Disappear(event) => builtin::will_disappear(&event).await,
			Lifecycle::Settings(event) => builtin::did_receive_settings(&event).await,
		}
	}
}

fn instance_at<'a>(profile: &'a mut Profile, visible: &Visible) -> Option<&'a mut ActionInstance> {
	let instance = profile.slot_mut(visible.controller, visible.position)?.as_mut()?;
	match visible.index {
		0 => Some(instance),
		index => instance.children.get_mut(usize::from(index - 1)),
	}
}

fn merge_action_state(before: &ActionInstance, after: &ActionInstance, current: &mut ActionInstance) -> bool {
	if current.kind != before.kind || current.settings != before.settings || current.children.len() != before.children.len() {
		return false;
	}
	let mut changed = false;
	if after.current_state != before.current_state && current.current_state == before.current_state {
		current.current_state = after.current_state;
		changed = true;
	}
	for ((before, after), current) in before.children.iter().zip(&after.children).zip(&mut current.children) {
		changed |= merge_action_state(before, after, current);
	}
	changed
}

/// Brightness after a `deviceBrightness` event (`set`, `increase`, `decrease`), clamped to 0..=100.
pub fn adjusted_brightness(current: u8, action: &str, value: u8) -> u8 {
	let current = i16::from(current);
	let value = i16::from(value);
	let next = match action {
		"increase" => current + value,
		"decrease" => current - value,
		_ => value,
	};
	next.clamp(0, 100) as u8
}

#[derive(Clone)]
pub struct Core {
	store: Store,
	renderer: Renderer,
	devices: DeviceManager,
	sessions: Arc<Mutex<HashMap<String, Session>>>,
	settings: Arc<Mutex<Settings>>,
	ui: mpsc::UnboundedSender<UiEvent>,
	flash_generation: Arc<std::sync::atomic::AtomicU64>,
	applications: Arc<Mutex<Vec<String>>>,
	application_profiles: Arc<Mutex<ApplicationProfiles>>,
	/// Profile to restore per device when the mapped application loses focus.
	previous_profiles: Arc<Mutex<HashMap<String, String>>>,
	input_lanes: Arc<Mutex<InputLanes>>,
}

type InputLanes = HashMap<(String, Controller, u8), mpsc::Sender<(Event, Arc<()>)>>;

impl Core {
	/// Start device scanning, the device event loop and the action host on the current Tokio runtime.
	pub fn start(store: Store, ui: mpsc::UnboundedSender<UiEvent>) -> Self {
		let settings = store.settings().unwrap_or_else(|error| {
			log::warn!("Failed to read settings, using defaults: {error:#}");
			Settings::default()
		});
		let (device_tx, mut device_rx) = mpsc::unbounded_channel();
		let (host_tx, mut host_rx) = mpsc::unbounded_channel();
		builtin::openaction::install(host_tx);
		let application_profiles = store.application_profiles().unwrap_or_else(|error| {
			log::warn!("Failed to read application profiles: {error:#}");
			ApplicationProfiles::new()
		});
		let core = Self {
			store,
			renderer: Renderer::default(),
			devices: DeviceManager::new(device_tx),
			sessions: Arc::default(),
			settings: Arc::new(Mutex::new(settings.clone())),
			ui,
			flash_generation: Arc::default(),
			applications: Arc::default(),
			application_profiles: Arc::new(Mutex::new(application_profiles)),
			previous_profiles: Arc::default(),
			input_lanes: Arc::default(),
		};
		let _ = core.ui.send(UiEvent::Settings(settings));
		tokio::spawn(core.clone().watch_applications());
		let discord = core.store.global_settings(builtin::DISCORD_PLUGIN).unwrap_or_default();
		let _ = core.ui.send(UiEvent::GlobalSettings {
			plugin: builtin::DISCORD_PLUGIN,
			value: discord.clone(),
		});
		// Only start the Discord client once it has been configured, so idle installs stay quiet.
		if discord.get("clientId").and_then(serde_json::Value::as_str).is_some_and(|id| !id.is_empty()) {
			tokio::spawn(builtin::apply_discord_settings(discord));
		}

		let scanner = core.clone();
		tokio::spawn(async move {
			loop {
				let settings = scanner.settings.lock().await.clone();
				if !settings.disabledevices {
					scanner.devices.scan(settings.brightness).await;
				}
				tokio::time::sleep(DEVICE_SCAN_INTERVAL).await;
			}
		});

		let handler = core.clone();
		tokio::spawn(async move {
			while let Some(event) = device_rx.recv().await {
				handler.handle_device_event(event).await;
			}
		});

		let host = core.clone();
		tokio::spawn(async move {
			while let Some(command) = host_rx.recv().await {
				host.handle_host_command(command).await;
			}
		});
		core
	}

	/// Poll the foreground application and apply application profiles when it changes.
	async fn watch_applications(self) {
		let mut previous = String::new();
		loop {
			let application = tokio::task::spawn_blocking(apps::foreground_application).await.unwrap_or_default();
			if apps::is_listable(&application) {
				let mut seen = self.applications.lock().await;
				if !seen.contains(&application) {
					seen.push(application.clone());
					let profiles = self.application_profiles.lock().await.clone();
					let _ = self.ui.send(UiEvent::Applications { seen: seen.clone(), profiles });
				}
			}
			if application != previous {
				self.apply_application_profiles(&application).await;
				previous = application;
			}
			tokio::time::sleep(apps::POLL_INTERVAL).await;
		}
	}

	async fn apply_application_profiles(&self, application: &str) {
		let profiles = self.application_profiles.lock().await.clone();
		let devices: Vec<(String, String)> = self.sessions.lock().await.iter().map(|(id, session)| (id.clone(), session.profile_id.clone())).collect();
		for (device, current) in devices {
			let previous = self.previous_profiles.lock().await.get(&device).cloned();
			let Some(resolution) = apps::resolve(&profiles, application, &device, previous.as_deref()) else {
				continue;
			};
			if current != resolution.profile {
				self.select_profile(&device, &resolution.profile).await;
			}
			if resolution.remember_current {
				self.previous_profiles.lock().await.insert(device, current);
			} else if resolution.restore_previous {
				self.previous_profiles.lock().await.remove(&device);
			}
		}
	}

	pub async fn set_application_profiles(&self, profiles: ApplicationProfiles) {
		if let Err(error) = self.store.save_application_profiles(&profiles) {
			self.report(format!("Failed to save application profiles: {error:#}"));
		}
		*self.application_profiles.lock().await = profiles.clone();
		let seen = self.applications.lock().await.clone();
		let _ = self.ui.send(UiEvent::Applications { seen, profiles });
	}

	pub async fn save_startup_project(&self, device_id: &str, project: crate::startup::Project) -> anyhow::Result<()> {
		self.store.save_startup_project(device_id, &project)
	}

	/// The action event for a visible context, with its device.
	async fn event_for(&self, context: &str) -> Option<(ActionEvent, String)> {
		let sessions = self.sessions.lock().await;
		sessions.iter().find_map(|(device, session)| {
			let visible = session.visible.get(context)?;
			let mut profile = session.profile.clone();
			let instance = instance_at(&mut profile, visible)?;
			let event = ActionEvent {
				kind: instance.kind,
				context: context.to_owned(),
				device: device.clone(),
				settings: instance.settings.clone(),
				state: instance.current_state,
			};
			Some((event, device.clone()))
		})
	}

	fn store_global_settings(&self, plugin: &'static str, value: serde_json::Value) {
		if let Err(error) = self.store.save_global_settings(plugin, &value) {
			self.report(format!("Failed to save {plugin} settings: {error:#}"));
		}
		let _ = self.ui.send(UiEvent::GlobalSettings { plugin, value });
	}

	/// Discord connection details from the inspector: save, then let the Discord code reconnect.
	pub async fn set_discord_settings(&self, value: serde_json::Value) {
		self.store_global_settings(builtin::DISCORD_PLUGIN, value.clone());
		builtin::apply_discord_settings(value).await;
	}

	/// The inspector for an instance opened, or sent the action a message.
	pub async fn inspector_message(&self, device_id: &str, controller: Controller, position: u8, index: u16, payload: Option<serde_json::Value>) {
		let context = {
			let sessions = self.sessions.lock().await;
			let Some(session) = sessions.get(device_id) else { return };
			builtin::context_string(device_id, &session.profile_id, controller, position, index)
		};
		let Some((event, _)) = self.event_for(&context).await else { return };
		match payload {
			Some(payload) => builtin::send_to_plugin(&event, &payload).await,
			None => builtin::inspector_appeared(&event).await,
		}
	}

	fn report(&self, message: String) {
		log::warn!("{message}");
		let _ = self.ui.send(UiEvent::Error(message));
	}

	fn load_profile(&self, info: &DeviceInfo, profile_id: &str) -> Profile {
		self.store.load_profile(info, profile_id).unwrap_or_else(|error| {
			self.report(format!("Failed to load profile {profile_id}: {error:#}"));
			Profile::for_device(info)
		})
	}

	fn save(&self, device_id: &str, session: &Session) {
		if let Err(error) = self.store.save_profile(device_id, &session.profile_id, &session.profile) {
			self.report(format!("Failed to save profile: {error:#}"));
		}
	}

	/// Bring handlers in line with the session's profile.
	fn sync_lifecycle(session: &mut Session) -> Vec<Lifecycle> {
		let after = collect_visible(&session.info.id, &session.profile_id, &session.profile);
		let changes = lifecycle_changes(&session.info.id, &session.visible, &after);
		session.visible = after;
		changes
	}

	async fn handle_device_event(&self, event: DeviceEvent) {
		match event {
			DeviceEvent::Connected(info) => {
				let profile_id = self.store.selected_profile(&info.id).unwrap_or_else(|_| DEFAULT_PROFILE.to_owned());
				let profile = self.load_profile(&info, &profile_id);
				let device_id = info.id.clone();
				let mut session = Session {
					generation: Arc::new(()),
					info,
					profile_id,
					profile,
					pressed: HashSet::new(),
					visible: HashMap::new(),
					flashes: HashMap::new(),
					images: HashMap::new(),
				};
				let changes = Self::sync_lifecycle(&mut session);
				self.sessions.lock().await.insert(device_id.clone(), session);
				self.refresh(&device_id, None).await;
				run_lifecycle(changes).await;
			}
			DeviceEvent::Disconnected(device_id) => {
				self.input_lanes.lock().await.retain(|(device, _, _), _| device != &device_id);
				let mut sessions = self.sessions.lock().await;
				let changes = sessions
					.remove(&device_id)
					.map(|session| lifecycle_changes(&device_id, &session.visible, &HashMap::new()))
					.unwrap_or_default();
				let _ = self.ui.send(UiEvent::DeviceRemoved(device_id));
				drop(sessions);
				run_lifecycle(changes).await;
			}
			DeviceEvent::Input(device_id, event) => {
				if self.settings.lock().await.disabledevices {
					return;
				}
				let generation = self.sessions.lock().await.get(&device_id).map(|session| session.generation.clone());
				let Some(generation) = generation else { return };
				log::debug!("Input {event:?} from {device_id}");
				let (controller, position) = match &event {
					Event::ButtonDown(position) | Event::ButtonUp(position) => (Controller::Keypad, *position),
					Event::EncoderDown(position) | Event::EncoderUp(position) | Event::EncoderTwist(position, _) => (Controller::Encoder, *position),
				};
				let key = (device_id.clone(), controller, position);
				let sender = {
					let mut lanes = self.input_lanes.lock().await;
					lanes
						.entry(key)
						.or_insert_with(|| {
							let (sender, mut receiver) = mpsc::channel(64);
							let core = self.clone();
							let device_id = device_id.clone();
							tokio::spawn(async move {
								while let Some((event, generation)) = receiver.recv().await {
									core.handle_input(&device_id, event, &generation).await;
								}
							});
							sender
						})
						.clone()
				};
				if sender.send((event, generation)).await.is_err() {
					log::debug!("Input lane closed for {device_id}");
				}
			}
		}
	}

	async fn handle_input(&self, device_id: &str, event: Event, generation: &Arc<()>) {
		let (controller, position, input) = match event {
			Event::ButtonDown(key) => (Controller::Keypad, key, InputEvent::KeyDown),
			Event::ButtonUp(key) => (Controller::Keypad, key, InputEvent::KeyUp),
			Event::EncoderDown(dial) => (Controller::Encoder, dial, InputEvent::DialDown),
			Event::EncoderUp(dial) => (Controller::Encoder, dial, InputEvent::DialUp),
			Event::EncoderTwist(dial, ticks) => (Controller::Encoder, dial, InputEvent::DialRotate(ticks.into())),
		};
		let mut sessions = self.sessions.lock().await;
		let Some(session) = sessions.get_mut(device_id).filter(|session| Arc::ptr_eq(&session.generation, generation)) else {
			return;
		};
		match input {
			InputEvent::KeyDown | InputEvent::DialDown => {
				session.pressed.insert((controller, position));
			}
			InputEvent::KeyUp | InputEvent::DialUp => {
				session.pressed.remove(&(controller, position));
			}
			InputEvent::DialRotate(_) => {}
		}
		let profile_id = session.profile_id.clone();
		let instance = session.profile.slot_mut(controller, position).and_then(|slot| slot.as_ref()).cloned();
		drop(sessions);
		self.refresh(device_id, Some((controller, position))).await;
		let Some(mut instance) = instance else { return };
		let before = instance.clone();
		let runner = BuiltinRunner {
			device: device_id,
			profile: &profile_id,
			controller,
			position,
		};
		match input {
			InputEvent::KeyDown => actions::key_down(&mut instance, &runner).await,
			InputEvent::KeyUp => actions::key_up(&mut instance, &runner).await,
			other => actions::dial(&mut instance, other, &runner).await,
		}
		if instance == before {
			return;
		}
		let mut sessions = self.sessions.lock().await;
		let Some(session) = sessions
			.get_mut(device_id)
			.filter(|session| session.profile_id == profile_id && Arc::ptr_eq(&session.generation, generation))
		else {
			return;
		};
		let Some(current) = session.profile.slot_mut(controller, position).and_then(Option::as_mut) else {
			return;
		};
		if !merge_action_state(&before, &instance, current) {
			return;
		}
		self.save(device_id, session);
		drop(sessions);
		self.refresh(device_id, Some((controller, position))).await;
	}

	async fn handle_host_command(&self, command: HostCommand) {
		match command {
			HostCommand::SetTitle { context, title, state } => {
				self.edit_by_context(&context, |instance| {
					let default = ActionInstance::new(instance.kind);
					for (index, current) in instance.states.iter_mut().enumerate() {
						if state.is_none_or(|state| usize::from(state) == index) {
							current.text = title.clone().unwrap_or_else(|| default.states.get(index).map(|state| state.text.clone()).unwrap_or_default());
						}
					}
				})
				.await;
			}
			HostCommand::SetImage { context, image, state } => {
				// An empty image means "back to the default", like `None`.
				let image = image.filter(|image| !image.trim().is_empty());
				self.edit_by_context(&context, |instance| {
					for (index, current) in instance.states.iter_mut().enumerate() {
						if state.is_none_or(|state| usize::from(state) == index) {
							current.image = image.clone().unwrap_or_default();
						}
					}
				})
				.await;
			}
			HostCommand::ShowAlert { context } => self.flash(&context, Flash::Alert).await,
			HostCommand::ShowOk { context } => self.flash(&context, Flash::Ok).await,
			HostCommand::SwitchProfile { device, profile } => self.select_profile(&device, &profile).await,
			HostCommand::DeviceBrightness { action, value } => {
				let mut settings = self.settings.lock().await.clone();
				settings.brightness = adjusted_brightness(settings.brightness, &action, value);
				self.save_settings(settings).await;
			}
			HostCommand::SetState { context, state } => self.edit_by_context(&context, |instance| instance.current_state = state).await,
			HostCommand::GetSettings { context } => {
				if let Some((event, _)) = self.event_for(&context).await {
					builtin::did_receive_settings(&event).await;
				}
			}
			HostCommand::InspectorData => {
				let _ = self.ui.send(UiEvent::InspectorData);
			}
			HostCommand::SetGlobalSettings { plugin, value } => self.store_global_settings(plugin, value),
		}
	}

	/// Change one visible instance found by its context, save and redraw its slot.
	async fn edit_by_context(&self, context: &str, change: impl FnOnce(&mut ActionInstance)) {
		let mut sessions = self.sessions.lock().await;
		let Some((device_id, visible)) = sessions.iter().find_map(|(id, session)| session.visible.get(context).map(|visible| (id.clone(), visible.clone()))) else {
			return;
		};
		let Some(session) = sessions.get_mut(&device_id) else { return };
		let Some(instance) = instance_at(&mut session.profile, &visible) else { return };
		change(instance);
		// Runtime meters redraw frequently; configured edits persist through edit_profile.
		drop(sessions);
		self.refresh(&device_id, Some((visible.controller, visible.position))).await;
	}

	/// Show ok/alert on the slot of a top-level instance for `OVERLAY_DURATION`.
	async fn flash(&self, context: &str, flash: Flash) {
		let generation = self.flash_generation.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
		let mut sessions = self.sessions.lock().await;
		let Some((device_id, slot)) = sessions.iter().find_map(|(id, session)| {
			let visible = session.visible.get(context)?;
			(visible.index == 0).then(|| (id.clone(), (visible.controller, visible.position)))
		}) else {
			return;
		};
		if let Some(session) = sessions.get_mut(&device_id) {
			session.flashes.insert(slot, (flash, generation));
		}
		drop(sessions);
		self.refresh(&device_id, Some(slot)).await;

		let core = self.clone();
		tokio::spawn(async move {
			tokio::time::sleep(OVERLAY_DURATION).await;
			let mut sessions = core.sessions.lock().await;
			let Some(session) = sessions.get_mut(&device_id) else { return };
			if session.flashes.get(&slot).is_some_and(|(_, current)| *current == generation) {
				session.flashes.remove(&slot);
				drop(sessions);
				core.refresh(&device_id, Some(slot)).await;
			}
		});
	}

	/// Re-render one slot, or every slot when `only` is `None`, push to the device and notify the UI.
	async fn refresh(&self, device_id: &str, only: Option<(Controller, u8)>) {
		let mut sessions = self.sessions.lock().await;
		let Some(session) = sessions.get_mut(device_id) else { return };
		let render_slot = |controller: Controller, position: usize, slot: &Option<ActionInstance>| {
			let key = (controller, position as u8);
			if only.is_some_and(|changed| changed != key)
				&& let Some(image) = session.images.get(&key)
			{
				return image.clone();
			}
			let flash = session.flashes.get(&key).map(|(flash, _)| *flash);
			let overlay = Overlay {
				pressed: session.pressed.contains(&key),
				ok: flash == Some(Flash::Ok),
				alert: flash == Some(Flash::Alert),
			};
			let visual = slot.as_ref().map(ActionInstance::visual);
			Arc::new(self.renderer.render_state(
				controller,
				visual.map(|instance| instance.kind),
				visual.map_or(0, |instance| usize::from(instance.current_state)),
				visual.and_then(ActionInstance::state),
				overlay,
			))
		};
		let keys: Vec<_> = session
			.profile
			.keys
			.iter()
			.enumerate()
			.map(|(position, slot)| render_slot(Controller::Keypad, position, slot))
			.collect();
		let sliders: Vec<_> = session
			.profile
			.sliders
			.iter()
			.enumerate()
			.map(|(position, slot)| render_slot(Controller::Encoder, position, slot))
			.collect();

		let changed = |controller: Controller, position: usize| only.is_none_or(|(c, p)| c == controller && usize::from(p) == position);
		let mut uploads = Vec::new();
		for (controller, images, slots) in [(Controller::Keypad, &keys, &session.profile.keys), (Controller::Encoder, &sliders, &session.profile.sliders)] {
			for (position, image) in images.iter().enumerate() {
				if changed(controller, position) {
					let flashing = session.flashes.contains_key(&(controller, position as u8));
					uploads.push(SlotImage {
						controller,
						position: position as u8,
						image: (slots[position].is_some() || flashing).then(|| image.as_ref().clone()),
					});
				}
			}
		}
		for (controller, images) in [(Controller::Keypad, &keys), (Controller::Encoder, &sliders)] {
			for (position, image) in images.iter().enumerate() {
				session.images.insert((controller, position as u8), image.clone());
			}
		}
		let snapshot = Snapshot {
			info: session.info.clone(),
			profile_id: session.profile_id.clone(),
			profiles: self.store.list_profiles(device_id).unwrap_or_else(|_| vec![session.profile_id.clone()]),
			profile: session.profile.clone(),
			keys,
			sliders,
		};
		// Sent while the sessions lock is held, so a snapshot can never arrive after `DeviceRemoved`.
		let _ = self.ui.send(UiEvent::Device(Box::new(snapshot)));
		self.devices.queue_images(device_id, uploads).await;
		drop(sessions);
	}

	/// Apply `change` to the selected profile of a device, save it, sync handlers and redraw.
	async fn edit_profile(&self, device_id: &str, change: impl FnOnce(&mut Profile) -> anyhow::Result<()>) {
		let mut sessions = self.sessions.lock().await;
		let Some(session) = sessions.get_mut(device_id) else { return };
		let mut edited = session.profile.clone();
		if let Err(error) = change(&mut edited) {
			drop(sessions);
			self.report(format!("{error:#}"));
			return;
		}
		session.profile = edited;
		self.save(device_id, session);
		let changes = Self::sync_lifecycle(session);
		drop(sessions);
		self.refresh(device_id, None).await;
		run_lifecycle(changes).await;
	}

	/// Put a new instance of `kind` on a slot, replacing what is there. The controller must match.
	pub async fn create_instance(&self, device_id: &str, controller: Controller, position: u8, kind: ActionKind) {
		self.edit_profile(device_id, |profile| {
			if !kind.controllers().contains(&controller) {
				anyhow::bail!("{} cannot be placed on a {controller:?} slot", kind.name());
			}
			let slot = profile.slot_mut(controller, position).ok_or_else(|| anyhow::anyhow!("slot {position} does not exist"))?;
			*slot = Some(ActionInstance::new(kind));
			Ok(())
		})
		.await;
	}

	/// Put a copy of an instance on a slot. The controller must match, like a drop.
	pub async fn paste_instance(&self, device_id: &str, controller: Controller, position: u8, instance: ActionInstance) {
		self.edit_profile(device_id, |profile| {
			if !instance.kind.controllers().contains(&controller) {
				anyhow::bail!("{} cannot be placed on a {controller:?} slot", instance.kind.name());
			}
			let slot = profile.slot_mut(controller, position).ok_or_else(|| anyhow::anyhow!("slot {position} does not exist"))?;
			*slot = Some(instance);
			Ok(())
		})
		.await;
	}

	/// Add a child action to a Multi or Toggle action.
	pub async fn add_child(&self, device_id: &str, position: u8, kind: ActionKind) {
		self.edit_profile(device_id, |profile| {
			if !kind.supported_in_multi_actions() {
				anyhow::bail!("{} cannot be used inside a Multi or Toggle Action", kind.name());
			}
			let Some(Some(parent)) = profile.slot_mut(Controller::Keypad, position) else {
				anyhow::bail!("no action on key {position}")
			};
			if !parent.kind.has_children() {
				anyhow::bail!("{} has no child actions", parent.kind.name());
			}
			parent.children.push(ActionInstance::new(kind));
			Ok(())
		})
		.await;
	}

	pub async fn move_child(&self, device_id: &str, position: u8, from: usize, to: usize) {
		self.edit_profile(device_id, |profile| {
			let Some(Some(parent)) = profile.slot_mut(Controller::Keypad, position) else {
				anyhow::bail!("no action on key {position}")
			};
			if !parent.kind.has_children() || from >= parent.children.len() || to >= parent.children.len() || from.abs_diff(to) != 1 {
				anyhow::bail!("choose two adjacent steps");
			}
			parent.children.swap(from, to);
			if parent.kind == ActionKind::Toggle {
				let active = usize::from(parent.current_state);
				if active == from || active == to {
					parent.current_state = u16::try_from(if active == from { to } else { from })?;
				}
			}
			Ok(())
		})
		.await;
	}

	pub async fn remove_child(&self, device_id: &str, position: u8, child: usize) {
		self.edit_profile(device_id, |profile| {
			let Some(Some(parent)) = profile.slot_mut(Controller::Keypad, position) else {
				anyhow::bail!("no action on key {position}")
			};
			if child < parent.children.len() {
				parent.children.remove(child);
				// Keep a Toggle Action pointing at a child that exists.
				if usize::from(parent.current_state) >= parent.children.len() {
					parent.current_state = 0;
				}
			}
			Ok(())
		})
		.await;
	}

	pub async fn remove_instance(&self, device_id: &str, controller: Controller, position: u8) {
		self.edit_profile(device_id, |profile| {
			if let Some(slot) = profile.slot_mut(controller, position) {
				*slot = None;
			}
			Ok(())
		})
		.await;
	}

	pub async fn restore_instance(&self, device_id: &str, profile_id: &str, controller: Controller, position: u8, instance: Option<ActionInstance>) {
		let mut sessions = self.sessions.lock().await;
		let Some(session) = sessions.get_mut(device_id) else { return };
		if session.profile_id != profile_id {
			self.report("Switch back to the original profile before undoing this change.".into());
			return;
		}
		let Some(slot) = session.profile.slot_mut(controller, position) else { return };
		*slot = instance;
		self.save(device_id, session);
		let changes = Self::sync_lifecycle(session);
		drop(sessions);
		run_lifecycle(changes).await;
		self.refresh(device_id, Some((controller, position))).await;
	}

	/// Move or swap two slots of the same controller; cross-controller moves are rejected by the type.
	pub async fn move_instance(&self, device_id: &str, controller: Controller, from: u8, to: u8) {
		self.edit_profile(device_id, |profile| {
			let slots = profile.slots_mut(controller);
			let (from, to) = (usize::from(from), usize::from(to));
			if from >= slots.len() || to >= slots.len() {
				anyhow::bail!("slot does not exist");
			}
			slots.swap(from, to);
			Ok(())
		})
		.await;
	}

	/// Patch one instance (`index` 0 is the slot, n + 1 child n) without touching the rest of it.
	async fn patch_instance(&self, device_id: &str, controller: Controller, position: u8, index: u16, change: impl FnOnce(&mut ActionInstance)) {
		self.edit_profile(device_id, |profile| {
			let visible = Visible {
				kind: ActionKind::Multi,
				settings: serde_json::Value::Null,
				controller,
				position,
				index,
				state: 0,
			};
			let instance = instance_at(profile, &visible).ok_or_else(|| anyhow::anyhow!("the action no longer exists"))?;
			change(instance);
			Ok(())
		})
		.await;
	}

	/// New settings from the inspector; the handler gets `did_receive_settings`.
	pub async fn set_settings(&self, device_id: &str, controller: Controller, position: u8, index: u16, settings: serde_json::Value) {
		self.patch_instance(device_id, controller, position, index, |instance| instance.settings = settings).await;
	}

	/// New look for one state of an instance.
	pub async fn set_state(&self, device_id: &str, controller: Controller, position: u8, index: u16, state: usize, appearance: crate::model::ActionState) {
		self.patch_instance(device_id, controller, position, index, |instance| {
			if let Some(target) = instance.states.get_mut(state) {
				*target = appearance;
			}
		})
		.await;
	}

	pub async fn select_profile(&self, device_id: &str, profile_id: &str) {
		if let Err(error) = crate::store::validate_profile_id(profile_id) {
			self.report(format!("{error:#}"));
			return;
		}
		let mut sessions = self.sessions.lock().await;
		let Some(session) = sessions.get_mut(device_id) else { return };
		self.save(device_id, session);
		session.profile = self.load_profile(&session.info, profile_id);
		session.profile_id = profile_id.to_owned();
		session.generation = Arc::new(());
		session.pressed.clear();
		session.flashes.clear();
		if let Err(error) = self.store.set_selected_profile(device_id, profile_id) {
			self.report(format!("Failed to remember the selected profile: {error:#}"));
		}
		let changes = Self::sync_lifecycle(session);
		drop(sessions);
		self.refresh(device_id, None).await;
		run_lifecycle(changes).await;
	}

	pub async fn create_profile(&self, device_id: &str, profile_id: &str) {
		let info = self.sessions.lock().await.get(device_id).map(|session| session.info.clone());
		let Some(info) = info else { return };
		let result = crate::store::validate_new_profile_id(profile_id).and_then(|()| {
			if self.store.list_profiles(device_id)?.iter().any(|existing| existing == profile_id) {
				anyhow::bail!("a profile named {profile_id} already exists");
			}
			self.store.save_profile(device_id, profile_id, &Profile::for_device(&info))
		});
		match result {
			Ok(()) => self.select_profile(device_id, profile_id).await,
			Err(error) => self.report(format!("{error:#}")),
		}
	}

	pub async fn delete_profile(&self, device_id: &str, profile_id: &str) {
		if let Err(error) = self.store.delete_profile(device_id, profile_id) {
			self.report(format!("{error:#}"));
			return;
		}
		self.update_references(device_id, profile_id, None).await;
		self.refresh(device_id, Some((Controller::Keypad, u8::MAX))).await;
	}

	/// After a rename (`Some(new)`) or delete (`None`), fix Switch Profile and Profile Pagination
	/// settings in every profile of the device, and the application mappings.
	async fn update_references(&self, device_id: &str, old_id: &str, new_id: Option<&str>) {
		let mut sessions = self.sessions.lock().await;
		let mut changes = Vec::new();
		if let Some(session) = sessions.get_mut(device_id) {
			let info = session.info.clone();
			for id in self.store.list_profiles(device_id).unwrap_or_default() {
				if id == session.profile_id {
					if crate::references::update_profile(&mut session.profile, device_id, old_id, new_id) {
						self.save(device_id, session);
						changes = Self::sync_lifecycle(session);
					}
					continue;
				}
				let Ok(mut profile) = self.store.load_profile(&info, &id) else { continue };
				if crate::references::update_profile(&mut profile, device_id, old_id, new_id)
					&& let Err(error) = self.store.save_profile(device_id, &id, &profile)
				{
					self.report(format!("Failed to update profile {id}: {error:#}"));
				}
			}
		}
		drop(sessions);
		let mut mapping = self.application_profiles.lock().await.clone();
		if crate::references::update_applications(&mut mapping, device_id, old_id, new_id) {
			self.set_application_profiles(mapping).await;
		}
		self.refresh(device_id, None).await;
		run_lifecycle(changes).await;
	}

	pub async fn rename_profile(&self, device_id: &str, from: &str, to: &str) {
		if let Err(error) = self.store.rename_profile(device_id, from, to) {
			self.report(format!("{error:#}"));
			return;
		}
		// Rename the open profile first, so the reference update edits it in memory rather than on disk.
		let mut sessions = self.sessions.lock().await;
		let mut changes = Vec::new();
		if let Some(session) = sessions.get_mut(device_id)
			&& session.profile_id == from
		{
			// Contexts embed the profile name, so handlers see the instances move.
			session.profile_id = to.to_owned();
			session.generation = Arc::new(());
			changes = Self::sync_lifecycle(session);
		}
		drop(sessions);
		run_lifecycle(changes).await;
		self.update_references(device_id, from, Some(to)).await;
	}

	pub async fn save_settings(&self, settings: Settings) {
		let previous = std::mem::replace(&mut *self.settings.lock().await, settings.clone());
		if let Err(error) = self.store.save_settings(&settings) {
			self.report(format!("Failed to save settings: {error:#}"));
		}
		if previous.disabledevices != settings.disabledevices {
			if settings.disabledevices {
				for session in self.sessions.lock().await.values_mut() {
					session.generation = Arc::new(());
				}
			}
			self.devices.set_disabled(settings.disabledevices).await;
			if !settings.disabledevices {
				self.devices.scan(settings.brightness).await;
			}
		}
		if previous.brightness != settings.brightness {
			self.devices.set_brightness(settings.brightness).await;
		}
		if previous.autolaunch != settings.autolaunch
			&& let Err(error) = crate::desktop::set_autolaunch(settings.autolaunch)
		{
			self.report(format!("Failed to change launch at login: {error:#}"));
		}
		let _ = self.ui.send(UiEvent::Settings(settings));
	}

	/// Write a boot logo; profile rendering resumes with `resume_rendering`.
	pub async fn set_startup_image(&self, device_id: &str, image: image::DynamicImage) -> anyhow::Result<()> {
		self.devices.set_startup_image(device_id, image).await
	}

	pub async fn resume_rendering(&self, device_id: &str) {
		self.devices.resume_rendering(device_id).await;
		self.refresh(device_id, None).await;
	}

	pub fn store(&self) -> &Store {
		&self.store
	}

	pub async fn rescan_devices(&self) {
		let settings = self.settings.lock().await.clone();
		if !settings.disabledevices {
			self.devices.scan(settings.brightness).await;
		}
	}

	pub async fn shutdown(&self) {
		if let Err(error) = self.devices.shutdown().await {
			self.report(format!("{error:#}"));
		}
		self.input_lanes.lock().await.clear();
		let mut sessions = self.sessions.lock().await;
		let changes: Vec<_> = sessions.drain().flat_map(|(id, session)| lifecycle_changes(&id, &session.visible, &HashMap::new())).collect();
		drop(sessions);
		run_lifecycle(changes).await;
	}
}

#[cfg(test)]
pub(crate) mod tests {
	use super::*;

	pub(crate) fn device() -> DeviceInfo {
		DeviceInfo {
			id: "sd-1".to_owned(),
			name: "Ajazz AKP05E_552A".to_owned(),
			rows: 2,
			columns: 5,
			encoders: 4,
			startup_image: None,
		}
	}

	pub(crate) fn fixture(store: Store) -> (Core, mpsc::UnboundedReceiver<UiEvent>) {
		let (ui, rx) = mpsc::unbounded_channel();
		let (events, _) = mpsc::unbounded_channel();
		let info = device();
		let mut profile = Profile::for_device(&info);
		profile.keys.fill(Some(ActionInstance::new(ActionKind::RunCommand)));
		profile.sliders.fill(Some(ActionInstance::new(ActionKind::SystemMonitor)));
		let session = Session {
			generation: Arc::new(()),
			info,
			profile_id: DEFAULT_PROFILE.into(),
			profile,
			pressed: HashSet::new(),
			visible: HashMap::new(),
			flashes: HashMap::new(),
			images: HashMap::new(),
		};
		(
			Core {
				store,
				renderer: Renderer::default(),
				devices: DeviceManager::new(events),
				sessions: Arc::new(Mutex::new(HashMap::from([("sd-1".into(), session)]))),
				settings: Arc::default(),
				ui,
				flash_generation: Arc::default(),
				applications: Arc::default(),
				application_profiles: Arc::default(),
				previous_profiles: Arc::default(),
				input_lanes: Arc::default(),
			},
			rx,
		)
	}

	#[tokio::test]
	async fn one_slot_refresh_reuses_every_other_image() {
		let directory = tempfile::tempdir().unwrap();
		let (core, mut events) = fixture(Store::new(directory.path()));
		core.refresh("sd-1", None).await;
		let UiEvent::Device(before) = events.recv().await.unwrap() else { panic!("expected snapshot") };
		core.refresh("sd-1", Some((Controller::Keypad, 2))).await;
		let UiEvent::Device(after) = events.recv().await.unwrap() else { panic!("expected snapshot") };
		for (index, (before, after)) in before.keys.iter().zip(&after.keys).enumerate() {
			assert_eq!(Arc::ptr_eq(before, after), index != 2, "key {index}");
		}
		assert!(before.sliders.iter().zip(&after.sliders).all(|(before, after)| Arc::ptr_eq(before, after)));
		for only in [None, Some((Controller::Keypad, 2))] {
			let start = std::time::Instant::now();
			for _ in 0..50 {
				core.refresh("sd-1", only).await;
			}
			eprintln!("refresh {only:?}: {:?} for 50 updates", start.elapsed());
		}
	}

	#[test]
	fn completed_actions_preserve_concurrent_title_and_settings_edits() {
		let before = ActionInstance::new(ActionKind::Toggle);
		let mut after = before.clone();
		after.current_state = 1;
		let mut current = before.clone();
		current.states[0].text = "New title".into();
		assert!(merge_action_state(&before, &after, &mut current));
		assert_eq!(current.states[0].text, "New title");
		assert_eq!(current.current_state, 1);
		current = before.clone();
		current.settings = serde_json::json!({ "changed": true });
		assert!(!merge_action_state(&before, &after, &mut current));
		assert_eq!(current.current_state, 0);
	}

	#[tokio::test]
	async fn runtime_title_updates_do_not_write_profiles_but_inspector_edits_do() {
		let directory = tempfile::tempdir().unwrap();
		let (core, _events) = fixture(Store::new(directory.path()));
		let mut sessions = core.sessions.lock().await;
		Core::sync_lifecycle(sessions.get_mut("sd-1").unwrap());
		drop(sessions);
		core.handle_host_command(HostCommand::SetTitle {
			context: "sd-1.Default.Keypad.0.0".into(),
			title: Some("Live value".into()),
			state: None,
		})
		.await;
		assert!(!directory.path().join("profiles/sd-1/Default.json").exists());
		core.set_settings("sd-1", Controller::Keypad, 0, 0, serde_json::json!({ "show": true })).await;
		assert_eq!(
			core.store.load_profile(&device(), DEFAULT_PROFILE).unwrap().keys[0].as_ref().unwrap().settings,
			serde_json::json!({ "show": true })
		);
	}

	#[tokio::test]
	async fn switching_profiles_rejects_queued_inputs_from_the_previous_profile() {
		let directory = tempfile::tempdir().unwrap();
		let (core, _events) = fixture(Store::new(directory.path()));
		let old_generation = core.sessions.lock().await["sd-1"].generation.clone();
		core.select_profile("sd-1", "Other").await;
		core.handle_input("sd-1", Event::ButtonDown(0), &old_generation).await;
		let sessions = core.sessions.lock().await;
		let session = &sessions["sd-1"];
		assert!(!session.pressed.contains(&(Controller::Keypad, 0)));
		let generation = session.generation.clone();
		drop(sessions);
		core.handle_input("sd-1", Event::ButtonDown(0), &generation).await;
		assert!(core.sessions.lock().await["sd-1"].pressed.contains(&(Controller::Keypad, 0)));
	}

	#[tokio::test(start_paused = true)]
	async fn slow_multi_action_does_not_block_other_keys() {
		let directory = tempfile::tempdir().unwrap();
		let (core, mut events) = fixture(Store::new(directory.path()));
		let mut sessions = core.sessions.lock().await;
		let session = sessions.get_mut("sd-1").unwrap();
		let mut multi = ActionInstance::new(ActionKind::Multi);
		multi.children = vec![ActionInstance::new(ActionKind::RunCommand); 3];
		session.profile.keys[0] = Some(multi);
		let mut toggle = ActionInstance::new(ActionKind::Toggle);
		toggle.children = vec![ActionInstance::new(ActionKind::RunCommand); 2];
		session.profile.keys[1] = Some(toggle);
		drop(sessions);
		for event in [Event::ButtonDown(0), Event::ButtonDown(1), Event::ButtonUp(1)] {
			core.handle_device_event(DeviceEvent::Input("sd-1".into(), event)).await;
		}
		let mut completed = false;
		for _ in 0..20 {
			tokio::task::yield_now().await;
			while let Ok(event) = events.try_recv() {
				if let UiEvent::Device(snapshot) = event {
					completed |= snapshot.profile.keys[1].as_ref().unwrap().current_state == 1;
				}
			}
			if completed {
				break;
			}
		}
		assert!(completed, "the second key must complete while the first key waits between multi-action steps");
		core.input_lanes.lock().await.clear();
	}

	#[test]
	fn brightness_events_set_increase_decrease_and_clamp() {
		assert_eq!(adjusted_brightness(50, "set", 80), 80);
		assert_eq!(adjusted_brightness(50, "increase", 10), 60);
		assert_eq!(adjusted_brightness(95, "increase", 10), 100);
		assert_eq!(adjusted_brightness(5, "decrease", 10), 0);
		assert_eq!(adjusted_brightness(50, "anything", 30), 30);
	}

	#[test]
	fn visible_instances_include_children_with_shifted_indexes() {
		let mut profile = Profile::for_device(&device());
		let mut multi = ActionInstance::new(ActionKind::Multi);
		multi.children.push(ActionInstance::new(ActionKind::RunCommand));
		profile.keys[1] = Some(multi);
		profile.sliders[2] = Some(ActionInstance::new(ActionKind::SystemMonitor));
		let visible = collect_visible("sd-1", "Default", &profile);
		let mut contexts: Vec<_> = visible.keys().cloned().collect();
		contexts.sort();
		assert_eq!(contexts, ["sd-1.Default.Encoder.2.0", "sd-1.Default.Keypad.1.0", "sd-1.Default.Keypad.1.1"]);
	}

	#[test]
	fn lifecycle_reports_appear_settings_and_disappear() {
		let mut profile = Profile::for_device(&device());
		profile.keys[0] = Some(ActionInstance::new(ActionKind::RunCommand));
		let before = collect_visible("sd-1", "Default", &profile);
		let appear = lifecycle_changes("sd-1", &HashMap::new(), &before);
		assert!(matches!(appear.as_slice(), [Lifecycle::Appear(_)]));

		profile.keys[0].as_mut().unwrap().settings = serde_json::json!({ "down": "echo" });
		let after = collect_visible("sd-1", "Default", &profile);
		assert!(matches!(lifecycle_changes("sd-1", &before, &after).as_slice(), [Lifecycle::Settings(_)]));

		profile.keys[0] = Some(ActionInstance::new(ActionKind::SwitchProfile));
		let replaced = collect_visible("sd-1", "Default", &profile);
		let changes = lifecycle_changes("sd-1", &after, &replaced);
		assert!(matches!(changes.as_slice(), [Lifecycle::Disappear(_), Lifecycle::Appear(_)]));

		assert!(matches!(lifecycle_changes("sd-1", &replaced, &HashMap::new()).as_slice(), [Lifecycle::Disappear(_)]));
	}

	#[test]
	fn switching_profile_moves_every_context() {
		let mut profile = Profile::for_device(&device());
		profile.keys[0] = Some(ActionInstance::new(ActionKind::RunCommand));
		let first = collect_visible("sd-1", "One", &profile);
		let second = collect_visible("sd-1", "Two", &profile);
		let changes = lifecycle_changes("sd-1", &first, &second);
		assert!(matches!(changes.as_slice(), [Lifecycle::Disappear(_), Lifecycle::Appear(_)]));
	}
}
