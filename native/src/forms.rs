//! Settings forms for the built-in actions. Each list mirrors the fields of the action's former
//! HTML property inspector, with the same setting keys, so the action code reads them unchanged.

use crate::model::ActionKind;

use serde_json::{json, Value};

#[derive(Debug, Clone, Copy)]
pub enum FieldKind {
	Text {
		placeholder: &'static str,
	},
	MultiLine {
		placeholder: &'static str,
	},
	/// Stored as a number, or `""` when empty (like `<input type="number">`).
	Number {
		placeholder: &'static str,
	},
	Toggle,
	/// String values.
	Choice(&'static [(&'static str, &'static str)]),
	/// Numeric values.
	NumberChoice(&'static [(i64, &'static str)]),
	Range {
		min: i64,
		max: i64,
		default: i64,
		suffix: &'static str,
	},
	/// An ordered list of the device's profiles (Profile Pagination).
	Profiles,
	/// Pick an item from a list the action sent to its inspector (`list` key of that data).
	/// Stores the item's `id` (or the whole item with `whole`); `request` is sent to the
	/// action with the chosen id, as the Discord inspector did for channels.
	Lookup {
		list: &'static str,
		label: &'static str,
		whole: bool,
		request: Option<&'static str>,
	},
}

#[derive(Debug, Clone, Copy)]
pub struct Field {
	pub key: &'static str,
	pub label: &'static str,
	pub kind: FieldKind,
}

/// A struct literal, so the field lists below can be `&'static` constants.
macro_rules! field {
	($key:expr, $label:expr, $kind:expr $(,)?) => {
		Field {
			key: $key,
			label: $label,
			kind: $kind,
		}
	};
}

const CURRENCIES: &[(&str, &str)] = &[
	("AED", "AED"),
	("AUD", "AUD"),
	("BRL", "BRL"),
	("CAD", "CAD"),
	("CHF", "CHF"),
	("CNY", "CNY"),
	("DKK", "DKK"),
	("EUR", "EUR"),
	("GBP", "GBP"),
	("HKD", "HKD"),
	("IDR", "IDR"),
	("INR", "INR"),
	("JPY", "JPY"),
	("KRW", "KRW"),
	("MXN", "MXN"),
	("MYR", "MYR"),
	("NOK", "NOK"),
	("NZD", "NZD"),
	("PHP", "PHP"),
	("PLN", "PLN"),
	("RUB", "RUB"),
	("SAR", "SAR"),
	("SEK", "SEK"),
	("SGD", "SGD"),
	("THB", "THB"),
	("TRY", "TRY"),
	("USD", "USD"),
	("VND", "VND"),
	("ZAR", "ZAR"),
];

const MARKET_INTERVALS: &[(i64, &str)] = &[(5000, "5 s"), (10000, "10 s"), (15000, "15 s"), (30000, "30 s"), (60000, "1 min"), (300000, "5 min")];

