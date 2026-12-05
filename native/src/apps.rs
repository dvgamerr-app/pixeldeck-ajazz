//! Application profiles: switch a device's profile while a given application is in front.
//! Port of `src-tauri/src/application_watcher.rs` without the plugin process tracking.

use std::collections::BTreeMap;

/// Application name -> device id -> profile id. The key `DEFAULT_APPLICATION` applies to every
/// application without its own entry.
pub type ApplicationProfiles = BTreeMap<String, BTreeMap<String, String>>;

pub const DEFAULT_APPLICATION: &str = "opendeck_default";

/// How often the foreground window is checked, as in the original.
pub const POLL_INTERVAL: std::time::Duration = std::time::Duration::from_millis(250);

/// What to do for one device when the foreground application changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolution {
	pub profile: String,
	/// Remember the profile in use now so it can be restored later.
	pub remember_current: bool,
	/// The remembered profile is being restored; forget it.
	pub restore_previous: bool,
}

/// The application's own mapping wins, then a remembered profile, then the default mapping.
pub fn resolve(profiles: &ApplicationProfiles, application: &str, device: &str, previous: Option<&str>) -> Option<Resolution> {
	if let Some(profile) = profiles.get(application).and_then(|devices| devices.get(device)) {
		return Some(Resolution {
			profile: profile.clone(),
			remember_current: previous.is_none(),
			restore_previous: false,
		});
	}
	if let Some(profile) = previous {
		return Some(Resolution {
			profile: profile.to_owned(),
			remember_current: false,
			restore_previous: true,
		});
	}
	profiles.get(DEFAULT_APPLICATION).and_then(|devices| devices.get(device)).map(|profile| Resolution {
		profile: profile.clone(),
		remember_current: false,
		restore_previous: false,
	})
}

/// Name of the foreground application, or empty when it cannot be read.
pub fn foreground_application() -> String {
	active_win_pos_rs::get_active_window().map(|window| window.app_name).unwrap_or_default()
}

/// Whether an application should be offered in the list. The app itself is never offered
/// (the original excluded names starting with "opendeck").
pub fn is_listable(application: &str) -> bool {
	let lower = application.to_lowercase();
	!application.trim().is_empty() && !lower.starts_with("pixeldeck") && !lower.starts_with("opendeck")
}

#[cfg(test)]
mod tests {
	use super::*;

	fn profiles() -> ApplicationProfiles {
		let mut profiles = ApplicationProfiles::new();
		profiles.entry("Game".to_owned()).or_default().insert("sd-1".to_owned(), "Gaming".to_owned());
		profiles.entry(DEFAULT_APPLICATION.to_owned()).or_default().insert("sd-1".to_owned(), "Work".to_owned());
		profiles
	}

	#[test]
	fn mapped_application_switches_and_remembers_the_current_profile() {
		assert_eq!(
			resolve(&profiles(), "Game", "sd-1", None),
			Some(Resolution {
				profile: "Gaming".to_owned(),
				remember_current: true,
				restore_previous: false
			})
		);
	}

	#[test]
	fn mapped_application_does_not_overwrite_an_existing_memory() {
		assert!(!resolve(&profiles(), "Game", "sd-1", Some("Main")).unwrap().remember_current);
	}

	#[test]
	fn leaving_a_mapped_application_restores_the_remembered_profile() {
		assert_eq!(
			resolve(&profiles(), "Editor", "sd-1", Some("Main")),
			Some(Resolution {
				profile: "Main".to_owned(),
				remember_current: false,
				restore_previous: true
			})
		);
	}

	#[test]
	fn unmapped_application_uses_the_default_mapping() {
		assert_eq!(resolve(&profiles(), "Editor", "sd-1", None).unwrap().profile, "Work");
	}

	#[test]
	fn unknown_device_has_no_resolution() {
		assert_eq!(resolve(&profiles(), "Game", "sd-2", None), None);
	}

	#[test]
	fn the_app_itself_is_not_listed() {
		assert!(!is_listable("pixeldeck-native"));
		assert!(!is_listable("   "));
		assert!(is_listable("Code"));
	}
}
