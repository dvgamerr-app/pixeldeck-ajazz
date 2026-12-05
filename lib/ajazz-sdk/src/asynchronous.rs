//! Code from this module is using [block_in_place](tokio::task::block_in_place),
//! and so they cannot be used in [current_thread](tokio::runtime::Builder::new_current_thread) runtimes

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use hidapi::{HidApi, HidResult};
use image::DynamicImage;
use tokio::sync::Mutex;
use tokio::task::block_in_place;
use tokio::time::sleep;

use crate::{AjazzError, AjazzInput, DeviceState, Event, Kind};
use crate::device::Ajazz;
use crate::input_state::handle_input_state_change;
use crate::hid::list_devices;
use crate::images::{convert_image_async, ImageEncoder};

/// An image change that is committed together with the other changes in the batch.
pub enum DeviceImageUpdate {
    /// Change or clear a keypad button image.
    Button {
        /// Zero-based keypad position.
        key: u8,
        /// New image, or `None` to clear the button.
        image: Option<DynamicImage>,
    },
    /// Change or clear an action zone on the touchscreen strip.
    TouchZone {
        /// Zero-based touchscreen action-zone position.
        touch: u8,
        /// New image, or `None` to clear the zone.
        image: Option<DynamicImage>,
    },
}

enum PreparedDeviceImageUpdate {
    Button {
        key: u8,
        image_data: Option<Vec<u8>>,
    },
    TouchZone {
        touch: u8,
        image_data: Option<Vec<u8>>,
    },
}

/// Actually refreshes the device list, can be safely ran inside [multi_thread](tokio::runtime::Builder::new_multi_thread) runtime
pub fn refresh_device_list_async(hidapi: &mut HidApi) -> HidResult<()> {
    block_in_place(move || hidapi.refresh_devices())
}

/// Returns a list of devices as (Kind, Serial Number) that could be found using HidApi,
/// can be safely ran inside [multi_thread](tokio::runtime::Builder::new_multi_thread) runtime
///
/// **WARNING:** To refresh the list, use [refresh_device_list]
pub fn list_devices_async(hidapi: &HidApi) -> Vec<(Kind, String)> {
    block_in_place(move || list_devices(hidapi))
}

/// Ajazz device interface suitable to be used in async, uses [block_in_place](block_in_place)
/// so this wrapper cannot be used in [current_thread](tokio::runtime::Builder::new_current_thread) runtimes
#[derive(Clone)]
pub struct AsyncAjazz {
    kind: Kind,
    /// Human-readable device product name.
    pub product_name: String,
    device: Arc<Mutex<Ajazz>>,
    #[cfg(windows)]
    input: Arc<Mutex<Ajazz>>,
    healthy: Arc<AtomicBool>,
    encoder: Arc<std::sync::Mutex<ImageEncoder>>,
}

/// Static functions of the struct
impl AsyncAjazz {
    /// Attempts to connect to the device, can be safely ran inside [multi_thread](tokio::runtime::Builder::new_multi_thread) runtime
    pub fn connect(
        hidapi: &HidApi,
        kind: Kind,
        serial: &str,
    ) -> Result<AsyncAjazz, AjazzError> {
        let device = block_in_place(move || Ajazz::connect(hidapi, kind, serial))?;
        #[cfg(windows)]
        let input = block_in_place(|| device.open_input())?;
        let product_name = kind.product_name().to_owned();

        Ok(AsyncAjazz {
            kind,
            product_name,
            device: Arc::new(Mutex::new(device)),
            #[cfg(windows)]
            input: Arc::new(Mutex::new(input)),
            healthy: Arc::new(AtomicBool::new(true)),
            encoder: Arc::default(),
        })
    }

    /// Attempts to connect to the device, can be safely ran inside [multi_thread](tokio::runtime::Builder::new_multi_thread) runtime
    pub fn connect_with_retries(
        hidapi: &HidApi,
        kind: Kind,
        serial: &str,
        attempts: u8,
    ) -> Result<AsyncAjazz, AjazzError> {
        let device = block_in_place(move || {
            Ajazz::connect_with_retries(hidapi, kind, serial, attempts)
        })?;
        #[cfg(windows)]
        let input = block_in_place(|| device.open_input())?;
        let product_name = kind.product_name().to_owned();

        Ok(AsyncAjazz {
            kind,
            product_name,
            device: Arc::new(Mutex::new(device)),
            #[cfg(windows)]
            input: Arc::new(Mutex::new(input)),
            healthy: Arc::new(AtomicBool::new(true)),
            encoder: Arc::default(),
        })
    }
}