pub fn fields(kind: ActionKind) -> &'static [Field] {
	use FieldKind::*;
	match kind {
		ActionKind::Multi | ActionKind::Toggle | ActionKind::AiLimitUsage => &[],
		ActionKind::RunCommand => &[
			field!("down", "Key down / dial press", Text { placeholder: "Command" }),
			field!("up", "Key up / dial release", Text { placeholder: "Command" }),
			field!("rotate", "Dial rotate (%d is replaced with the ticks)", Text { placeholder: "Command" }),
			field!("file", "Write output to file", Text { placeholder: "Path" }),
			field!("show", "Show output as title", Toggle),
		],
		ActionKind::InputSimulation => &[
			field!(
				"down",
				"Key down / dial press",
				MultiLine {
					placeholder: "Input to be executed on key down"
				}
			),
			field!(
				"up",
				"Key up / dial release",
				MultiLine {
					placeholder: "Input to be executed on key up"
				}
			),
			field!(
				"anticlockwise",
				"Dial rotate anticlockwise",
				MultiLine {
					placeholder: "Input to be executed on dial rotate anticlockwise"
				}
			),
			field!(
				"clockwise",
				"Dial rotate clockwise",
				MultiLine {
					placeholder: "Input to be executed on dial rotate clockwise"
				}
			),
		],
		ActionKind::SwitchProfile => &[
			field!("device", "Device", Text { placeholder: "This device" }),
			field!("profile", "Profile", Text { placeholder: "Default" }),
		],
		ActionKind::ProfilePagination => &[field!("profiles", "Pages", Profiles)],
		ActionKind::DeviceBrightness => &[
			field!("action", "Action", Choice(&[("set", "Set"), ("increase", "Increase"), ("decrease", "Decrease")])),
			field!(
				"value",
				"Value",
				Range {
					min: 0,
					max: 100,
					default: 50,
					suffix: "%"
				}
			),
		],
		ActionKind::SystemMonitor => &[
			field!(
				"metric",
				"Metric",
				Choice(&[
					("overview", "Overview"),
					("cpu", "CPU"),
					("gpu", "GPU"),
					("memory", "Memory"),
					("cpu-temperature", "CPU temp"),
					("gpu-temperature", "GPU temp"),
				]),
			),
			field!("mode", "Display mode", Choice(&[("compact", "Compact"), ("normal", "Normal"), ("full", "Full")])),
		],
		ActionKind::SystemVolume => &[field!(
			"step",
			"Step",
			Range {
				min: 1,
				max: 20,
				default: 2,
				suffix: "%"
			}
		)],
		ActionKind::GoldPrice => &[
			field!("currency", "Currency", Choice(&[("USD", "USD"), ("THB", "THB")])),
			field!("interval", "Refresh", NumberChoice(&[(3, "3 s"), (6, "6 s"), (9, "9 s"), (15, "15 s")])),
		],
		ActionKind::CurrencyRate => &[
			field!("from", "From", Choice(CURRENCIES)),
			field!("to", "To", Choice(CURRENCIES)),
			field!("interval", "Refresh", NumberChoice(MARKET_INTERVALS)),
		],
		ActionKind::StockPrice => &[
			field!("symbol", "Symbol", Text { placeholder: "AAPL" }),
			field!("displayName", "Display name", Text { placeholder: "Optional" }),
			field!("cost", "Purchase cost", Number { placeholder: "Optional" }),
			field!("qty", "Quantity", Number { placeholder: "Optional" }),
			field!("interval", "Refresh", NumberChoice(MARKET_INTERVALS)),
		],
		ActionKind::AirQuality => &[
			field!("apiKey", "IQAir API key", Text { placeholder: "Community API key" }),
			field!("lat", "Latitude (API)", Number { placeholder: "13.72" }),
			field!("lon", "Longitude (API)", Number { placeholder: "100.41" }),
			field!(
				"url",
				"IQAir location URL (without API key)",
				Text {
					placeholder: "https://www.iqair.com/..."
				}
			),
			field!(
				"interval",
				"Refresh",
				NumberChoice(&[(300000, "5 min"), (900000, "15 min"), (3600000, "1 h"), (14400000, "4 h"), (21600000, "6 h"), (43200000, "12 h")])
			),
		],
		ActionKind::PowerShell => &[
			field!("script", "Script name", Text { placeholder: "MyScript" }),
			field!("label", "Key label", Text { placeholder: "Optional" }),
		],
		ActionKind::Weather => &[
			field!(
				"primary",
				"Main value",
				Choice(&[("temperature", "Temperature"), ("apparent", "Feels like"), ("wind", "Wind speed"), ("rain", "Rain chance")])
			),
			field!("showIcon", "Show weather icon", Toggle),
			field!("showCondition", "Show condition", Toggle),
			field!("showTemperature", "Show temperature", Toggle),
			field!("showApparent", "Show feels like", Toggle),
			field!("showWind", "Show wind speed", Toggle),
			field!("showRain", "Show rain chance", Toggle),
			field!("lat", "Latitude", Number { placeholder: "13.72" }),
			field!("lon", "Longitude", Number { placeholder: "100.41" }),
			field!("interval", "Refresh", NumberChoice(&[(900000, "15 min"), (1800000, "30 min"), (3600000, "1 h")])),
		],
		ActionKind::WorkHours => &[field!("startH", "Start hour", Number { placeholder: "9" }), field!("endH", "End hour", Number { placeholder: "18" })],
		ActionKind::DiscordVolume => &[
			field!("device_type", "Device", Choice(&[("Input", "Input"), ("Output", "Output")])),
			field!("action_type", "Action", Choice(&[("Increase", "Increase"), ("Decrease", "Decrease"), ("Set", "Set")])),
			field!(
				"step_size",
				"Step",
				Range {
					min: 1,
					max: 25,
					default: 5,
					suffix: "%"
				}
			),
			field!(
				"set_volume",
				"Set to",
				Range {
					min: 0,
					max: 200,
					default: 100,
					suffix: "%"
				}
			),
		],
		ActionKind::DiscordUserVolume => &[
			field!(
				"user_id",
				"User",
				Lookup {
					list: "users",
					label: "nick",
					whole: false,
					request: None
				}
			),
			field!("action_type", "Action", Choice(&[("Increase", "Increase"), ("Decrease", "Decrease"), ("Set", "Set"), ("Mute", "Mute")])),
			field!(
				"step_size",
				"Step",
				Range {
					min: 1,
					max: 25,
					default: 5,
					suffix: "%"
				}
			),
			field!(
				"set_volume",
				"Set to",
				Range {
					min: 0,
					max: 200,
					default: 100,
					suffix: "%"
				}
			),
		],
		ActionKind::DiscordAudioDevice => &[
			field!("target", "Set", Choice(&[("Input", "Input"), ("Output", "Output"), ("Both", "Both")])),
			field!(
				"input_device_id",
				"Input device",
				Lookup {
					list: "input_devices",
					label: "name",
					whole: false,
					request: None
				}
			),
			field!(
				"output_device_id",
				"Output device",
				Lookup {
					list: "output_devices",
					label: "name",
					whole: false,
					request: None
				}
			),
		],
		ActionKind::DiscordTextChannel | ActionKind::DiscordVoiceChannel => &[
			field!(
				"guild_id",
				"Server",
				Lookup {
					list: "guilds",
					label: "name",
					whole: false,
					request: Some("request_channels")
				}
			),
			field!(
				"channel_id",
				"Channel",
				Lookup {
					list: "channels",
					label: "name",
					whole: false,
					request: None
				}
			),
		],
		ActionKind::DiscordSoundboard => &[field!(
			"sound",
			"Sound",
			Lookup {
				list: "sounds",
				label: "name",
				whole: true,
				request: None
			}
		)],
		ActionKind::DiscordNotifications => &[field!(
			"action_type",
			"On press",
			Choice(&[
				("DoNothing", "Do nothing"),
				("Clear", "Clear"),
				("OpenAndClear", "Open and clear"),
				("CycleRecentFirst", "Cycle, recent first"),
				("CycleOldestFirst", "Cycle, oldest first")
			])
		)],
		_ => &[],
	}
}

