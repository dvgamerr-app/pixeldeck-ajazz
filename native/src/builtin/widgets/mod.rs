//! Built-in Widgets actions, including the AI quota dial.

mod fetch;
mod iqair_quota;
mod local;
mod model;
mod platform;
mod render;
mod runtime;

pub use super::pixel;

use super::openaction::{open_url, Instance, OpenActionResult};
use super::Event;
use model::ActionKind;

fn widget(event: &Event) -> Option<(Instance, ActionKind)> {
	let kind = ActionKind::from_uuid(event.kind.uuid())?;
	Some((event.instance(), kind))
}

fn report(event: &Event, result: OpenActionResult<()>) {
	if let Err(error) = result {
		log::warn!("{} action failed: {error:#}", event.kind.uuid());
	}
}

pub async fn key_up(event: &Event) {
	let Some((instance, kind)) = widget(event) else { return };
	let result = match kind {
		ActionKind::Gold => open_url("https://www.tradingview.com/symbols/XAUUSD/".to_owned()).await,
		ActionKind::Currency | ActionKind::Stock | ActionKind::AirQuality | ActionKind::Weather => {
			runtime::refresh(&instance.instance_id);
			Ok(())
		}
		ActionKind::AiLimitUsage => {
			crate::usage::invalidate_dial_snapshot().await;
			runtime::refresh(&instance.instance_id);
			Ok(())
		}
		ActionKind::PowerShell => local::press(instance.instance_id.clone(), kind, event.settings.clone(), &instance).await,
		ActionKind::WorkHours => Ok(()),
	};
	report(event, result);
}

pub async fn will_appear(event: &Event) {
	let Some((instance, kind)) = widget(event) else { return };
	let result = if kind.scheduled() {
		runtime::appear(instance.instance_id.clone(), kind, event.settings.clone(), &instance).await
	} else {
		local::appear(instance.instance_id.clone(), kind, &event.settings, &instance).await
	};
	report(event, result);
}

pub fn will_disappear(event: &Event) {
	if let Some((instance, kind)) = widget(event)
		&& kind.scheduled()
	{
		runtime::disappear(&instance.instance_id);
	}
}

pub async fn did_receive_settings(event: &Event) {
	let Some((instance, kind)) = widget(event) else { return };
	let result = if kind.scheduled() {
		match runtime::update(&instance.instance_id, event.settings.clone()) {
			Some(image) => instance.set_image(Some(image), None).await,
			None => Ok(()),
		}
	} else {
		local::settings_changed(instance.instance_id.clone(), kind, &event.settings, &instance).await
	};
	report(event, result);
}
