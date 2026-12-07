//! Settings and profiles on disk, as JSON under one root directory.
//!
//! Layout:
//! - `settings.json`
//! - `devices/<device id>.json` holds the selected profile of that device
//! - `profiles/<device id>/<profile id>.json`; a `/` in a profile id is a folder

use crate::model::{DeviceInfo, Profile};

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context as _};
use serde::{Deserialize, Serialize};

pub const DEFAULT_PROFILE: &str = "Default";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
	pub language: String,
	pub brightness: u8,
	pub darktheme: bool,
	/// Keep running in the tray when the window closes.
	pub background: bool,
	pub autolaunch: bool,
	/// Do not connect to any device.
	pub disabledevices: bool,
}

impl Default for Settings {
	fn default() -> Self {
		Self {
			language: "en".to_owned(),
			brightness: 50,
			darktheme: true,
			background: true,
			autolaunch: false,
			disabledevices: false,
		}
	}
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct DeviceState {
	selected_profile: String,
}

#[derive(Debug, Clone)]
pub struct Store {
	root: PathBuf,
}

impl Store {
	pub fn new(root: impl Into<PathBuf>) -> Self {
		Self { root: root.into() }
	}

	/// `<config dir>/pixeldeck-native`.
	pub fn default_root() -> anyhow::Result<PathBuf> {
		Ok(dirs::config_dir().context("no config directory on this system")?.join("pixeldeck-native"))
	}

	pub fn root(&self) -> &Path {
		&self.root
	}

	pub fn log_dir(&self) -> PathBuf {
		self.root.join("logs")
	}

	pub fn settings(&self) -> anyhow::Result<Settings> {
		Ok(read_json(&self.root.join("settings.json"))?.unwrap_or_default())
	}

	pub fn save_settings(&self, settings: &Settings) -> anyhow::Result<()> {
		write_json(&self.root.join("settings.json"), settings)
	}

	/// Every profile id of a device, sorted, always including the selected one.
	pub fn list_profiles(&self, device_id: &str) -> anyhow::Result<Vec<String>> {
		let dir = self.root.join("profiles").join(device_id);
		let mut ids = Vec::new();
		collect_profiles(&dir, &dir, &mut ids)?;
		let selected = self.selected_profile(device_id)?;
		if !ids.contains(&selected) {
			ids.push(selected);
		}
		ids.sort();
		Ok(ids)
	}

	/// The stored profile fitted to the device, or an empty one if it does not exist yet.
	pub fn load_profile(&self, device: &DeviceInfo, id: &str) -> anyhow::Result<Profile> {
		let mut profile = read_json::<Profile>(&self.profile_path(&device.id, id)?)?.unwrap_or_default();
		profile.fit(device);
		Ok(profile)
	}

	pub fn save_profile(&self, device_id: &str, id: &str, profile: &Profile) -> anyhow::Result<()> {
		write_json(&self.profile_path(device_id, id)?, profile)
	}

	pub fn delete_profile(&self, device_id: &str, id: &str) -> anyhow::Result<()> {
		if self.selected_profile(device_id)? == id {
			bail!("the selected profile cannot be deleted");
		}
		match fs::remove_file(self.profile_path(device_id, id)?) {
			Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error.into()),
			_ => Ok(()),
		}
	}

	pub fn rename_profile(&self, device_id: &str, from: &str, to: &str) -> anyhow::Result<()> {
		validate_new_profile_id(to)?;
		let target = self.profile_path(device_id, to)?;
		if target.exists() {
			bail!("a profile named {to} already exists");
		}
		let source = self.profile_path(device_id, from)?;
		if source.exists() {
			if let Some(parent) = target.parent() {
				fs::create_dir_all(parent)?;
			}
			fs::rename(source, target)?;
		}
		if self.selected_profile(device_id)? == from {
			self.set_selected_profile(device_id, to)?;
		}
		Ok(())
	}

	pub fn application_profiles(&self) -> anyhow::Result<crate::apps::ApplicationProfiles> {
		Ok(read_json(&self.root.join("applications.json"))?.unwrap_or_default())
	}

	pub fn save_application_profiles(&self, profiles: &crate::apps::ApplicationProfiles) -> anyhow::Result<()> {
		write_json(&self.root.join("applications.json"), profiles)
	}

	/// A built-in plugin's global settings (`Value::Null` when never saved).
	pub fn global_settings(&self, plugin: &str) -> anyhow::Result<serde_json::Value> {
		validate_segment(plugin)?;
		Ok(read_json(&self.root.join("global").join(format!("{plugin}.json")))?.unwrap_or_default())
	}