/// Instance methods of the struct
impl AsyncAjazz {
    fn record_transport_result<T>(&self, result: &Result<T, AjazzError>) {
        if matches!(
            result,
            Err(AjazzError::HidError(_) | AjazzError::NoAck | AjazzError::DeviceNotFound)
        ) {
            self.healthy.store(false, Ordering::Release);
        }
    }

    fn ensure_healthy(&self) -> Result<(), AjazzError> {
        self.healthy
            .load(Ordering::Acquire)
            .then_some(())
            .ok_or(AjazzError::DeviceNotFound)
    }

    /// Returns kind of the Stream Deck
    pub fn kind(&self) -> Kind {
        self.kind
    }

    /// Returns manufacturer string of the device
    pub async fn manufacturer(&self) -> Result<String, AjazzError> {
        let device = self.device.lock().await;
        block_in_place(move || device.manufacturer())
    }

    /// Returns product string of the device
    pub async fn product(&self) -> Result<String, AjazzError> {
        let device = self.device.lock().await;
        block_in_place(move || device.product())
    }

    /// Returns serial number of the device
    pub async fn serial_number(&self) -> Result<String, AjazzError> {
        let device = self.device.lock().await;
        block_in_place(move || device.serial_number())
    }

    /// Returns firmware version of the StreamDeck
    pub async fn firmware_version(&self) -> Result<String, AjazzError> {
        let device = self.device.lock().await;
        block_in_place(move || device.firmware_version())
    }

    /// Reads button states, awaits until there's data.
    /// Poll rate determines how often button state gets checked
    pub async fn read_input(&self, poll_rate: f32) -> Result<AjazzInput, AjazzError> {
        loop {
            #[cfg(windows)]
            let device = self.input.lock().await;
            #[cfg(not(windows))]
            let device = self.device.lock().await;
            self.ensure_healthy()?;
            let result = block_in_place(|| device.read_input(None));
            self.record_transport_result(&result);
            let data = result?;

            if !data.is_empty() {
                return Ok(data);
            }

            sleep(Duration::from_secs_f32(1.0 / poll_rate)).await;
        }
    }

    /// Reads input with a blocking timeout, avoiding a busy polling loop.
    pub async fn read_input_timeout(
        &self,
        timeout: Duration,
    ) -> Result<AjazzInput, AjazzError> {
        #[cfg(windows)]
        let device = self.input.lock().await;
        #[cfg(not(windows))]
        let device = self.device.lock().await;
        self.ensure_healthy()?;
        let result = block_in_place(|| device.read_input(Some(timeout)));
        self.record_transport_result(&result);
        result
    }

    /// Resets the device
    pub async fn reset(&self) -> Result<(), AjazzError> {
        let device = self.device.lock().await;
        block_in_place(move || device.reset())
    }

    /// Sets brightness of the device, value range is 0 - 100
    pub async fn set_brightness(&self, percent: u8) -> Result<(), AjazzError> {
        let device = self.device.lock().await;
        block_in_place(move || device.set_brightness(percent))
    }

    /// Sets button's image to blank, changes must be flushed with `.flush()` before
    /// they will appear on the device!
    pub async fn clear_button_image(&self, key: u8) -> Result<(), AjazzError> {
        let device = self.device.lock().await;
        block_in_place(move || device.clear_button_image(key))
    }

    /// Sets blank images to every button, changes must be flushed with `.flush()` before
    /// they will appear on the device!
    pub async fn clear_all_button_images(&self) -> Result<(), AjazzError> {
        let device = self.device.lock().await;
        block_in_place(move || device.clear_all_button_images())
    }

    /// Sets specified button's image, changes must be flushed with `.flush()` before
    /// they will appear on the device!
    pub async fn set_button_image(
        &self,
        key: u8,
        image: DynamicImage,
    ) -> Result<(), AjazzError> {
        let image = convert_image_async(self.kind, image)?;
        let device = self.device.lock().await;
        block_in_place(move || device.set_button_image_data(key, &image))
    }

    /// Sets specified button's image, changes must be flushed with `.flush()` before
    /// they will appear on the device!
    pub async fn set_button_image_data(
        &self,
        key: u8,
        image_data: &[u8],
    ) -> Result<(), AjazzError> {
        let device = self.device.lock().await;
        block_in_place(move || device.set_button_image_data(key, image_data))
    }

    /// Sets an image on one of the four zones of the AKP05E_552A touchscreen strip.
    pub async fn set_touch_zone_image(
        &self,
        touch: u8,
        image: DynamicImage,
    ) -> Result<(), AjazzError> {
        let device = self.device.lock().await;
        block_in_place(move || device.set_touch_zone_image(touch, image))
    }