/// A short help line shown under the form, from the original inspector.
pub fn note(kind: ActionKind) -> Option<&'static str> {
	match kind {
		ActionKind::InputSimulation => Some("Input uses the enigo token format, e.g. [Text(\"hello\"), Key(Return, Click)]."),
		ActionKind::SystemVolume => Some("Adjust the amount changed by each dial step."),
		ActionKind::GoldPrice => Some("Pressing the key opens the XAUUSD chart. Network refreshes are shared across identical keys."),
		ActionKind::CurrencyRate => Some("Press the key to refresh immediately."),
		ActionKind::AirQuality => Some("Community API: US AQI, temperature (°C), wind (km/h) and humidity for the nearest city. All API actions share a saved budget: 5/min, 500/24h, 10,000/31 days. Press to refresh within this budget; the last reading stays visible while waiting. Without a key, the location URL is used. Free API has no PM2.5 concentration."),
		ActionKind::StockPrice => Some("When cost and quantity are set, the key shows the position P/L. Without them, it shows daily change."),
		ActionKind::PowerShell => Some("Runs scripts/<name>.ps1 next to the app with no console window."),
		ActionKind::Weather => Some("Choose the main value and additional readings. The main value is not repeated below. Wind is in km/h. Defaults to Nong Khaem, Bangkok."),
		ActionKind::WorkHours => Some("The clock updates once per minute."),
		ActionKind::AiLimitUsage => Some("Shows Codex and Claude together: quota window, percentage left, and time until reset. Install hooks in Settings → AI Usage; press the dial to refresh."),
		_ => None,
	}
}

