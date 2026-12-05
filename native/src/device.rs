//! Ajazz device discovery, the input/keep-alive loop and image upload.
//! Port of `src-tauri/src/ajazz`; the protocol itself stays in `ajazz-sdk`.

use crate::model::{Controller, DeviceInfo};

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use ajazz_sdk::asynchronous::{AsyncAjazz, AsyncDeviceStateReader, DeviceImageUpdate};
use ajazz_sdk::{AjazzError, Event};
use image::{DynamicImage, RgbaImage};
use tokio::sync::{mpsc, watch, Mutex, Notify, RwLock};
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
struct ImageQueue {
	pending: Mutex<PendingImages>,
	ready: Notify,
	writing: Mutex<()>,
	generation: std::sync::atomic::AtomicU64,
}

#[derive(Default)]
struct PendingImages {
	slots: HashMap<(Controller, u8), Option<RgbaImage>>,
	queued_at: Option<Instant>,
}

#[derive(Default)]
struct Inner {
	/// Devices that finished initialisation.
	connected: RwLock<HashMap<String, AsyncAjazz>>,
	/// Devices with a connection task, so one physical device never gets two.
	managed: Mutex<HashMap<String, watch::Sender<bool>>>,
	disabled: std::sync::atomic::AtomicBool,
	images: RwLock<HashMap<String, Arc<ImageQueue>>>,
	idle: Notify,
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
		if self.inner.disabled.load(std::sync::atomic::Ordering::Acquire) {
			return;
		}
		let hid = match ajazz_sdk::new_hidapi() {
			Ok(hid) => hid,
			Err(error) => {
				log::warn!("Failed to initialise hidapi: {error}");
				return;
			}
		};
		for (kind, serial) in ajazz_sdk::list_devices(&hid) {
			let device_id = format!("sd-{serial}");
			let mut managed = self.inner.managed.lock().await;
			if self.inner.disabled.load(std::sync::atomic::Ordering::Acquire) || managed.contains_key(&device_id) {
				continue;
			}
			let (stop, stopped) = watch::channel(false);
			managed.insert(device_id.clone(), stop);
			drop(managed);
			match AsyncAjazz::connect(&hid, kind, &serial) {
				Ok(device) => {
					tokio::spawn(self.clone().run(device, device_id, brightness, stopped));
				}
				Err(error) => {
					self.inner.managed.lock().await.remove(&device_id);
					self.inner.idle.notify_waiters();
					log::warn!("Failed to connect to Ajazz device: {error}");
				}
			}
		}
	}

	pub async fn set_disabled(&self, disabled: bool) {
		let managed = self.inner.managed.lock().await;
		self.inner.disabled.store(disabled, std::sync::atomic::Ordering::Release);
		if disabled {
			for stop in managed.values() {
				stop.send_replace(true);
			}
		}
	}

	async fn run(self, device: AsyncAjazz, device_id: String, brightness: u8, mut stopped: watch::Receiver<bool>) {
		if self.inner.connected.read().await.contains_key(&device_id) {
			self.inner.managed.lock().await.remove(&device_id);
			self.inner.idle.notify_waiters();
			return;
		}
		let prepared = tokio::select! {
			biased;
			_ = stopped.wait_for(|stop| *stop) => None,
			info = prepare(&device, &device_id, brightness) => info,
		};
		let Some(info) = prepared else {
			self.inner.managed.lock().await.remove(&device_id);
			self.inner.idle.notify_waiters();
			return;
		};
		let managed = self.inner.managed.lock().await;
		if *stopped.borrow() {
			drop(managed);
			self.inner.managed.lock().await.remove(&device_id);
			self.inner.idle.notify_waiters();
			return;
		}
		let reader = device.get_reader();
		let images = Arc::new(ImageQueue::default());
		self.inner.images.write().await.insert(device_id.clone(), images.clone());
		let _ = self.events.send(DeviceEvent::Connected(info));
		self.inner.connected.write().await.insert(device_id.clone(), device.clone());
		drop(managed);
		log::info!("Registered {} as {}", device.product_name, device_id);

		let input_manager = self.clone();
		let input_id = device_id.clone();
		let mut input_task = tokio::spawn(async move { input_manager.input_loop(&reader, &input_id).await });
		let output_manager = self.clone();
		let output_id = device_id.clone();
		let mut output_task = tokio::spawn(async move { output_manager.output_loop(&device, &output_id, &images).await });
		let (input_finished, output_finished) = tokio::select! {
			_ = stopped.wait_for(|stop| *stop) => (false, false),
			result = &mut input_task => {
				if let Err(error) = result { log::error!("Input task failed for {device_id}: {error}"); }
				(true, false)
			},
			result = &mut output_task => {
				if let Err(error) = result { log::error!("Output task failed for {device_id}: {error}"); }
				(false, true)
			},
		};
		for (finished, task) in [(input_finished, input_task), (output_finished, output_task)] {
			if !finished {
				task.abort();
				if let Err(error) = task.await
					&& !error.is_cancelled()
				{
					log::error!("Device task failed during shutdown for {device_id}: {error}");
				}
			}
		}

		self.inner.connected.write().await.remove(&device_id);
		self.inner.managed.lock().await.remove(&device_id);
		self.inner.idle.notify_waiters();
		self.inner.paused.lock().await.remove(&device_id);
		self.inner.images.write().await.remove(&device_id);
		let _ = self.events.send(DeviceEvent::Disconnected(device_id));
	}

	/// Bounded reads remain independent of image uploads and keep-alive writes.
	async fn input_loop(&self, reader: &AsyncDeviceStateReader, device_id: &str) {
		loop {
			let result = reader.read_timeout(INPUT_READ_TIMEOUT).await;
			tokio::task::yield_now().await;
			let updates = match result {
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

	/// Keep only the newest pending image of each slot; input never waits for USB writes.
	pub async fn queue_images(&self, device_id: &str, images: Vec<SlotImage>) {
		let queue = self.inner.images.read().await.get(device_id).cloned();
		let Some(queue) = queue else { return };
		let mut pending = queue.pending.lock().await;
		pending.queued_at.get_or_insert_with(Instant::now);
		for slot in images {
			pending.slots.insert((slot.controller, slot.position), slot.image);
		}
		drop(pending);
		queue.ready.notify_one();
	}

	async fn output_loop(&self, device: &AsyncAjazz, device_id: &str, queue: &ImageQueue) {
		let mut keep_alive = tokio::time::interval(KEEP_ALIVE_INTERVAL);
		keep_alive.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
		let mut last_sent = HashMap::new();
		let mut next_frame = Instant::now();
		let mut generation = 0;
		loop {
			tokio::select! {
				_ = keep_alive.tick() => {
					if let Err(error) = device.keep_alive().await {
						log::warn!("Keep-alive failed for {device_id}: {error}");
						return;
					}
				}
				_ = queue.ready.notified() => {
					tokio::time::sleep_until(next_frame).await;
					let current_generation = queue.generation.load(std::sync::atomic::Ordering::Acquire);
					if current_generation != generation {
						last_sent.clear();
						generation = current_generation;
					}
					let PendingImages { slots: pending, queued_at } = std::mem::take(&mut *queue.pending.lock().await);
					if self.inner.paused.lock().await.contains(device_id) {
						last_sent.clear();
						continue;
					}
					let changed: Vec<_> = pending.into_iter().filter(|(key, image)| last_sent.get(key) != Some(image)).collect();
					if changed.is_empty() { continue; }
					let images = changed.iter().map(|((controller, position), image)| SlotImage { controller: *controller, position: *position, image: image.clone() }).collect();
					let start = Instant::now();
					if let Err(error) = self.push_images(device_id, images).await {
						log::warn!("Image upload failed for {device_id}: {error:#}");
						return;
					}
					log::debug!("Uploaded {} changed slots in {:?}; queued-to-commit {:?}", changed.len(), start.elapsed(), queued_at.map(|time| time.elapsed()));
					last_sent.extend(changed);
					next_frame = Instant::now() + Duration::from_millis(33);
				}
			}
		}
	}

	async fn device(&self, device_id: &str) -> Option<AsyncAjazz> {
		self.inner.connected.read().await.get(device_id).cloned()
	}

	/// Upload a batch of slot images to one device and flush. Skipped while rendering is paused.
	pub async fn push_images(&self, device_id: &str, images: Vec<SlotImage>) -> anyhow::Result<()> {
		let queue = self.inner.images.read().await.get(device_id).cloned();
		let _writing = match &queue {
			Some(queue) => Some(queue.writing.lock().await),
			None => None,
		};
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
		let queue = self.inner.images.read().await.get(device_id).cloned();
		let _writing = match &queue {
			Some(queue) => Some(queue.writing.lock().await),
			None => None,
		};
		if let Some(queue) = &queue {
			*queue.pending.lock().await = PendingImages::default();
			queue.generation.fetch_add(1, std::sync::atomic::Ordering::Release);
		}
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

	pub async fn shutdown(&self) -> anyhow::Result<()> {
		let devices: Vec<_> = self.inner.connected.read().await.values().cloned().collect();
		self.set_disabled(true).await;
		loop {
			let idle = self.inner.idle.notified();
			if self.inner.managed.lock().await.is_empty() {
				break;
			}
			idle.await;
		}
		let mut failures = Vec::new();
		for device in devices {
			if let Err(error) = device.reset().await {
				failures.push(format!("Failed to reset device during shutdown: {error}"));
			}
			if let Err(error) = device.flush().await {
				failures.push(format!("Failed to flush device during shutdown: {error}"));
			}
		}
		if !failures.is_empty() {
			anyhow::bail!("{}", failures.join("; "));
		}
		Ok(())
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

#[cfg(test)]
mod tests {
	use super::*;

	#[tokio::test]
	async fn disabling_cancels_connections_even_after_reenabling() {
		let (events, _) = mpsc::unbounded_channel();
		let manager = DeviceManager::new(events);
		let (stop, stopped) = watch::channel(false);
		manager.inner.managed.lock().await.insert("sd-test".into(), stop);
		manager.set_disabled(true).await;
		assert!(*stopped.borrow());
		manager.set_disabled(false).await;
		assert!(*stopped.borrow(), "old connection must still stop before a new one starts");
		assert!(!manager.inner.disabled.load(std::sync::atomic::Ordering::Acquire));
	}

	#[tokio::test]
	async fn image_queue_keeps_latest_per_slot_without_dropping_other_slots() {
		let (events, _) = mpsc::unbounded_channel();
		let manager = DeviceManager::new(events);
		let queue = Arc::new(ImageQueue::default());
		manager.inner.images.write().await.insert("sd-test".into(), queue.clone());
		for colour in 0..100 {
			manager
				.queue_images(
					"sd-test",
					vec![SlotImage {
						controller: Controller::Keypad,
						position: 0,
						image: Some(RgbaImage::from_pixel(1, 1, image::Rgba([colour, 0, 0, 255]))),
					}],
				)
				.await;
		}
		manager
			.queue_images(
				"sd-test",
				vec![SlotImage {
					controller: Controller::Encoder,
					position: 0,
					image: None,
				}],
			)
			.await;
		let pending = queue.pending.lock().await;
		assert_eq!(pending.slots.len(), 2);
		assert_eq!(pending.slots[&(Controller::Keypad, 0)].as_ref().unwrap().get_pixel(0, 0)[0], 99);
		assert_eq!(pending.slots[&(Controller::Encoder, 0)], None);
	}
}