	pub fn save_global_settings(&self, plugin: &str, value: &serde_json::Value) -> anyhow::Result<()> {
		validate_segment(plugin)?;
		write_json(&self.root.join("global").join(format!("{plugin}.json")), value)
	}

	pub fn startup_project(&self, device_id: &str) -> anyhow::Result<crate::startup::Project> {
		validate_segment(device_id)?;
		Ok(read_json(&self.root.join("startup").join(format!("{device_id}.json")))?.unwrap_or_default())
	}

	pub fn save_startup_project(&self, device_id: &str, project: &crate::startup::Project) -> anyhow::Result<()> {
		validate_segment(device_id)?;
		write_json(&self.root.join("startup").join(format!("{device_id}.json")), project)
	}

	pub fn selected_profile(&self, device_id: &str) -> anyhow::Result<String> {
		let state = read_json::<DeviceState>(&self.device_path(device_id)?)?;
		Ok(state
			.map(|state| state.selected_profile)
			.filter(|id| validate_profile_id(id).is_ok())
			.unwrap_or_else(|| DEFAULT_PROFILE.to_owned()))
	}

	pub fn set_selected_profile(&self, device_id: &str, id: &str) -> anyhow::Result<()> {
		validate_profile_id(id)?;
		write_json(&self.device_path(device_id)?, &DeviceState { selected_profile: id.to_owned() })
	}

	fn device_path(&self, device_id: &str) -> anyhow::Result<PathBuf> {
		validate_segment(device_id)?;
		Ok(self.root.join("devices").join(format!("{device_id}.json")))
	}

	fn profile_path(&self, device_id: &str, id: &str) -> anyhow::Result<PathBuf> {
		validate_segment(device_id)?;
		validate_profile_id(id)?;
		let mut path = self.root.join("profiles").join(device_id);
		for segment in id.split('/') {
			path.push(segment);
		}
		path.set_extension("json");
		Ok(path)
	}
}

/// A profile id is one or more `/`-separated names; none may escape the device directory.
pub fn validate_profile_id(id: &str) -> anyhow::Result<()> {
	id.split('/').try_for_each(validate_segment)
}

/// New names cannot contain the separator used by action contexts.
pub fn validate_new_profile_id(id: &str) -> anyhow::Result<()> {
	validate_profile_id(id)?;
	if id.contains('.') {
		bail!("profile names cannot contain '.'");
	}
	Ok(())
}

fn validate_segment(segment: &str) -> anyhow::Result<()> {
	let trimmed = segment.trim();
	if trimmed.is_empty() || trimmed != segment || segment == "." || segment == ".." || segment.contains(['\\', ':', '<', '>', '"', '|', '?', '*']) {
		bail!("invalid name: {segment:?}");
	}
	Ok(())
}

