mod ai_usage;
mod weather_icons;

use jiff::{civil::Weekday, ZonedDateTime};
use serde_json::Value as SettingsValue;

use crate::builtin::widgets::{
	model::{setting_i64, setting_string, ActionKind, AirQualityData, CurrencyData, GoldData, StockData, WeatherData, WidgetData},
	pixel::{data_uri, text_path},
};

const CYAN: &str = "#20e3ff";
const MAGENTA: &str = "#ff4fd8";
const YELLOW: &str = "#facc15";
const GREEN: &str = "#22c55e";
const RED: &str = "#ff3155";
const WHITE: &str = "#f8fafc";
const MUTED: &str = "#8c9aaa";

fn shell(accent: &str, content: &str) -> String {
	data_uri(&format!(
		r##"<svg xmlns="http://www.w3.org/2000/svg" width="144" height="144" viewBox="0 0 144 144" shape-rendering="crispEdges">
<rect width="144" height="144" fill="#000"/>
<path d="M9 9h126v5H9z" fill="{accent}"/>
{content}
</svg>"##
	))
}

fn clipped(value: &str, max: usize) -> String {
	let mut characters = value.trim().chars();
	let mut result: String = characters.by_ref().take(max).collect();
	if characters.next().is_some() && max > 1 {
		result.pop();
		result.push('~');
	}
	result
}

fn signed(value: f64, decimals: usize) -> String {
	format!("{value:+.*}%", decimals)
}

fn number_2(value: f64) -> String {
	let value = if value.abs() < 0.005 { 0.0 } else { value };
	let formatted = format!("{value:.2}");
	let (integer, decimals) = formatted.split_once('.').unwrap_or((&formatted, "00"));
	let (sign, digits) = integer.strip_prefix('-').map_or(("", integer), |digits| ("-", digits));
	let mut reversed = String::with_capacity(digits.len() + digits.len() / 3);
	for (index, character) in digits.chars().rev().enumerate() {
		if index > 0 && index % 3 == 0 {
			reversed.push(',');
		}
		reversed.push(character);
	}
	let grouped: String = reversed.chars().rev().collect();
	format!("{sign}{grouped}.{decimals}")
}

fn signed_number_2(value: f64) -> String {
	if value >= 0.0 {
		format!("+{}", number_2(value))
	} else {
		number_2(value)
	}
}

fn status(kind: ActionKind, status: &str, accent: &str) -> String {
	if kind == ActionKind::AiLimitUsage {
		return ai_usage::status(status);
	}
	let label = match kind {
		ActionKind::Gold => "GOLD",
		ActionKind::Currency => "FX RATE",
		ActionKind::Stock => "STOCK",
		ActionKind::AirQuality => "AIR QUALITY",
		ActionKind::Weather => "WEATHER",
		ActionKind::WorkHours => "WORK CLOCK",
		_ => "WIDGET",
	};
	let content = format!(
		"{}{}<path d=\"M42 91h60\" stroke=\"{accent}\" stroke-width=\"5\" stroke-dasharray=\"8 6\"/>",
		text_path(label, 72.0, 62, 14, WHITE),
		text_path(status, 72.0, 116, 10, MUTED),
	);
	shell(accent, &content)
}

pub fn loading(kind: ActionKind) -> String {
	status(kind, "LOADING", CYAN)
}

/// Shown only when a widget has never received data and its source is currently
/// unreachable. Refreshes that fail with a frame already on screen keep that frame.
pub fn offline(kind: ActionKind) -> String {
	status(kind, "OFFLINE", MUTED)
}

pub fn error(message: &str) -> String {
	let label = "DATA ERROR";
	let content = format!(
		"{}{}{}",
		text_path("!", 72.0, 70, 44, RED),
		text_path(label, 72.0, 101, 13, RED),
		text_path(&clipped(message, 22).to_uppercase(), 72.0, 122, 7, MUTED),
	);
	shell(RED, &content)
}

