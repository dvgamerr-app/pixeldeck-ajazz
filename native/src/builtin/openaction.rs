//! A small in-process stand-in for the `openaction` plugin SDK the built-in actions were written
//! against. Calls that used to go over the WebSocket become `HostCommand`s for the core.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::{Arc, LazyLock, Mutex, OnceLock};

use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::Value;
use tokio::sync::mpsc;

pub use async_trait::async_trait;

pub type OpenActionResult<T> = anyhow::Result<T>;
pub type ActionUuid = &'static str;
pub type InstanceId = String;

/// What an action asks the app to do.
#[derive(Debug, Clone, PartialEq)]
pub enum HostCommand {
	SetTitle {
		context: String,
		title: Option<String>,
		state: Option<u16>,
	},
	SetImage {
		context: String,
		image: Option<String>,
		state: Option<u16>,
	},
	SetState {
		context: String,
		state: u16,
	},
	ShowAlert {
		context: String,
	},
	ShowOk {
		context: String,
	},
	SwitchProfile {
		device: String,
		profile: String,
	},
	/// `action` is `set`, `increase` or `decrease`.
	DeviceBrightness {
		action: String,
		value: u8,
	},
	/// Re-send the instance's settings to its handler (`did_receive_settings`).
	GetSettings {
		context: String,
	},
	/// New data for the instance's inspector (see `inspector_data`).
	InspectorData,
	/// Persist a plugin's global settings.
	SetGlobalSettings {
		plugin: &'static str,
		value: Value,
	},
}

static HOST: OnceLock<mpsc::UnboundedSender<HostCommand>> = OnceLock::new();

/// Instances that are currently visible, by context. `get_instance` only finds these.
static LIVE: LazyLock<Mutex<HashMap<String, Arc<Instance>>>> = LazyLock::new(Default::default);

/// The last payload each instance sent to its inspector.
static INSPECTOR_DATA: LazyLock<Mutex<HashMap<String, Value>>> = LazyLock::new(Default::default);

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
	mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub fn install(sender: mpsc::UnboundedSender<HostCommand>) {
	let _ = HOST.set(sender);
}

pub fn send(command: HostCommand) {
	if let Some(host) = HOST.get() {
		let _ = host.send(command);
	}
}

pub(crate) fn register(instance: Instance) -> Arc<Instance> {
	let instance = Arc::new(instance);
	lock(&LIVE).insert(instance.instance_id.clone(), instance.clone());
	instance
}

pub(crate) fn unregister(context: &str) {
	lock(&LIVE).remove(context);
	lock(&INSPECTOR_DATA).remove(context);
}

/// The registered instance for a context, refreshed with the latest state index.
pub(crate) fn live(context: &str, state: u16) -> Option<Arc<Instance>> {
	let instance = lock(&LIVE).get(context).cloned()?;
	instance.current_state_index.store(state, Ordering::Relaxed);
	Some(instance)
}

/// The last payload the instance sent to its inspector.
pub fn inspector_data(context: &str) -> Option<Value> {
	lock(&INSPECTOR_DATA).get(context).cloned()
}

#[derive(Debug)]
pub struct Instance {
	pub instance_id: InstanceId,
	pub action_uuid: String,
	pub current_state_index: AtomicU16,
}

impl Instance {
	pub fn new(instance_id: String, action_uuid: String, state: u16) -> Self {
		Self {
			instance_id,
			action_uuid,
			current_state_index: AtomicU16::new(state),
		}
	}

	fn context(&self) -> String {
		self.instance_id.clone()
	}

	pub async fn set_image(&self, image: Option<String>, state: Option<u16>) -> OpenActionResult<()> {
		send(HostCommand::SetImage {
			context: self.context(),
			image,
			state,
		});
		Ok(())
	}

	pub async fn set_title(&self, title: Option<String>, state: Option<u16>) -> OpenActionResult<()> {
		send(HostCommand::SetTitle {
			context: self.context(),
			title,
			state,
		});
		Ok(())
	}

	pub async fn set_state(&self, state: u16) -> OpenActionResult<()> {
		self.current_state_index.store(state, Ordering::Relaxed);
		send(HostCommand::SetState { context: self.context(), state });
		Ok(())
	}

	pub async fn show_alert(&self) -> OpenActionResult<()> {
		send(HostCommand::ShowAlert { context: self.context() });
		Ok(())
	}

	pub async fn show_ok(&self) -> OpenActionResult<()> {
		send(HostCommand::ShowOk { context: self.context() });
		Ok(())
	}

	pub async fn get_settings(&self) -> OpenActionResult<()> {
		send(HostCommand::GetSettings { context: self.context() });
		Ok(())
	}