/// Settings a fresh instance starts with. The widget inspector saved these on first open; the
/// Starter Pack actions start empty and fall back to defaults in code.
pub fn defaults(kind: ActionKind) -> Value {
	match kind {
		ActionKind::GoldPrice => json!({ "interval": 15, "currency": "USD" }),
		ActionKind::CurrencyRate => json!({ "from": "USD", "to": "THB", "interval": 10000 }),
		ActionKind::StockPrice => json!({ "symbol": "AAPL", "displayName": "", "cost": "", "qty": "", "interval": 10000 }),
		ActionKind::AirQuality => json!({ "apiKey": "", "lat": "13.72", "lon": "100.41", "url": "https://www.iqair.com/th-en/thailand/bangkok/nong-khaem", "interval": 3600000 }),
		ActionKind::PowerShell => json!({ "script": "", "label": "" }),
		ActionKind::Weather => {
			json!({ "lat": "13.72", "lon": "100.41", "interval": 1800000, "primary": "temperature", "showIcon": true, "showCondition": true, "showTemperature": true, "showApparent": true, "showWind": true, "showRain": true })
		}
		ActionKind::WorkHours => json!({ "startH": 9, "endH": 18 }),
		_ => json!({}),
	}
}

/// The text shown in an input for a stored value.
pub fn display(value: Option<&Value>) -> String {
	match value {
		Some(Value::String(text)) => text.clone(),
		Some(Value::Number(number)) => number.to_string(),
		Some(Value::Bool(flag)) => flag.to_string(),
		_ => String::new(),
	}
}

/// The value stored for an input's text.
pub fn parse(kind: FieldKind, text: &str) -> Value {
	match kind {
		FieldKind::Number { .. } => {
			let trimmed = text.trim();
			if trimmed.is_empty() {
				return Value::String(String::new());
			}
			if let Ok(integer) = trimmed.parse::<i64>() {
				return json!(integer);
			}
			trimmed
				.parse::<f64>()
				.ok()
				.and_then(serde_json::Number::from_f64)
				.map_or_else(|| Value::String(trimmed.to_owned()), Value::Number)
		}
		_ => Value::String(text.to_owned()),
	}
}

/// Profile Pagination's selected pages, in order, without blanks or duplicates.
pub fn profile_list(settings: &Value) -> Vec<String> {
	let mut profiles: Vec<String> = Vec::new();
	for profile in settings.get("profiles").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str) {
		if !profile.is_empty() && !profiles.iter().any(|existing| existing == profile) {
			profiles.push(profile.to_owned());
		}
	}
	profiles
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn every_action_has_a_form_definition() {
		for kind in ActionKind::ALL {
			let keys: Vec<_> = fields(kind).iter().map(|field| field.key).collect();
			let mut unique = keys.clone();
			unique.sort();
			unique.dedup();
			assert_eq!(keys.len(), unique.len(), "{kind:?} has duplicate keys");
		}
	}

	#[test]
	fn widget_defaults_cover_their_fields() {
		for kind in [
			ActionKind::GoldPrice,
			ActionKind::CurrencyRate,
			ActionKind::StockPrice,
			ActionKind::AirQuality,
			ActionKind::PowerShell,
			ActionKind::Weather,
			ActionKind::WorkHours,
			ActionKind::AiLimitUsage,
		] {
			let defaults = defaults(kind);
			for field in fields(kind) {
				assert!(defaults.get(field.key).is_some(), "{kind:?} lacks a default for {}", field.key);
			}
		}
	}

	#[test]
	fn number_fields_store_numbers_or_empty_text() {
		let number = FieldKind::Number { placeholder: "" };
		assert_eq!(parse(number, "12"), json!(12));
		assert_eq!(parse(number, "13.5"), json!(13.5));
		assert_eq!(parse(number, " "), json!(""));
		assert_eq!(parse(FieldKind::Text { placeholder: "" }, "12"), json!("12"));
	}

	#[test]
	fn profile_list_keeps_order_and_drops_blanks_and_duplicates() {
		assert_eq!(profile_list(&json!({ "profiles": ["Work", "Gaming", "Work", ""] })), ["Work", "Gaming"]);
		assert!(profile_list(&json!({})).is_empty());
	}
}