pub fn widget(kind: ActionKind, data: &WidgetData, settings: &SettingsValue) -> String {
	match (kind, data) {
		(ActionKind::Gold, WidgetData::Gold(data)) => gold(data, settings),
		(ActionKind::Currency, WidgetData::Currency(data)) => currency(data),
		(ActionKind::Stock, WidgetData::Stock(data)) => stock(data),
		(ActionKind::AirQuality, WidgetData::AirQuality(data)) => air_quality(data),
		(ActionKind::Weather, WidgetData::Weather(data)) => weather(data, settings),
		(ActionKind::WorkHours, WidgetData::WorkHours) => work_hours(settings, &ZonedDateTime::now()),
		(ActionKind::AiLimitUsage, WidgetData::AiUsage(data)) => ai_usage::image(data),
		_ => error("invalid response"),
	}
}

fn gold(data: &GoldData, settings: &SettingsValue) -> String {
	let currency = setting_string(settings, "currency", "USD").to_uppercase();
	let price = if currency == "THB" { data.price_usd * data.exchange_rate } else { data.price_usd };
	let value = number_2(price);
	let size = if value.len() > 9 { 22 } else { 29 };
	let content = format!(
		"{}{}{}{}",
		text_path(&format!("GOLD {currency}"), 72.0, 36, 13, YELLOW),
		text_path(&value, 72.0, 83, size, WHITE),
		text_path("SPOT / TROY OZ", 72.0, 107, 9, MUTED),
		text_path("PRESS: XAUUSD", 72.0, 126, 7, "#586576"),
	);
	shell(YELLOW, &content)
}

fn currency(data: &CurrencyData) -> String {
	let accent = if data.change_percent >= 0.0 { GREEN } else { RED };
	let value = number_2(data.price);
	let content = format!(
		"{}{}{}{}",
		text_path(&data.pair, 72.0, 37, 15, CYAN),
		text_path(&value, 72.0, 82, 29, WHITE),
		text_path(&signed(data.change_percent, 2), 72.0, 111, 15, accent),
		text_path("PRESS TO REFRESH", 72.0, 129, 7, "#586576"),
	);
	shell(CYAN, &content)
}

fn stock(data: &StockData) -> String {
	let accent = if data.change_percent >= 0.0 { GREEN } else { RED };
	let title = if data.display_name.is_empty() {
		data.symbol.clone()
	} else {
		clipped(&data.display_name.to_uppercase(), 16)
	};
	let secondary = data
		.profit_loss
		.map(|value| format!("P/L {}", signed_number_2(value)))
		.unwrap_or_else(|| signed(data.change_percent, 2));
	let open = data.open.map(|value| format!("OPEN {}", number_2(value))).unwrap_or_else(|| "OPEN --".to_owned());
	let content = format!(
		"{}{}{}{}{}",
		text_path(&title, 72.0, 32, 13, accent),
		text_path(&number_2(data.price), 72.0, 73, 28, WHITE),
		text_path(&open, 72.0, 96, 9, MUTED),
		text_path(&secondary, 72.0, 118, 13, accent),
		text_path("YAHOO FINANCE", 72.0, 132, 6, "#586576"),
	);
	shell(accent, &content)
}

fn aqi_style(data: &AirQualityData) -> (&'static str, &'static str) {
	match data.aqi {
		0..=50 => (GREEN, "GOOD"),
		51..=100 => (YELLOW, "MODERATE"),
		101..=150 => ("#f97316", "SENSITIVE"),
		151..=200 => (RED, "UNHEALTHY"),
		201..=300 => ("#a855f7", "VERY UNHEALTHY"),
		_ => ("#7f1d1d", "HAZARDOUS"),
	}
}

fn air_quality(data: &AirQualityData) -> String {
	let (accent, fallback) = aqi_style(data);
	let level = if data.level.trim().is_empty() {
		fallback.to_owned()
	} else {
		clipped(&data.level.to_uppercase(), 20)
	};
	let content = format!(
		"{}{}{}{}",
		text_path("IQAIR / US AQI", 72.0, 31, 10, MUTED),
		text_path(&data.aqi.to_string(), 72.0, 78, 39, accent),
		text_path(&level, 72.0, 98, 10, accent),
		aqi_weather(data),
	);
	shell(accent, &content)
}