    /// Applies several image changes while holding the device lock once, then commits
    /// every cached image with a single flush.
    pub async fn apply_image_batch(
        &self,
        updates: Vec<DeviceImageUpdate>,
    ) -> Result<(), AjazzError> {
        self.ensure_healthy()?;
        let kind = self.kind;
        let prepared = block_in_place(move || {
            let mut encoder = self.encoder.lock().map_err(|_| AjazzError::PoisonError)?;
            updates
                .into_iter()
                .map(|update| match update {
                    DeviceImageUpdate::Button { key, image } => {
                        Ok(PreparedDeviceImageUpdate::Button {
                            key,
                            image_data: image
                                .map(|image| encoder.encode(kind.key_image_format(), image))
                                .transpose()?,
                        })
                    }
                    DeviceImageUpdate::TouchZone { touch, image } => {
                        let format = kind
                            .touch_zone_image_format()
                            .ok_or(AjazzError::UnsupportedOperation)?;
                        Ok(PreparedDeviceImageUpdate::TouchZone {
                            touch,
                            image_data: image
                                .map(|image| encoder.encode(format, image))
                                .transpose()?,
                        })
                    }
                })
                .collect::<Result<Vec<_>, AjazzError>>()
        })?;

        let device = self.device.lock().await;
        self.ensure_healthy()?;
        let result = block_in_place(|| {
            for update in prepared {
                match update {
                    PreparedDeviceImageUpdate::Button {
                        key,
                        image_data: Some(image_data),
                    } => device.set_button_image_data(key, &image_data)?,
                    PreparedDeviceImageUpdate::Button {
                        key,
                        image_data: None,
                    } => device.clear_button_image(key)?,
                    PreparedDeviceImageUpdate::TouchZone {
                        touch,
                        image_data: Some(image_data),
                    } => device.write_native_image_to_cache(touch, &image_data)?,
                    PreparedDeviceImageUpdate::TouchZone {
                        touch,
                        image_data: None,
                    } => device.clear_touch_zone_image(touch)?,
                }
            }
            device.flush_batch()
        });
        self.record_transport_result(&result);
        result
    }

    /// Clears one of the four zones of the AKP05E_552A touchscreen strip.
    pub async fn clear_touch_zone_image(&self, touch: u8) -> Result<(), AjazzError> {
        let device = self.device.lock().await;
        block_in_place(move || device.clear_touch_zone_image(touch))
    }

    /// Set logo image
    pub async fn set_logo_image(&self, image: DynamicImage) -> Result<(), AjazzError> {
        let device = self.device.lock().await;
        block_in_place(move || device.set_logo_image(image))
    }

    /// Sleeps the device
    pub async fn sleep(&self) -> Result<(), AjazzError> {
        let device = self.device.lock().await;
        block_in_place(move || device.sleep())
    }

    /// Make periodic events to the device, to keep it alive
    pub async fn keep_alive(&self) -> Result<(), AjazzError> {
        let device = self.device.lock().await;
        self.ensure_healthy()?;
        let result = block_in_place(|| device.keep_alive());
        self.record_transport_result(&result);
        result
    }

    /// Shutdown the device
    pub async fn shutdown(&self) -> Result<(), AjazzError> {
        let device = self.device.lock().await;
        block_in_place(move || device.shutdown())
    }

    /// Flushes the button's image to the device
    pub async fn flush(&self) -> Result<(), AjazzError> {
        let device = self.device.lock().await;
        block_in_place(move || device.flush())
    }

    /// Returns button state reader for this device
    pub fn get_reader(&self) -> Arc<AsyncDeviceStateReader> {
        Arc::new(AsyncDeviceStateReader {
            device: self.clone(),
            states: Mutex::new(DeviceState {
                buttons: vec![false; self.kind.key_count() as usize],
                encoders: vec![false; self.kind.encoder_count() as usize],
            }),
        })
    }
}

/// Button reader that keeps state of the Stream Deck and returns events instead of full states
pub struct AsyncDeviceStateReader {
    device: AsyncAjazz,
    states: Mutex<DeviceState>,
}

impl AsyncDeviceStateReader {
    /// Reads states and returns updates
    pub async fn read(&self, poll_rate: f32) -> Result<Vec<Event>, AjazzError> {
        let input = self.device.read_input(poll_rate).await?;
        let mut current_state = self.states.lock().await;

        let updates = handle_input_state_change(input, &mut current_state)?;
        Ok(updates)
    }

    /// Reads states with a blocking timeout and returns any resulting events.
    pub async fn read_timeout(&self, timeout: Duration) -> Result<Vec<Event>, AjazzError> {
        let input = self.device.read_input_timeout(timeout).await?;
        let mut current_state = self.states.lock().await;

        handle_input_state_change(input, &mut current_state)
    }
}
