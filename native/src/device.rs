//! Ajazz device discovery, the input/keep-alive loop and image upload.
//! Port of `src-tauri/src/ajazz`; the protocol itself stays in `ajazz-sdk`.

use crate::model::{Controller, DeviceInfo};

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use ajazz_sdk::asynchronous::{AsyncAjazz, AsyncDeviceStateReader, DeviceImageUpdate};
use ajazz_sdk::{AjazzError, Event};
use image::{DynamicImage, RgbaImage};
use tokio::sync::{mpsc, Mutex, RwLock};
use tokio::time::Instant;

const INPUT_READ_TIMEOUT: Duration = Duration::from_millis(50);
const KEEP_ALIVE_INTERVAL: Duration = Duration::from_secs(10);

/// What the device side reports to the rest of the app.
#[derive(Debug, Clone)]
pub enum DeviceEvent {
	Connected(DeviceInfo),
	Disconnected(String),
	Input(String, Event),
}

/// One image change for one slot. `None` clears the slot.
pub struct SlotImage {
	pub controller: Controller,
	pub position: u8,
	pub image: Option<RgbaImage>,
}

#[derive(Default)]
struct Inner {
	/// Devices that finished initialisation.
	connected: RwLock<HashMap<String, AsyncAjazz>>,
	/// Devices with a connection task, so one physical device never gets two.
	managed: Mutex<HashSet<String>>,
	/// Per-device flag: profile rendering is paused while a startup image is written.
	paused: Mutex<HashSet<String>>,
}

#[derive(Clone)]
pub struct DeviceManager {
	inner: Arc<Inner>,
	events: mpsc::UnboundedSender<DeviceEvent>,
}

impl DeviceManager {
	pub fn new(events: mpsc::UnboundedSender<DeviceEvent>) -> Self {
		Self { inner: Arc::default(), events }
	}

	/// Connect every Ajazz device that is not managed yet.
	pub async fn scan(&self, brightness: u8) {
		let hid = match ajazz_sdk::new_hidapi() {
			Ok(hid) => hid,
			Err(error) => {
				log::warn!("Failed to initialise hidapi: {error}");
				return;
			}
		};
		for (kind, serial) in ajazz_sdk::list_devices(&hid) {
			let device_id = format!("sd-{serial}");
			if !self.inner.managed.lock().await.insert(device_id.clone()) {
				continue;
			}
			match AsyncAjazz::connect(&hid, kind, &serial) {
				Ok(device) => {
					tokio::spawn(self.clone().run(device, device_id, brightness));
				}
				Err(error) => {
					self.inner.managed.lock().await.remove(&device_id);
					log::warn!("Failed to connect to Ajazz device: {error}");
				}
			}
		}
	}

	async fn run(self, device: AsyncAjazz, device_id: String, brightness: u8) {
		if self.inner.connected.read().await.contains_key(&device_id) {
			self.inner.managed.lock().await.remove(&device_id);
			return;
		}
		let Some(info) = prepare(&device, &device_id, brightness).await else {
			self.inner.managed.lock().await.remove(&device_id);
			return;
		};
		let reader = device.get_reader();
		let _ = self.events.send(DeviceEvent::Connected(info));
		self.inner.connected.write().await.insert(device_id.clone(), device.clone());
		log::info!("Registered {} as {}", device.product_name, device_id);

		self.input_loop(&device, &reader, &device_id).await;

		self.inner.connected.write().await.remove(&device_id);
		self.inner.managed.lock().await.remove(&device_id);
		self.inner.paused.lock().await.remove(&device_id);
		let _ = self.events.send(DeviceEvent::Disconnected(device_id));
	}