fn aqi_weather(data: &AirQualityData) -> String {
	let number = |value: Option<f64>| {
		value
			.map(|value| if value.fract() == 0.0 { format!("{value:.0}") } else { format!("{value:.1}") })
			.unwrap_or_else(|| "--".into())
	};
	let temperature = format!("{}°", number(data.temperature));
	let wind = number(data.wind_kph);
	let humidity = data.humidity.map(|value| format!("{value}%")).unwrap_or_else(|| "--%".into());
	let label = |value: &str, center, size| {
		let width = super::pixel::text_width(value, size);
		let size = if width > 44.0 { (f32::from(size) * 44.0 / width).floor().max(5.0) as u8 } else { size };
		text_path(value, center, 137, size, WHITE)
	};
	format!(
		r##"<path d="M8 107h128" stroke="#27313d"/><path d="M22 112v7a3 3 0 1 0 4 0v-7a2 2 0 0 0-4 0Z" fill="none" stroke="#a7b0c0" stroke-width="1.5"/>{}<path d="M120 110c-1 3-4 6-4 9a4 4 0 0 0 8 0c0-3-3-6-4-9Z" fill="#38bdf8"/>{}{}{}"##,
		wind_icon(63.0, 109, 18),
		label(&temperature, 24.0, 10),
		label(&format!("{wind} km/h"), 72.0, 8),
		label(&humidity, 120.0, 10),
	)
}

fn weather_description(code: u8) -> &'static str {
	match code {
		0 => "CLEAR",
		1..=3 => "CLOUDY",
		45 | 48 => "FOG",
		51..=67 | 80..=82 => "RAIN",
		71..=77 | 85 | 86 => "SNOW",
		95..=99 => "STORM",
		_ => "WEATHER",
	}
}