	pub async fn send_to_property_inspector(&self, payload: impl Serialize) -> OpenActionResult<()> {
		let payload = serde_json::to_value(payload)?;
		// Inspector pages merged each message into their state; keep the union of keys.
		let mut data = lock(&INSPECTOR_DATA);
		let entry = data.entry(self.context()).or_insert_with(|| Value::Object(Default::default()));
		if let (Some(entry), Value::Object(payload)) = (entry.as_object_mut(), payload) {
			entry.extend(payload);
		}
		drop(data);
		send(HostCommand::InspectorData);
		Ok(())
	}
}

/// The instance for a context, if it is still visible.
pub async fn get_instance(context: String) -> Option<Arc<Instance>> {
	lock(&LIVE).get(&context).cloned()
}

/// Every visible instance of an action.
pub async fn visible_instances(action_uuid: ActionUuid) -> Vec<Arc<Instance>> {
	lock(&LIVE).values().filter(|instance| instance.action_uuid == action_uuid).cloned().collect()
}

pub async fn open_url(url: String) -> OpenActionResult<()> {
	open::that_detached(url)?;
	Ok(())
}

/// The plugin interface the Discord actions implement (same shape as the SDK's `Action`).
#[async_trait]
pub trait Action: Send + Sync + 'static {
	const UUID: ActionUuid;
	type Settings: Serialize + DeserializeOwned + Default + Send + Sync + 'static;

	async fn will_appear(&self, _instance: &Instance, _settings: &Self::Settings) -> OpenActionResult<()> {
		Ok(())
	}
	async fn will_disappear(&self, _instance: &Instance, _settings: &Self::Settings) -> OpenActionResult<()> {
		Ok(())
	}
	async fn key_down(&self, _instance: &Instance, _settings: &Self::Settings) -> OpenActionResult<()> {
		Ok(())
	}
	async fn key_up(&self, _instance: &Instance, _settings: &Self::Settings) -> OpenActionResult<()> {
		Ok(())
	}
	async fn dial_rotate(&self, _instance: &Instance, _settings: &Self::Settings, _ticks: i16, _pressed: bool) -> OpenActionResult<()> {
		Ok(())
	}
	async fn dial_down(&self, _instance: &Instance, _settings: &Self::Settings) -> OpenActionResult<()> {
		Ok(())
	}
	async fn dial_up(&self, _instance: &Instance, _settings: &Self::Settings) -> OpenActionResult<()> {
		Ok(())
	}
	async fn did_receive_settings(&self, _instance: &Instance, _settings: &Self::Settings) -> OpenActionResult<()> {
		Ok(())
	}
	async fn property_inspector_did_appear(&self, _instance: &Instance, _settings: &Self::Settings) -> OpenActionResult<()> {
		Ok(())
	}
	async fn send_to_plugin(&self, _instance: &Instance, _settings: &Self::Settings, _payload: &Value) -> OpenActionResult<()> {
		Ok(())
	}
}

/// Events the host delivers to an `Action`.
pub enum ActionEvent<'a> {
	WillAppear,
	WillDisappear,
	KeyDown,
	KeyUp,
	DialDown,
	DialUp,
	DialRotate(i16),
	DidReceiveSettings,
	InspectorDidAppear,
	SendToPlugin(&'a Value),
}

/// Deliver an event to a typed `Action`, decoding its settings like the SDK did.
pub async fn dispatch<A: Action>(action: &A, instance: &Instance, settings: &Value, event: ActionEvent<'_>) -> OpenActionResult<()> {
	let settings: A::Settings = serde_json::from_value(settings.clone()).unwrap_or_default();
	match event {
		ActionEvent::WillAppear => action.will_appear(instance, &settings).await,
		ActionEvent::WillDisappear => action.will_disappear(instance, &settings).await,
		ActionEvent::KeyDown => action.key_down(instance, &settings).await,
		ActionEvent::KeyUp => action.key_up(instance, &settings).await,
		ActionEvent::DialDown => action.dial_down(instance, &settings).await,
		ActionEvent::DialUp => action.dial_up(instance, &settings).await,
		ActionEvent::DialRotate(ticks) => action.dial_rotate(instance, &settings, ticks, false).await,
		ActionEvent::DidReceiveSettings => action.did_receive_settings(instance, &settings).await,
		ActionEvent::InspectorDidAppear => action.property_inspector_did_appear(instance, &settings).await,
		ActionEvent::SendToPlugin(payload) => action.send_to_plugin(instance, &settings, payload).await,
	}
}

/// Persist the Discord plugin's global settings (the only plugin that used them).
pub async fn set_global_settings(value: impl Serialize) -> OpenActionResult<()> {
	send(HostCommand::SetGlobalSettings {
		plugin: super::discord::PLUGIN,
		value: serde_json::to_value(value)?,
	});
	Ok(())
}