	/// Bounded reads with a keep-alive every `KEEP_ALIVE_INTERVAL`, until the device fails.
	async fn input_loop(&self, device: &AsyncAjazz, reader: &AsyncDeviceStateReader, device_id: &str) {
		let mut next_keep_alive = Instant::now();
		loop {
			if Instant::now() >= next_keep_alive {
				if let Err(error) = device.keep_alive().await {
					log::warn!("Keep-alive failed for {device_id}: {error}");
					return;
				}
				next_keep_alive = Instant::now() + KEEP_ALIVE_INTERVAL;
			}
			let updates = match reader.read_timeout(INPUT_READ_TIMEOUT).await {
				Ok(updates) => updates,
				Err(AjazzError::BadData) => {
					log::debug!("Ignored unsupported input packet from {device_id}");
					continue;
				}
				Err(error) => {
					log::warn!("Device reader stopped for {device_id}: {error}");
					return;
				}
			};
			for update in updates {
				let _ = self.events.send(DeviceEvent::Input(device_id.to_owned(), update));
			}
		}
	}

	async fn device(&self, device_id: &str) -> Option<AsyncAjazz> {
		self.inner.connected.read().await.get(device_id).cloned()
	}

	/// Upload a batch of slot images to one device and flush. Skipped while rendering is paused.
	pub async fn push_images(&self, device_id: &str, images: Vec<SlotImage>) -> anyhow::Result<()> {
		if self.inner.paused.lock().await.contains(device_id) {
			return Ok(());
		}
		let Some(device) = self.device(device_id).await else { return Ok(()) };
		let updates = images
			.into_iter()
			.map(|slot| {
				let image = slot.image.map(DynamicImage::ImageRgba8);
				match slot.controller {
					Controller::Keypad => DeviceImageUpdate::Button { key: slot.position, image },
					Controller::Encoder => DeviceImageUpdate::TouchZone { touch: slot.position, image },
				}
			})
			.collect();
		device.apply_image_batch(updates).await?;
		Ok(())
	}

	pub async fn set_brightness(&self, brightness: u8) {
		for device in self.inner.connected.read().await.values() {
			let _ = device.set_brightness(brightness.min(100)).await;
			let _ = device.flush().await;
		}
	}

	/// Write the boot logo. Pauses profile rendering for the device until `resume_rendering`.
	pub async fn set_startup_image(&self, device_id: &str, image: DynamicImage) -> anyhow::Result<()> {
		let newly_paused = self.inner.paused.lock().await.insert(device_id.to_owned());
		let result = match self.device(device_id).await {
			Some(device) => device.set_logo_image(image).await.map_err(Into::into),
			None => Err(anyhow::anyhow!("Device is no longer connected")),
		};
		if result.is_err() && newly_paused {
			self.inner.paused.lock().await.remove(device_id);
		}
		result
	}

	pub async fn resume_rendering(&self, device_id: &str) {
		self.inner.paused.lock().await.remove(device_id);
	}

	pub async fn reset_all(&self) {
		for device in self.inner.connected.read().await.values() {
			let _ = device.reset().await;
			let _ = device.flush().await;
		}
	}
}

/// Clear images, apply brightness and flush. Returns the device description, or `None` on failure.
async fn prepare(device: &AsyncAjazz, device_id: &str, brightness: u8) -> Option<DeviceInfo> {
	let kind = device.kind();
	if let Err(error) = device.clear_all_button_images().await {
		log::warn!("Failed to initialise {device_id}: {error}");
		return None;
	}
	if let Err(error) = device.set_brightness(brightness.min(100)).await {
		log::warn!("Failed to set brightness for {device_id}: {error}");
	}
	if let Err(error) = device.flush().await {
		log::warn!("Failed to flush initial state for {device_id}: {error}");
		return None;
	}
	Some(DeviceInfo {
		id: device_id.to_owned(),
		name: device.product_name.to_owned(),
		rows: kind.row_count(),
		columns: kind.column_count(),
		encoders: kind.encoder_count(),
		startup_image: kind.boot_logo_size().map(|(width, height)| (width as u32, height as u32)),
	})
}
