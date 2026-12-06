//! One dial for every AI: a provider row each, with the percentage left per quota window.
//! Uses the same pixel font, palette and 29/88/147 column grid as the System Monitor dial.
//! Text below size 9 cannot be read on the device, so nothing here goes smaller.

use crate::builtin::pixel::{data_uri, text_path, text_width};
use crate::usage::{Limit, Provider, Summary};

const WHITE: &str = "#f8fafc";
const MUTED: &str = "#8c9aaa";
const RED: &str = "#ff3155";
const YELLOW: &str = "#facc15";
const ROW: u8 = 56;
const MIN_SIZE: f32 = 9.0;

/// Shrinks text that would overflow its column, never below the readable minimum.
fn fit(value: &str, center: f32, baseline: u8, size: u8, width: f32, fill: &str) -> String {
	let measured = text_width(value, size);
	let size = if measured > width {
		(f32::from(size) * width / measured).floor().max(MIN_SIZE) as u8
	} else {
		size
	};
	text_path(value, center, baseline, size, fill)
}

fn canvas(content: &str) -> String {
	data_uri(&format!(
		r##"<svg xmlns="http://www.w3.org/2000/svg" width="176" height="112" viewBox="0 0 176 112" shape-rendering="crispEdges">
<rect width="176" height="112" fill="#000"/>
<path d="M6 56h164" stroke="#171c24"/>
{content}
</svg>"##
	))
}

fn row(provider: Provider, y: u8, subtitle: Option<(&str, &str)>, columns: bool, content: &str) -> String {
	let accent = match provider {
		Provider::Codex => "#20e3ff",
		Provider::Claude => "#ff8a4c",
	};
	let dividers = if columns {
		r##"<path d="M58 8v40M117 8v40" stroke="#171c24"/>"##
	} else {
		r##"<path d="M58 8v40" stroke="#171c24"/>"##
	};
	let name = fit(&provider.name().to_uppercase(), 29.0, if subtitle.is_some() { 26 } else { 34 }, 14, 52.0, accent);
	let subtitle = subtitle.map(|(text, fill)| fit(text, 29.0, 42, 11, 52.0, fill)).unwrap_or_default();
	format!(r##"<g transform="translate(0 {y})">{dividers}{name}{subtitle}{content}</g>"##)
}

fn message_row(provider: Provider, y: u8, message: &str, help: &str) -> String {
	let help = if help.is_empty() { String::new() } else { fit(&help.to_uppercase(), 117.0, 42, 9, 110.0, MUTED) };
	row(
		provider,
		y,
		None,
		false,
		&format!("{}{help}", fit(&message.to_uppercase(), 117.0, if help.is_empty() { 34 } else { 26 }, 11, 110.0, WHITE)),
	)
}

fn selected_limits(data: &Summary) -> Vec<&Limit> {
	let keys = match data.provider {
		Provider::Codex => ["primary", "secondary"],
		Provider::Claude => ["five_hour", "seven_day"],
	};
	let mut limits = Vec::new();
	for (index, key) in keys.into_iter().enumerate() {
		if let Some(limit) = data
			.limits
			.iter()
			.find(|limit| limit.window == key)
			.or_else(|| data.limits.get(index).filter(|limit| limit.window.is_empty()))
		{
			limits.push(limit);
		}
	}
	if limits.is_empty()
		&& let Some(limit) = data.limits.iter().find(|limit| limit.window == "spend_limit")
	{
		limits.push(limit);
	}
	limits
}

fn window_label(limit: &Limit) -> String {
	if limit.window == "spend_limit" {
		"SPEND".into()
	} else {
		limit.label.replace(" hours", "H").replace(" days", "D").replace(" minutes", "M").to_uppercase()
	}
}

fn quota(limit: Option<&Limit>, center: f32, stale: bool, now: u64) -> String {
	let Some(limit) = limit else {
		return text_path("--", center, 37, 22, MUTED);
	};
	let remaining = (limit.used_percent.is_finite() && (0.0..=100.0).contains(&limit.used_percent) && limit.resets_at.is_none_or(|reset| reset > now as i64)).then_some(100.0 - limit.used_percent);
	let fill = match remaining {
		_ if stale => MUTED,
		Some(value) if value <= 10.0 => RED,
		Some(value) if value <= 25.0 => YELLOW,
		Some(_) => WHITE,
		None => MUTED,
	};
	let value = remaining.map_or_else(|| "--".into(), |value| if value > 0.0 && value < 1.0 { "<1%".into() } else { format!("{}%", value.floor() as u8) });
	fit(&value, center, 37, 22, 54.0, fill)
}

fn provider_row(provider: Provider, data: Option<&Summary>, y: u8, now: u64) -> String {
	let Some(data) = data else {
		return message_row(provider, y, "Waiting", "Settings > AI Usage");
	};
	if !data.installed {
		return message_row(provider, y, "Install hooks", "Settings > AI Usage");
	}
	if data.error.is_some() && data.quota_updated_at == 0 {
		return message_row(provider, y, "Check settings", "Usage unavailable");
	}
	let limits = selected_limits(data);
	if limits.is_empty() {
		return message_row(provider, y, "No quota yet", "Use the signed-in CLI");
	}
	// Stale quota keeps its numbers but greys them and turns the window labels yellow.
	let stale = now.saturating_sub(data.quota_updated_at) > 300;
	let windows = limits.iter().map(|limit| window_label(limit)).collect::<Vec<_>>().join(" | ");
	row(
		provider,
		y,
		Some((&windows, if stale { YELLOW } else { MUTED })),
		true,
		&format!("{}{}", quota(limits.first().copied(), 88.0, stale, now), quota(limits.get(1).copied(), 147.0, stale, now)),
	)
}

pub(super) fn status(message: &str) -> String {
	canvas(&format!("{}{}", message_row(Provider::Codex, 0, message, ""), message_row(Provider::Claude, ROW, message, "")))
}

pub(super) fn image(data: &[Summary]) -> String {
	let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs();
	image_at(data, now)
}

pub(super) fn image_at(data: &[Summary], now: u64) -> String {
	let rows: String = Provider::ALL
		.into_iter()
		.enumerate()
		.map(|(index, provider)| provider_row(provider, data.iter().find(|summary| summary.provider == provider), index as u8 * ROW, now))
		.collect();
	canvas(&rows)
}