fn wind_icon(x: f32, y: u8, size: u8) -> String {
	let svg = include_str!("../../../assets/icons/weather/ic-wind-s-sm-solid-weather-dk-gray-24.svg");
	let body = svg.split_once('>').expect("bundled wind SVG has a root element").1;
	let body = body.rsplit_once("</svg>").expect("bundled wind SVG has a closing element").0;
	format!(r#"<svg x="{x}" y="{y}" width="{size}" height="{size}" viewBox="0 0 24 24" shape-rendering="geometricPrecision">{body}</svg>"#)
}

fn weather_label(key: &str, label: &str, center: f32, baseline: u8, size: u8) -> String {
	if key != "wind" {
		return text_path(label, center, baseline, size, MUTED);
	}
	let icon_size = size + 4;
	let width = super::pixel::text_width(label, size);
	let left = center - (width + f32::from(icon_size) + 2.0) / 2.0;
	format!(
		"{}{}",
		wind_icon(left, baseline.saturating_sub(size + 2), icon_size),
		text_path(label, center + f32::from(icon_size + 2) / 2.0, baseline, size, MUTED)
	)
}

fn weather_icon(data: &WeatherData, x: u8, y: u8, size: u8) -> String {
	let svg = weather_icons::icon(data.code, data.is_day);
	let body = svg.split_once('>').expect("bundled weather SVG has a root element").1;
	let body = body.rsplit_once("</svg>").expect("bundled weather SVG has a closing element").0;
	format!(r#"<svg x="{x}" y="{y}" width="{size}" height="{size}" viewBox="0 0 32 32" shape-rendering="geometricPrecision">{body}</svg>"#)
}

fn weather(data: &WeatherData, settings: &SettingsValue) -> String {
	let enabled = |key| settings.get(key).and_then(serde_json::Value::as_bool).unwrap_or(true);
	let wind = data.wind_kph.map(|value| format!("{value:.0}")).unwrap_or_else(|| "--".into());
	let readings = [
		("temperature", "TEMP", format!("{}°", data.temperature), "C", "showTemperature"),
		("apparent", "FEELS", format!("{}°", data.apparent), "C", "showApparent"),
		("wind", "WIND", wind, "km/h", "showWind"),
		("rain", "RAIN", data.precipitation.map(|value| value.to_string()).unwrap_or_else(|| "--".into()), "%", "showRain"),
	];
	let primary_key = setting_string(settings, "primary", "temperature");
	let primary = readings.iter().find(|reading| reading.0 == primary_key).unwrap_or(&readings[0]);
	let accent = if matches!(data.code, 95..=99) { MAGENTA } else { CYAN };
	let extras: Vec<_> = readings.iter().filter(|reading| reading.0 != primary.0 && enabled(reading.4)).collect();
	let icon = enabled("showIcon");
	let condition = enabled("showCondition");
	let fit = |value: &str, center, baseline, size: u8, width: f32, color| {
		let measured = super::pixel::text_width(value, size);
		let size = if measured > width { (f32::from(size) * width / measured).floor().max(6.0) as u8 } else { size };
		text_path(value, center, baseline, size, color)
	};
	let mut content = String::new();
	if extras.is_empty() {
		if icon {
			let size = if condition { 56 } else { 72 };
			content.push_str(&weather_icon(data, (144 - size) / 2, 15, size));
		}
		let label_y = if icon { 13 } else { 25 };
		let value_y = if icon {
			120
		} else if condition {
			91
		} else {
			98
		};
		let value_size = if icon { 44 } else { 62 };
		content.push_str(&weather_label(primary.0, primary.1, 72.0, label_y, 9));
		content.push_str(&fit(&primary.2, 72.0, value_y, value_size, 128.0, WHITE));
		content.push_str(&text_path(primary.3, 72.0, if icon { 138 } else { 114 }, 10, accent));
		if condition {
			content.push_str(&text_path(weather_description(data.code), 72.0, if icon { 82 } else { 136 }, 10, accent));
		}
	} else {
		let center = if icon { 104.0 } else { 72.0 };
		let value_y = if condition { 61 } else { 72 };
		let value_size = match (icon, condition) {
			(true, true) => 32,
			(true, false) => 36,
			(false, true) => 46,
			(false, false) => 54,
		};
		if icon {
			content.push_str(&weather_icon(data, 2, if condition { 15 } else { 19 }, if condition { 68 } else { 74 }));
		}
		content.push_str(&weather_label(primary.0, primary.1, center, 17, 8));
		content.push_str(&fit(&primary.2, center, value_y, value_size, if icon { 68.0 } else { 128.0 }, WHITE));
		content.push_str(&text_path(primary.3, center, value_y + 17, 9, accent));
		if condition {
			content.push_str(&text_path(weather_description(data.code), 72.0, 96, 10, accent));
		}
		if extras.len() == 1 {
			let reading = extras[0];
			content.push_str(&weather_label(reading.0, reading.1, 72.0, 109, 8));
			content.push_str(&fit(&format!("{} {}", reading.2, reading.3), 72.0, 137, 26, 128.0, WHITE));
		} else {
			let column_width = 144.0 / extras.len() as f32;
			for (index, reading) in extras.iter().enumerate() {
				let center = column_width * (index as f32 + 0.5);
				content.push_str(&weather_label(reading.0, reading.1, center, 109, 7));
				content.push_str(&fit(&reading.2, center, 128, if extras.len() == 2 { 24 } else { 21 }, column_width - 10.0, WHITE));
				content.push_str(&text_path(reading.3, center, 141, 7, accent));
			}
		}
	}

	data_uri(&format!(
		r##"<svg xmlns="http://www.w3.org/2000/svg" width="144" height="144" viewBox="0 0 144 144"><rect width="144" height="144" fill="#000"/>{content}</svg>"##
	))
}

fn work_hours(settings: &SettingsValue, now: &ZonedDateTime) -> String {
	let start = setting_i64(settings, "startH", 9).clamp(0, 23) as u32;
	let end = setting_i64(settings, "endH", 18).clamp(0, 23) as u32;
	let weekday = !matches!(now.weekday(), Weekday::Saturday | Weekday::Sunday);
	let minutes = now.hour() as u32 * 60 + now.minute() as u32;
	let working = weekday && start < end && minutes >= start * 60 && minutes < end * 60;
	let accent = if working { "#ff9b57" } else { MUTED };
	let progress = if start < end {
		(minutes.saturating_sub(start * 60) as f64 / ((end - start) * 60) as f64).clamp(0.0, 1.0)
	} else {
		0.0
	};
	let width = 112.0 * progress;
	let day = now.strftime("%a").to_string().to_uppercase();
	let content = format!(
		r##"{}{}{}{}
<rect x="16" y="109" width="112" height="8" fill="#252c37"/>
<rect x="16" y="109" width="{width:.1}" height="8" fill="{accent}"/>
{}"##,
		text_path(if working { "WORK" } else { "REST" }, 72.0, 33, 12, accent),
		text_path(&now.strftime("%H:%M").to_string(), 72.0, 80, 34, WHITE),
		text_path(&day, 72.0, 100, 10, MUTED),
		text_path(&format!("{start:02}:00"), 29.0, 130, 7, "#586576"),
		text_path(&format!("{end:02}:00"), 115.0, 130, 7, "#586576"),
	);
	shell(accent, &content)
}

pub fn powershell(settings: &SettingsValue, status: &str) -> String {
	let script = setting_string(settings, "label", "");
	let script = if script.is_empty() { setting_string(settings, "script", "SCRIPT") } else { script };
	let (accent, badge) = match status {
		"running" => (YELLOW, "RUNNING"),
		"ok" => (GREEN, "COMPLETE"),
		"error" => (RED, "FAILED"),
		_ => (CYAN, "READY"),
	};
	let content = format!(
		"{}{}{}{}",
		text_path("PS >", 72.0, 39, 17, accent),
		text_path(&clipped(&script.to_uppercase(), 17), 72.0, 78, 15, WHITE),
		text_path(badge, 72.0, 108, 12, accent),
		text_path("PRESS TO RUN", 72.0, 129, 7, "#586576"),
	);
	shell(accent, &content)
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::builtin::widgets::model::{ActionKind, CurrencyData, WidgetData};
	use serde_json::json;

	#[test]
	fn monetary_values_use_grouping_and_exactly_two_decimals() {
		assert_eq!(number_2(1_000.0), "1,000.00");
		assert_eq!(number_2(35.1234), "35.12");
		assert_eq!(number_2(-12_345.678), "-12,345.68");
		assert_eq!(signed_number_2(9_876.5), "+9,876.50");
		assert_eq!(number_2(-0.001), "0.00");
	}

	#[test]
	fn work_clock_uses_local_time_weekdays_and_shift_boundaries() {
		let settings = json!({"startH": 9, "endH": 18});
		for (instant, time, day, status, color, progress) in [
			("2026-12-04T01:59Z", "08:59", "FRI", "REST", MUTED, "0.0"),
			("2026-12-04T02:00Z", "09:00", "FRI", "WORK", "#ff9b57", "0.0"),
			("2026-12-04T11:00Z", "18:00", "FRI", "REST", MUTED, "112.0"),
			("2026-12-05T06:30Z", "13:30", "SAT", "REST", MUTED, "56.0"),
		] {
			let instant: jiff::Timestamp = instant.parse().unwrap();
			let local = instant.in_tz("Asia/Bangkok").unwrap();
			let image = work_hours(&settings, &local);
			for path in [
				text_path(status, 72.0, 33, 12, color),
				text_path(time, 72.0, 80, 34, WHITE),
				text_path(day, 72.0, 100, 10, MUTED),
				format!(r#"<rect x="16" y="109" width="{progress}" height="8" fill="{color}"/>"#),
			] {
				assert!(image.contains(data_uri(&path).strip_prefix("data:image/svg+xml,").unwrap()));
			}
		}
	}

	#[test]
	fn generated_images_are_small_encoded_svg_frames() {
		let image = widget(
			ActionKind::Currency,
			&WidgetData::Currency(CurrencyData {
				pair: "USDTHB".to_owned(),
				price: 35.1234,
				change_percent: 0.25,
			}),
			&json!({}),
		);
		assert!(image.starts_with("data:image/svg+xml,"));
		assert!(image.contains("width%3D%22144%22"));
		assert!(image.contains("fill%3D%22%23000%22"));
		assert!(!image.contains("%230b0f15"));
		assert!(!image.contains("M24%2018v112"));
		assert!(!image.contains("%3Ctext"));
		assert!(image.len() < 50_000);
	}
}
