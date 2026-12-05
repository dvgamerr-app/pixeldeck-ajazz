//! Keep other places pointing at a profile in step when it is renamed or deleted.
//! Port of `src-tauri/src/store/profiles/references.rs` and the application-profile update.

use crate::apps::ApplicationProfiles;
use crate::model::{ActionInstance, ActionKind, Profile};

use serde_json::{Map, Value};

/// Point a Switch Profile action at `new_id`, or clear it when `new_id` is `None`.
/// Only actions that target this device (or no device) are touched.
fn update_switch_profile(settings: &mut Map<String, Value>, device: &str, old_id: &str, new_id: Option<&str>) -> bool {
	let targets_device = settings.get("device").and_then(Value::as_str).is_none_or(|target| target.is_empty() || target == device);
	if !targets_device || settings.get("profile").and_then(Value::as_str) != Some(old_id) {
		return false;
	}
	match new_id {
		Some(new_id) => settings.insert("profile".to_owned(), Value::String(new_id.to_owned())),
		None => settings.remove("profile"),
	};
	true
}

/// Rename or drop `old_id` in a Profile Pagination page list, removing duplicates.
fn update_pagination(settings: &mut Map<String, Value>, old_id: &str, new_id: Option<&str>) -> bool {
	let Some(profiles) = settings.get_mut("profiles").and_then(Value::as_array_mut) else {
		return false;
	};
	let mut changed = false;
	let mut updated = Vec::with_capacity(profiles.len());
	for mut profile in profiles.drain(..) {
		if profile.as_str() == Some(old_id) {
			changed = true;
			let Some(new_id) = new_id else { continue };
			profile = Value::String(new_id.to_owned());
		}
		if !updated.contains(&profile) {
			updated.push(profile);
		}
	}
	*profiles = updated;
	changed
}

fn update_instance(instance: &mut ActionInstance, device: &str, old_id: &str, new_id: Option<&str>) -> bool {
	let mut changed = false;
	if let Some(settings) = instance.settings.as_object_mut() {
		match instance.kind {
			ActionKind::SwitchProfile => changed |= update_switch_profile(settings, device, old_id, new_id),
			ActionKind::ProfilePagination => changed |= update_pagination(settings, old_id, new_id),
			_ => {}
		}
	}
	for child in &mut instance.children {
		changed |= update_instance(child, device, old_id, new_id);
	}
	changed
}

/// Update every Switch Profile and Profile Pagination action of one profile. Returns whether anything changed.
pub fn update_profile(profile: &mut Profile, device: &str, old_id: &str, new_id: Option<&str>) -> bool {
	let mut changed = false;
	for instance in profile.keys.iter_mut().chain(&mut profile.sliders).flatten() {
		changed |= update_instance(instance, device, old_id, new_id);
	}
	changed
}

/// Re-point or drop application mappings of `device` to `old_id`; empty applications are removed.
pub fn update_applications(profiles: &mut ApplicationProfiles, device: &str, old_id: &str, new_id: Option<&str>) -> bool {
	let mut changed = false;
	for devices in profiles.values_mut() {
		if devices.get(device).map(String::as_str) == Some(old_id) {
			changed = true;
			match new_id {
				Some(new_id) => {
					devices.insert(device.to_owned(), new_id.to_owned());
				}
				None => {
					devices.remove(device);
				}
			}
		}
	}
	profiles.retain(|_, devices| !devices.is_empty());
	changed
}

#[cfg(test)]
mod tests {
	use super::*;
	use serde_json::json;

	fn with_settings(kind: ActionKind, settings: Value) -> ActionInstance {
		let mut instance = ActionInstance::new(kind);
		instance.settings = settings;
		instance
	}

	#[test]
	fn rename_updates_switch_profile_and_nested_pagination() {
		let mut multi = ActionInstance::new(ActionKind::Multi);
		multi.children.push(with_settings(ActionKind::SwitchProfile, json!({ "profile": "Old" })));
		let mut profile = Profile {
			keys: vec![Some(multi), Some(with_settings(ActionKind::SwitchProfile, json!({ "device": "sd-2", "profile": "Old" })))],
			sliders: vec![Some(with_settings(ActionKind::ProfilePagination, json!({ "profiles": ["Old", "New", "Other"] })))],
		};
		assert!(update_profile(&mut profile, "sd-1", "Old", Some("New")));
		assert_eq!(profile.keys[0].as_ref().unwrap().children[0].settings["profile"], "New");
		assert_eq!(profile.keys[1].as_ref().unwrap().settings["profile"], "Old", "another device's target is left alone");
		assert_eq!(profile.sliders[0].as_ref().unwrap().settings["profiles"], json!(["New", "Other"]), "duplicates are merged");
	}

	#[test]
	fn delete_clears_switch_profile_and_drops_the_page() {
		let mut profile = Profile {
			keys: vec![Some(with_settings(ActionKind::SwitchProfile, json!({ "profile": "Old" })))],
			sliders: vec![Some(with_settings(ActionKind::ProfilePagination, json!({ "profiles": ["Old", "Other"] })))],
		};
		assert!(update_profile(&mut profile, "sd-1", "Old", None));
		assert!(profile.keys[0].as_ref().unwrap().settings.get("profile").is_none());
		assert_eq!(profile.sliders[0].as_ref().unwrap().settings["profiles"], json!(["Other"]));
	}

	#[test]
	fn unrelated_profiles_are_unchanged() {
		let mut profile = Profile {
			keys: vec![Some(with_settings(ActionKind::SwitchProfile, json!({ "profile": "Work" })))],
			sliders: vec![],
		};
		assert!(!update_profile(&mut profile, "sd-1", "Old", Some("New")));
	}

	#[test]
	fn application_mappings_follow_renames_and_deletes() {
		let mut profiles = ApplicationProfiles::new();
		profiles.entry("Game".to_owned()).or_default().insert("sd-1".to_owned(), "Old".to_owned());
		profiles.entry("Game".to_owned()).or_default().insert("sd-2".to_owned(), "Old".to_owned());
		profiles.entry("Editor".to_owned()).or_default().insert("sd-1".to_owned(), "Old".to_owned());

		assert!(update_applications(&mut profiles, "sd-1", "Old", Some("New")));
		assert_eq!(profiles["Game"]["sd-1"], "New");
		assert_eq!(profiles["Game"]["sd-2"], "Old");

		assert!(update_applications(&mut profiles, "sd-1", "New", None));
		assert!(!profiles.contains_key("Editor"), "an application without mappings is removed");
		assert!(!profiles["Game"].contains_key("sd-1"));
	}
}