fn collect_profiles(base: &Path, dir: &Path, ids: &mut Vec<String>) -> anyhow::Result<()> {
	let entries = match fs::read_dir(dir) {
		Ok(entries) => entries,
		Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
		Err(error) => return Err(error.into()),
	};
	for entry in entries {
		let path = entry?.path();
		if path.is_dir() {
			collect_profiles(base, &path, ids)?;
		} else if path.extension().is_some_and(|extension| extension == "json") {
			let relative = path.strip_prefix(base)?.with_extension("");
			let id = relative.components().map(|component| component.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/");
			ids.push(id);
		}
	}
	Ok(())
}

fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> anyhow::Result<Option<T>> {
	match fs::read(path) {
		Ok(bytes) => Ok(Some(serde_json::from_slice(&bytes).with_context(|| format!("failed to parse {}", path.display()))?)),
		Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
		Err(error) => Err(error).with_context(|| format!("failed to read {}", path.display())),
	}
}

/// Write to a sibling temporary file, then rename over the target so a crash never leaves half a file.
pub(crate) fn write_json<T: Serialize>(path: &Path, value: &T) -> anyhow::Result<()> {
	if let Some(parent) = path.parent() {
		fs::create_dir_all(parent)?;
	}
	// Unique per process, so two writers never rename each other's temporary file.
	let temporary = path.with_extension(format!("json.{}.tmp", std::process::id()));
	fs::write(&temporary, serde_json::to_vec_pretty(value)?)?;
	fs::rename(&temporary, path).with_context(|| format!("failed to write {}", path.display()))
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::model::{ActionInstance, ActionKind};

	fn device() -> DeviceInfo {
		DeviceInfo {
			id: "sd-123".to_owned(),
			name: "Ajazz AKP05E_552A".to_owned(),
			rows: 2,
			columns: 5,
			encoders: 4,
			startup_image: None,
		}
	}

	#[test]
	fn missing_settings_fall_back_to_defaults() {
		let dir = tempfile::tempdir().unwrap();
		assert_eq!(Store::new(dir.path()).settings().unwrap(), Settings::default());
	}

	#[test]
	fn settings_round_trip() {
		let dir = tempfile::tempdir().unwrap();
		let store = Store::new(dir.path());
		let settings = Settings {
			brightness: 80,
			..Settings::default()
		};
		store.save_settings(&settings).unwrap();
		assert_eq!(store.settings().unwrap(), settings);
	}

	#[test]
	fn new_device_lists_only_the_default_profile() {
		let dir = tempfile::tempdir().unwrap();
		assert_eq!(Store::new(dir.path()).list_profiles("sd-123").unwrap(), vec![DEFAULT_PROFILE]);
	}

	#[test]
	fn profiles_in_folders_are_listed_with_slashes() {
		let dir = tempfile::tempdir().unwrap();
		let store = Store::new(dir.path());
		let device = device();
		store.save_profile(&device.id, "Games/Racing", &Profile::for_device(&device)).unwrap();
		store.save_profile(&device.id, "Work", &Profile::for_device(&device)).unwrap();
		assert_eq!(store.list_profiles(&device.id).unwrap(), vec!["Default", "Games/Racing", "Work"]);
	}

	#[test]
	fn saved_profile_loads_back_fitted_to_the_device() {
		let dir = tempfile::tempdir().unwrap();
		let store = Store::new(dir.path());
		let device = device();
		let profile = Profile {
			keys: vec![Some(ActionInstance::new(ActionKind::Multi))],
			..Profile::default()
		};
		store.save_profile(&device.id, DEFAULT_PROFILE, &profile).unwrap();
		let loaded = store.load_profile(&device, DEFAULT_PROFILE).unwrap();
		assert_eq!(loaded.keys.len(), 10);
		assert_eq!(loaded.sliders.len(), 4);
		assert_eq!(loaded.keys[0].as_ref().unwrap().kind, ActionKind::Multi);
	}

	#[test]
	fn application_profiles_and_startup_projects_round_trip() {
		let dir = tempfile::tempdir().unwrap();
		let store = Store::new(dir.path());
		let mut profiles = crate::apps::ApplicationProfiles::new();
		profiles.entry("Game".to_owned()).or_default().insert("sd-123".to_owned(), "Gaming".to_owned());
		store.save_application_profiles(&profiles).unwrap();
		assert_eq!(store.application_profiles().unwrap(), profiles);

		let project = crate::startup::Project {
			layers: vec![crate::startup::Layer::new("1".into(), "logo".into(), "data:image/png;base64,".into())],
		};
		store.save_startup_project("sd-123", &project).unwrap();
		assert_eq!(store.startup_project("sd-123").unwrap(), project);
		assert!(store.startup_project("..").is_err());
	}

	#[test]
	fn selected_profile_cannot_be_deleted() {
		let dir = tempfile::tempdir().unwrap();
		let store = Store::new(dir.path());
		assert!(store.delete_profile("sd-123", DEFAULT_PROFILE).is_err());
	}

	#[test]
	fn renaming_the_selected_profile_moves_the_selection() {
		let dir = tempfile::tempdir().unwrap();
		let store = Store::new(dir.path());
		let device = device();
		store.save_profile(&device.id, DEFAULT_PROFILE, &Profile::for_device(&device)).unwrap();
		store.rename_profile(&device.id, DEFAULT_PROFILE, "Main").unwrap();
		assert_eq!(store.selected_profile(&device.id).unwrap(), "Main");
		assert_eq!(store.list_profiles(&device.id).unwrap(), vec!["Main"]);
	}

	#[test]
	fn profile_ids_cannot_escape_the_device_directory() {
		for id in ["..", "a/../b", "", "/abs", "a\\b", " padded", "a//b"] {
			assert!(validate_profile_id(id).is_err(), "{id:?} must be rejected");
		}
		assert!(validate_profile_id("Folder/Name").is_ok());
	}

	#[test]
	fn new_profiles_reject_dots_without_rejecting_plugin_names() {
		for name in ["Work.v2", "Work.v2/Main", "Work/Main.v2"] {
			assert!(validate_new_profile_id(name).is_err(), "{name}");
		}
		assert!(validate_new_profile_id("Work/Main").is_ok());
		let directory = tempfile::tempdir().unwrap();
		let store = Store::new(directory.path());
		store.save_global_settings("me.amankhanna.oadiscord", &serde_json::json!({})).unwrap();
		assert!(store.rename_profile("sd-123", DEFAULT_PROFILE, "Work.v2").is_err());
	}
}
