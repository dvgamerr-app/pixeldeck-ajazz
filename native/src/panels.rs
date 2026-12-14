//! Secondary screens opened from the toolbar: settings, profiles (with application profiles)
//! and the startup image editor.

use crate::apps::{ApplicationProfiles, DEFAULT_APPLICATION};
use crate::core::Core;
use crate::model::DeviceInfo;
use crate::startup::{self, Layer, Project, AKP05_MASK};
use crate::store::Settings;
use crate::ui::{colour, Workspace};

use std::sync::Arc;

use gpui::{
	div, img, prelude::*, px, rgb, AnyElement, Context, Entity, FontWeight, Hsla, ImageSource, IntoElement, ParentElement, Render, RenderImage, SharedString, Styled, Subscription, WeakEntity, Window,
};
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::slider::{Slider, SliderEvent, SliderState};
use gpui_component::switch::Switch;
use gpui_component::Disableable as _;
use gpui_component::{button::Button, Selectable as _, Sizable as _};
use image::RgbaImage;

pub fn chip(id: impl Into<SharedString>, label: impl Into<SharedString>, active: bool) -> Button {
	let id = id.into();
	Button::new(id.clone())
		.debug_selector(move || id.to_string())
		.small()
		.selected(active)
		.px_3()
		.py_1()
		.min_h(px(28.0))
		.rounded_sm()
		.text_xs()
		.cursor_pointer()
		.border_1()
		.border_color(rgb(if active { colour::ACCENT } else { colour::border() }))
		.bg(rgb(colour::panel()))
		.text_color(rgb(if active { colour::accent_text() } else { colour::text() }))
		.when(active, |this| this.bg(Hsla::from(rgb(colour::ACCENT)).opacity(0.15)))
		.focus(|style| style.border_color(rgb(colour::ACCENT)))
		.label(label.into())
}

fn heading(text: &'static str) -> gpui::Div {
	div()
		.pt_3()
		.pb_2()
		.border_b_1()
		.border_color(rgb(colour::border()))
		.text_xs()
		.font_weight(FontWeight::SEMIBOLD)
		.text_color(rgb(colour::muted()))
		.child(text)
}

fn panel_frame(title: &'static str, workspace: WeakEntity<Workspace>, content: gpui::Div) -> gpui::Stateful<gpui::Div> {
	div()
		.id(title)
		.debug_selector(move || title.into())
		.w(px(720.0))
		.max_h(px(560.0))
		.flex()
		.flex_col()
		.gap_4()
		.p_5()
		.bg(rgb(colour::panel()))
		.rounded_md()
		.border_1()
		.border_color(rgb(colour::border()))
		.shadow_lg()
		.child(
			div()
				.flex()
				.justify_between()
				.flex_shrink_0()
				.items_center()
				.pb_4()
				.border_b_1()
				.border_color(rgb(colour::border()))
				.child(div().text_lg().font_weight(FontWeight::SEMIBOLD).child(title))
				.child(chip(format!("{title}-close"), "Close", false).on_click(move |_, _, cx| {
					let _ = workspace.update(cx, |workspace, cx| workspace.close_panel(cx));
				})),
		)
		.child(div().id("panel-content").min_h_0().overflow_y_scroll().child(content))
}

fn to_render_image(image: &RgbaImage) -> Arc<RenderImage> {
	let mut bgra = image.clone();
	for pixel in bgra.pixels_mut() {
		pixel.0.swap(0, 2);
	}
	Arc::new(RenderImage::new(vec![image::Frame::new(bgra)]))
}

// ---------------------------------------------------------------- settings

pub struct SettingsPanel {
	core: Core,
	runtime: tokio::runtime::Handle,
	workspace: WeakEntity<Workspace>,
	settings: Settings,
	brightness: Entity<SliderState>,
	usage: Vec<crate::usage::Summary>,
	usage_busy: bool,
	usage_message: Option<String>,
	_subscriptions: Vec<Subscription>,
}

impl SettingsPanel {
	pub fn new(settings: Settings, core: Core, runtime: tokio::runtime::Handle, workspace: WeakEntity<Workspace>, window: &mut Window, cx: &mut Context<Self>) -> Self {
		let brightness = cx.new(|_| SliderState::new().min(0.0).max(100.0).step(1.0).default_value(f32::from(settings.brightness)));
		let subscription = cx.subscribe_in(&brightness, window, |this, _, event: &SliderEvent, _, cx| {
			let SliderEvent::Change(value) = event;
			this.settings.brightness = value.start().round().clamp(0.0, 100.0) as u8;
			this.save();
			cx.notify();
		});
		let mut panel = Self {
			core,
			runtime,
			workspace,
			settings,
			brightness,
			usage: Vec::new(),
			usage_busy: false,
			usage_message: None,
			_subscriptions: vec![subscription],
		};
		panel.refresh_usage(None, cx);
		panel
	}

	/// Settings changed elsewhere (e.g. a Device Brightness action).
	pub fn sync(&mut self, settings: Settings, window: &mut Window, cx: &mut Context<Self>) {
		if settings.brightness != self.settings.brightness {
			self.brightness.update(cx, |slider, cx| slider.set_value(f32::from(settings.brightness), window, cx));
		}
		self.settings = settings;
		cx.notify();
	}

	fn save(&self) {
		let (core, settings) = (self.core.clone(), self.settings.clone());
		self.runtime.spawn(async move { core.save_settings(settings).await });
	}

	fn refresh_usage(&mut self, action: Option<(crate::usage::Provider, bool)>, cx: &mut Context<Self>) {
		if self.usage_busy {
			return;
		}
		self.usage_busy = true;
		self.usage_message = None;
		let job = self.runtime.spawn(crate::usage::update(action));
		cx.spawn(async move |this, cx| {
			let result = job.await;
			let _ = this.update(cx, |this, cx| {
				this.usage_busy = false;
				match result {
					Ok(Ok(usage)) => {
						this.usage = usage;
						this.usage_message = action.map(|(provider, installed)| {
							if installed {
								format!("{} hooks installed. Restart the CLI session to activate them.", provider.name())
							} else {
								format!("{} hooks removed. Saved usage is kept. Restart the CLI session.", provider.name())
							}
						});
					}
					Ok(Err(error)) => this.usage_message = Some(format!("Could not update usage hooks: {error:#}")),
					Err(error) => this.usage_message = Some(format!("Usage task failed: {error}")),
				}
				cx.notify();
			});
		})
		.detach();
		cx.notify();
	}

	fn usage_section(&self, cx: &mut Context<Self>) -> gpui::Div {
		let mut section = div().flex().flex_col().gap_3().child(heading("AI USAGE")).child(
			div()
				.text_xs()
				.text_color(rgb(colour::muted()))
				.child("Local token history and provider-reported plan quotas. Claude also uses a status line bridge; your existing status line is restored on uninstall."),
		);
		for provider in crate::usage::Provider::ALL {
			let summary = self.usage.iter().find(|summary| summary.provider == provider);
			let installed = summary.is_some_and(|summary| summary.installed);
			let status = if self.usage_busy {
				"Updating…"
			} else if installed {
				"Installed"
			} else {
				"Not installed"
			};
			let mut row = div().flex().flex_col().gap_2().p_3().bg(rgb(0x000000)).child(
				div()
					.flex()
					.justify_between()
					.items_center()
					.child(div().text_sm().child(format!("{} · {status}", provider.name())))
					.child(
						div()
							.flex()
							.gap_2()
							.child(
								chip(format!("usage-{}-install", provider.name()), "Install", false)
									.disabled(self.usage_busy)
									.on_click(cx.listener(move |this, _, _, cx| this.refresh_usage(Some((provider, true)), cx))),
							)
							.child(
								chip(format!("usage-{}-uninstall", provider.name()), "Uninstall", false)
									.disabled(self.usage_busy || !installed)
									.on_click(cx.listener(move |this, _, _, cx| this.refresh_usage(Some((provider, false)), cx))),
							),
					),
			);
			if let Some(summary) = summary {
				row = row.child(div().text_xs().child(format!(
					"{} sessions · Input {} · Output {} · Cache read {} · Cache write {}",
					summary.sessions, summary.tokens.input, summary.tokens.output, summary.tokens.cached, summary.tokens.cache_write
				)));
				if summary.limits.is_empty() {
					row = row.child(
						div()
							.text_xs()
							.text_color(rgb(colour::muted()))
							.child("Plan quota: no provider data yet. Use a supported signed-in CLI session, then refresh."),
					);
				}
				for limit in &summary.limits {
					let reset = limit
						.resets_at
						.and_then(|seconds| jiff::Timestamp::from_second(seconds).ok())
						.map(|time| time.to_zoned_datetime(jiff::tz::TimeZone::system()).strftime("%Y-%m-%d %H:%M").to_string())
						.unwrap_or_else(|| "unknown".into());
					row = row.child(
						div()
							.text_xs()
							.child(format!("{}: last reported {:.1}% remaining · resets {reset}", limit.label, 100.0 - limit.used_percent)),
					);
				}
				if summary.quota_updated_at > 0 {
					let age = std::time::SystemTime::now()
						.duration_since(std::time::UNIX_EPOCH)
						.unwrap_or_default()
						.as_secs()
						.saturating_sub(summary.quota_updated_at);
					row = row.child(div().text_xs().text_color(rgb(colour::muted())).child(format!("Quota snapshot: {age}s ago; refresh for current data.")));
				}
				if let Some(error) = &summary.error {
					row = row.child(div().text_xs().text_color(rgb(colour::muted())).child(error.clone()));
				}
			}
			section = section.child(row);
		}
		section = section.child(
			chip("usage-refresh", "Refresh usage", false)
				.disabled(self.usage_busy)
				.on_click(cx.listener(|this, _, _, cx| this.refresh_usage(None, cx))),
		);
		if let Some(message) = &self.usage_message {
			section = section.child(div().text_xs().child(message.clone()));
		}
		section
	}

	fn toggle(&self, id: &'static str, label: &'static str, help: &'static str, value: bool, set: fn(&mut Settings, bool), cx: &mut Context<Self>) -> AnyElement {
		let entity = cx.entity().downgrade();
		div()
			.flex()
			.justify_between()
			.items_center()
			.gap_4()
			.child(
				div()
					.flex()
					.flex_col()
					.child(div().text_sm().child(label))
					.child(div().text_xs().text_color(rgb(colour::muted())).child(help)),
			)
			.child(Switch::new(id).checked(value).on_click(move |checked, _, cx| {
				let checked = *checked;
				let _ = entity.update(cx, |this, cx| {
					set(&mut this.settings, checked);
					this.save();
					cx.notify();
				});
			}))
			.into_any_element()
	}
}

impl Render for SettingsPanel {
	fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		let store_root = self.core.store().root().to_path_buf();
		let log_dir = self.core.store().log_dir();
		let settings = self.settings.clone();
		panel_frame(
			"Settings",
			self.workspace.clone(),
			div()
				.flex()
				.flex_col()
				.gap_3()
				.child(heading("GENERAL"))
				.child(
					div()
						.flex()
						.items_center()
						.gap_4()
						.child(div().w(px(120.0)).text_sm().child("Brightness"))
						.child(div().flex_1().child(Slider::new(&self.brightness)))
						.child(div().w(px(48.0)).text_sm().child(format!("{}%", settings.brightness))),
				)
				.child(self.toggle("settings-darktheme", "Dark theme", "Use the dark colour scheme", settings.darktheme, |s, v| s.darktheme = v, cx))
				.child(self.toggle(
					"settings-background",
					"Run in background",
					"When on, Close hides the window in the tray and devices keep running. When off, Close exits the app.",
					settings.background,
					|s, v| s.background = v,
					cx,
				))
				.child(self.toggle(
					"settings-autolaunch",
					"Launch at login",
					"Start PixelDeck when you sign in",
					settings.autolaunch,
					|s, v| s.autolaunch = v,
					cx,
				))
				.child(self.toggle(
					"settings-disabledevices",
					"Disable devices",
					"Disconnect devices now and stop reconnecting",
					settings.disabledevices,
					|s, v| s.disabledevices = v,
					cx,
				))
				.child(self.usage_section(cx))
				.child(heading("APPLICATION"))
				.child(
					div()
						.flex()
						.gap_2()
						.child(chip("open-config", "Open config directory", false).on_click(move |_, _, _| {
							let _ = open::that_detached(&store_root);
						}))
						.child(chip("open-logs", "Open log directory", false).on_click(move |_, _, _| {
							let _ = open::that_detached(&log_dir);
						}))
						.child(chip("restart", "Restart", false).on_click(|_, _, cx| crate::restart(cx))),
				)
				.child(div().text_xs().text_color(rgb(colour::muted())).child(format!("PixelDeck {}", env!("CARGO_PKG_VERSION")))),
		)
	}
}

// ---------------------------------------------------------------- profiles

pub struct ProfilesPanel {
	core: Core,
	runtime: tokio::runtime::Handle,
	workspace: WeakEntity<Workspace>,
	device: DeviceInfo,
	current: String,
	profiles: Vec<String>,
	applications: Vec<String>,
	mapping: ApplicationProfiles,
	name: Entity<InputState>,
	renaming: Option<String>,
	validation_error: Option<String>,
	pending_delete: Option<String>,
	pub switching_to: Option<String>,
	_subscriptions: Vec<Subscription>,
}

impl ProfilesPanel {
	#[allow(clippy::too_many_arguments)]
	pub fn new(
		device: DeviceInfo,
		current: String,
		profiles: Vec<String>,
		applications: Vec<String>,
		mapping: ApplicationProfiles,
		core: Core,
		runtime: tokio::runtime::Handle,
		workspace: WeakEntity<Workspace>,
		window: &mut Window,
		cx: &mut Context<Self>,
	) -> Self {
		let name = cx.new(|cx| InputState::new(window, cx).placeholder("Profile name (use / for folders)"));
		let subscription = cx.subscribe_in(&name, window, |this, _, event: &InputEvent, window, cx| {
			if matches!(event, InputEvent::Change) && this.validation_error.take().is_some() {
				cx.notify();
			}
			if matches!(event, InputEvent::PressEnter { .. }) {
				this.submit(window, cx);
			}
		});
		Self {
			core,
			runtime,
			workspace,
			device,
			current,
			profiles,
			applications,
			mapping,
			name,
			renaming: None,
			validation_error: None,
			pending_delete: None,
			switching_to: None,
			_subscriptions: vec![subscription],
		}
	}

	pub fn device_id(&self) -> &str {
		&self.device.id
	}

	pub fn sync(&mut self, current: String, profiles: Vec<String>, applications: Vec<String>, mapping: ApplicationProfiles, cx: &mut Context<Self>) {
		self.current = current;
		self.profiles = profiles;
		self.applications = applications;
		self.mapping = mapping;
		cx.notify();
	}

	/// Create a profile, or finish renaming one.
	fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		let name = self.name.read(cx).value().trim().to_owned();
		if let Err(error) = crate::store::validate_new_profile_id(&name) {
			self.validation_error = Some(error.to_string());
			cx.notify();
			return;
		}
		if self.profiles.iter().any(|profile| profile.eq_ignore_ascii_case(&name)) {
			self.validation_error = Some("A profile with this name already exists. Choose a different name.".into());
			cx.notify();
			return;
		}
		self.validation_error = None;
		let (core, device) = (self.core.clone(), self.device.id.clone());
		match self.renaming.take() {
			Some(from) => {
				self.runtime.spawn(async move { core.rename_profile(&device, &from, &name).await });
			}
			None => {
				self.switching_to = Some(name.clone());
				self.runtime.spawn(async move { core.create_profile(&device, &name).await });
			}
		}
		self.name.update(cx, |input, cx| input.set_value("", window, cx));
		cx.notify();
	}

	fn set_mapping(&mut self, application: String, profile: Option<String>) {
		let devices = self.mapping.entry(application.clone()).or_default();
		match profile {
			Some(profile) => {
				devices.insert(self.device.id.clone(), profile);
			}
			None => {
				devices.remove(&self.device.id);
			}
		}
		if devices.is_empty() {
			self.mapping.remove(&application);
		}
		let (core, mapping) = (self.core.clone(), self.mapping.clone());
		self.runtime.spawn(async move { core.set_application_profiles(mapping).await });
	}

	fn render_profile_row(&self, profile: &str, cx: &mut Context<Self>) -> AnyElement {
		let active = profile == self.current;
		let depth = profile.matches('/').count();
		let label = profile.rsplit('/').next().unwrap_or(profile).to_owned();
		let (select, rename, delete) = (profile.to_owned(), profile.to_owned(), profile.to_owned());
		div()
			.flex()
			.items_center()
			.justify_between()
			.pl(px(8.0 + depth as f32 * 16.0))
			.pr_2()
			.py_1()
			.rounded_md()
			.child(
				div()
					.text_sm()
					.when(active, |this| this.font_weight(FontWeight::SEMIBOLD).text_color(rgb(colour::accent_text())))
					.child(if depth > 0 { format!("{label}  ({profile})") } else { label }),
			)
			.child(
				div()
					.flex()
					.gap_1()
					.child(
						chip(format!("select-{profile}"), if active { "Current" } else { "Select" }, active)
							.disabled(active)
							.on_click(cx.listener(move |this, _, _, _| {
								let (core, device, profile) = (this.core.clone(), this.device.id.clone(), select.clone());
								this.switching_to = Some(profile.clone());
								this.runtime.spawn(async move { core.select_profile(&device, &profile).await });
							})),
					)
					.child(
						chip(format!("rename-{profile}"), "Rename", self.renaming.as_deref() == Some(profile)).on_click(cx.listener(move |this, _, window, cx| {
							this.renaming = Some(rename.clone());
							this.validation_error = None;
							this.pending_delete = None;
							let current = rename.clone();
							this.name.update(cx, |input, cx| {
								input.set_value(current, window, cx);
								input.focus(window, cx);
							});
							cx.notify();
						})),
					)
					.when(!active, |this| {
						this.child(
							chip(
								format!("delete-{profile}"),
								if self.pending_delete.as_deref() == Some(profile) { "Confirm delete" } else { "Delete" },
								false,
							)
							.text_color(rgb(colour::danger()))
							.on_click(cx.listener(move |this, _, _, cx| {
								if this.pending_delete.as_deref() == Some(&delete) {
									let (core, device, profile) = (this.core.clone(), this.device.id.clone(), delete.clone());
									this.pending_delete = None;
									this.runtime.spawn(async move { core.delete_profile(&device, &profile).await });
								} else {
									this.pending_delete = Some(delete.clone());
								}
								cx.notify();
							})),
						)
						.when(self.pending_delete.as_deref() == Some(profile), |row| {
							row.child(chip(format!("cancel-delete-{profile}"), "Cancel", false).on_click(cx.listener(|this, _, _, cx| {
								this.pending_delete = None;
								cx.notify();
							})))
						})
					}),
			)
			.into_any_element()
	}

	fn render_application(&self, application: &str, label: String, cx: &mut Context<Self>) -> AnyElement {
		let mapped = self.mapping.get(application).and_then(|devices| devices.get(&self.device.id)).cloned();
		let none_app = application.to_owned();
		let options = self.profiles.iter().map(|profile| {
			let (app, target) = (application.to_owned(), profile.clone());
			chip(format!("app-{application}-{profile}"), profile.clone(), mapped.as_deref() == Some(profile)).on_click(cx.listener(move |this, _, _, cx| {
				this.set_mapping(app.clone(), Some(target.clone()));
				cx.notify();
			}))
		});
		div()
			.flex()
			.flex_col()
			.gap_1()
			.child(div().text_sm().child(label))
			.child(
				div()
					.flex()
					.flex_wrap()
					.gap_1()
					.child(chip(format!("app-{application}-none"), "No change", mapped.is_none()).on_click(cx.listener(move |this, _, _, cx| {
						this.set_mapping(none_app.clone(), None);
						cx.notify();
					})))
					.children(options),
			)
			.into_any_element()
	}
}

impl Render for ProfilesPanel {
	fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		let rows: Vec<AnyElement> = self.profiles.clone().iter().map(|profile| self.render_profile_row(profile, cx)).collect();
		let mut applications: Vec<AnyElement> = vec![self.render_application(DEFAULT_APPLICATION, "Any other application".to_owned(), cx)];
		for application in self.applications.clone() {
			applications.push(self.render_application(&application, application.clone(), cx));
		}
		let submit_label = if self.renaming.is_some() { "Rename" } else { "Create" };
		panel_frame(
			"Profiles",
			self.workspace.clone(),
			div()
				.flex()
				.flex_col()
				.gap_3()
				.child(div().text_xs().text_color(rgb(colour::muted())).child(format!("Profiles of {}", self.device.name)))
				.child(
					div()
						.flex()
						.gap_2()
						.items_center()
						.child(div().flex_1().child(Input::new(&self.name)))
						.child(chip("profile-submit", submit_label, false).on_click(cx.listener(|this, _, window, cx| this.submit(window, cx))))
						.when(self.renaming.is_some(), |this| {
							this.child(chip("profile-cancel", "Cancel", false).on_click(cx.listener(|this, _, window, cx| {
								this.renaming = None;
								this.validation_error = None;
								this.name.update(cx, |input, cx| input.set_value("", window, cx));
								cx.notify();
							})))
						}),
				)
				.when_some(self.validation_error.clone(), |this, error| this.child(div().text_sm().text_color(rgb(colour::danger())).child(error)))
				.child(div().flex().flex_col().gap_1().children(rows))
				.child(heading("APPLICATION PROFILES"))
				.child(
					div()
						.text_xs()
						.text_color(rgb(colour::muted()))
						.child("Switch this device's profile while an application is in front. Applications appear here after they have been focused."),
				)
				.children(applications),
		)
	}
}

// ---------------------------------------------------------------- startup image

pub struct StartupEditor {
	core: Core,
	runtime: tokio::runtime::Handle,
	workspace: WeakEntity<Workspace>,
	device: DeviceInfo,
	output: (u32, u32),
	project: Project,
	decoded: Vec<Option<RgbaImage>>,
	selected: Option<usize>,
	preview: Option<Arc<RenderImage>>,
	zoom: Entity<SliderState>,
	offset_x: Entity<SliderState>,
	offset_y: Entity<SliderState>,
	rotation: Entity<SliderState>,
	status: Option<String>,
	revision: u64,
	saved_revision: u64,
	confirm_discard: bool,
	connected: bool,
	sync_controls: bool,
	written: bool,
	busy: bool,
	drag: Option<LayerDrag>,
	_subscriptions: Vec<Subscription>,
}

struct LayerDrag {
	index: usize,
	start: gpui::Point<gpui::Pixels>,
	offset: (f32, f32),
}

/// Decode a layer's `data:` URL.
fn decode_layer(layer: &Layer) -> Option<RgbaImage> {
	crate::render::load_source(&layer.image)
}

impl StartupEditor {
	pub fn new(device: DeviceInfo, project: Project, core: Core, runtime: tokio::runtime::Handle, workspace: WeakEntity<Workspace>, window: &mut Window, cx: &mut Context<Self>) -> Self {
		let output = device.startup_image.unwrap_or((810, 470));
		let slider = |min: f32, max: f32, step: f32, value: f32, cx: &mut Context<Self>| cx.new(|_| SliderState::new().min(min).max(max).step(step).default_value(value));
		let zoom = slider(0.1, 4.0, 0.01, 1.0, cx);
		let offset_x = slider(-(output.0 as f32), output.0 as f32, 1.0, 0.0, cx);
		let offset_y = slider(-(output.1 as f32), output.1 as f32, 1.0, 0.0, cx);
		let rotation = slider(-180.0, 180.0, 1.0, 0.0, cx);
		let mut subscriptions = Vec::new();
		for (slider, set) in [
			(&zoom, (|layer: &mut Layer, value: f32| layer.zoom = value) as fn(&mut Layer, f32)),
			(&offset_x, |layer, value| layer.offset_x = value),
			(&offset_y, |layer, value| layer.offset_y = value),
			(&rotation, |layer, value| layer.rotation = value),
		] {
			subscriptions.push(cx.subscribe_in(slider, window, move |this, _, event: &SliderEvent, _, cx| {
				let SliderEvent::Change(value) = event;
				if let Some(layer) = this.selected.and_then(|index| this.project.layers.get_mut(index)) {
					set(layer, value.start());
					this.recompose();
					cx.notify();
				}
			}));
		}
		let decoded = project.layers.iter().map(decode_layer).collect();
		let mut editor = Self {
			core,
			runtime,
			workspace,
			device,
			output,
			selected: (!project.layers.is_empty()).then(|| project.layers.len() - 1),
			project,
			decoded,
			preview: None,
			zoom,
			offset_x,
			offset_y,
			rotation,
			status: None,
			revision: 0,
			saved_revision: 0,
			confirm_discard: false,
			connected: true,
			sync_controls: false,
			written: false,
			busy: false,
			drag: None,
			_subscriptions: subscriptions,
		};
		editor.recompose();
		editor.load_sliders(window, cx);
		editor
	}

	pub fn device_id(&self) -> &str {
		&self.device.id
	}

	/// Profile rendering stays paused after writing until the editor closes.
	pub fn written(&self) -> bool {
		self.written
	}

	pub fn set_connected(&mut self, connected: bool, cx: &mut Context<Self>) {
		if self.connected != connected {
			self.connected = connected;
			cx.notify();
		}
	}

	pub fn has_work(&self) -> bool {
		self.busy || self.revision != self.saved_revision
	}
	pub fn request_close(&mut self, cx: &mut Context<Self>) -> bool {
		if self.busy {
			return false;
		}
		if self.revision == self.saved_revision {
			return true;
		}
		self.confirm_discard = !self.confirm_discard;
		cx.notify();
		false
	}

	fn recompose(&mut self) {
		if self.preview.is_some() {
			self.revision += 1;
			if !self.busy {
				self.status = None;
			}
		}
		let image = startup::preview(&self.project.layers, &self.decoded, self.output);
		self.preview = Some(to_render_image(&image));
	}

	fn load_sliders(&self, window: &mut Window, cx: &mut Context<Self>) {
		let Some(layer) = self.selected.and_then(|index| self.project.layers.get(index)).cloned() else {
			return;
		};
		self.zoom.update(cx, |slider, cx| slider.set_value(layer.zoom, window, cx));
		self.offset_x.update(cx, |slider, cx| slider.set_value(layer.offset_x, window, cx));
		self.offset_y.update(cx, |slider, cx| slider.set_value(layer.offset_y, window, cx));
		self.rotation.update(cx, |slider, cx| slider.set_value(layer.rotation, window, cx));
	}

	fn add_layer(&mut self, cx: &mut Context<Self>) {
		if self.project.layers.len() >= startup::MAX_LAYERS {
			self.status = Some(format!("A project can have at most {} layers", startup::MAX_LAYERS));
			cx.notify();
			return;
		}
		cx.spawn(async move |this, cx| {
			let Some(file) = rfd::AsyncFileDialog::new().add_filter("Images", startup::ALLOWED_EXTENSIONS).pick_file().await else {
				return;
			};
			let name = file.file_name();
			let bytes = file.read().await;
			let _ = this.update(cx, |this, cx| {
				if let Err(error) = startup::validate_file(&name, bytes.len()) {
					this.status = Some(format!("{error:#}"));
					cx.notify();
					return;
				}
				let lower = name.to_ascii_lowercase();
				let mime = if lower.ends_with(".svg") {
					"image/svg+xml"
				} else if lower.ends_with(".png") {
					"image/png"
				} else if lower.ends_with(".bmp") {
					"image/bmp"
				} else {
					"image/jpeg"
				};
				use base64::Engine as _;
				let image = format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(&bytes));
				let layer = Layer::new(
					format!("{}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or_default()),
					name.clone(),
					image,
				);
				let decoded = decode_layer(&layer);
				if decoded.is_none() {
					this.status = Some(format!("{name} could not be decoded"));
					cx.notify();
					return;
				}
				this.project.layers.push(layer);
				this.decoded.push(decoded);
				this.selected = Some(this.project.layers.len() - 1);
				this.sync_controls = true;
				this.status = None;
				this.recompose();
				cx.notify();
			});
		})
		.detach();
	}

	fn save(&mut self, cx: &mut Context<Self>) {
		if self.busy {
			return;
		}
		self.busy = true;
		let revision = self.revision;
		self.status = Some("Saving project…".into());
		let (core, device, project) = (self.core.clone(), self.device.id.clone(), self.project.clone());
		let job = self.runtime.spawn(async move { core.save_startup_project(&device, project).await });
		cx.spawn(async move |this, cx| {
			let result = job.await;
			match &result {
				Ok(Err(error)) => log::warn!("Could not save startup project: {error:#}"),
				Err(error) => log::warn!("Startup project save task failed: {error}"),
				_ => {}
			}
			let _ = this.update(cx, |this, cx| {
				this.busy = false;
				this.status = Some(match result {
					Ok(Ok(())) => {
						this.saved_revision = revision;
						if this.revision == revision {
							"Project saved".into()
						} else {
							"New changes haven’t been saved.".into()
						}
					}
					Ok(Err(error)) => format!("Could not save project: {error:#}"),
					Err(error) => format!("Could not save project: {error}"),
				});
				cx.notify();
			});
		})
		.detach();
		cx.notify();
	}

	fn write(&mut self, cx: &mut Context<Self>) {
		if self.busy {
			return;
		}
		self.busy = true;
		let revision = self.revision;
		self.status = Some("Writing startup image…".into());
		let (core, device) = (self.core.clone(), self.device.id.clone());
		let (project, decoded, output) = (self.project.clone(), self.decoded.clone(), self.output);
		let recovery = (core.clone(), device.clone());
		let job = self.runtime.spawn(async move {
			core.save_startup_project(&device, project.clone()).await?;
			let image = tokio::task::spawn_blocking(move || image::DynamicImage::ImageRgba8(startup::compose(&project.layers, &decoded, output))).await?;
			core.set_startup_image(&device, image).await
		});
		cx.spawn(async move |this, cx| {
			let result = job.await;
			match &result {
				Ok(Err(error)) => log::warn!("Could not write startup image: {error:#}"),
				Err(error) => log::warn!("Startup image write task failed: {error}"),
				_ => {}
			}
			let succeeded = matches!(result, Ok(Ok(())));
			let update_failed = this
				.update(cx, |this, cx| {
					this.busy = false;
					this.written |= succeeded;
					if succeeded {
						this.saved_revision = revision;
					}
					this.status = Some(match result {
						Ok(Ok(())) if this.revision != revision => "Image written. New changes haven’t been saved.".into(),
						Ok(Ok(())) => "Startup image written. Close this editor to resume your profile.".into(),
						Ok(Err(error)) => format!("Could not write startup image: {error:#}"),
						Err(error) => format!("Could not write startup image: {error}"),
					});
					cx.notify();
				})
				.is_err();
			if update_failed && succeeded {
				recovery.0.resume_rendering(&recovery.1).await;
			}
		})
		.detach();
		cx.notify();
	}

	fn render_mask(&self, scale: f32) -> impl Iterator<Item = gpui::Div> {
		let outline = move |x: u32, y: u32, width: u32, height: u32| {
			div()
				.absolute()
				.left(px(x as f32 * scale))
				.top(px(y as f32 * scale))
				.w(px(width as f32 * scale))
				.h(px(height as f32 * scale))
				.border_1()
				.border_color(Hsla::from(rgb(colour::ACCENT)).opacity(0.7))
		};
		let keys = AKP05_MASK.key_y.into_iter().flat_map(|y| AKP05_MASK.key_x.into_iter().map(move |x| (x, y)));
		let (strip_x, strip_y, strip_width, strip_height) = AKP05_MASK.strip;
		keys.map(move |(x, y)| outline(x, y, AKP05_MASK.key_size, AKP05_MASK.key_size))
			.chain(std::iter::once(outline(strip_x, strip_y, strip_width, strip_height)))
	}
}

impl Render for StartupEditor {
	fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		if self.confirm_discard {
			let workspace = self.workspace.clone();
			return panel_frame(
				"Unsaved changes",
				self.workspace.clone(),
				div().flex().flex_col().gap_3().child("Discard the changes to your startup image?").child(
					div()
						.flex()
						.gap_2()
						.child(chip("startup-keep", "Keep editing", true).on_click(cx.listener(|this, _, _, cx| {
							this.confirm_discard = false;
							cx.notify();
						})))
						.child(chip("startup-discard", "Discard changes", false).text_color(rgb(colour::danger())).on_click(move |_, _, cx| {
							let _ = workspace.update(cx, |ws, cx| ws.finish_close_panel(cx));
						})),
				),
			);
		}
		if self.sync_controls {
			self.sync_controls = false;
			self.load_sliders(window, cx);
		}
		let scale = (386.0 / self.output.0 as f32).min(246.0 / self.output.1 as f32);
		let show_mask = self.output == (810, 470);
		let preview = div()
			.id("startup-preview")
			.relative()
			.w(px(self.output.0 as f32 * scale))
			.h(px(self.output.1 as f32 * scale))
			.bg(rgb(0x000000))
			.when_some(self.preview.clone(), |this, image| this.child(img(ImageSource::from(image)).size_full()))
			.when(show_mask, |this| this.children(self.render_mask(scale)))
			.on_mouse_down(
				gpui::MouseButton::Left,
				cx.listener(|this, event: &gpui::MouseDownEvent, _, _| {
					this.drag = this.selected.and_then(|index| {
						this.project.layers.get(index).map(|layer| LayerDrag {
							index,
							start: event.position,
							offset: (layer.offset_x, layer.offset_y),
						})
					});
				}),
			)
			.on_mouse_move(cx.listener(move |this, event: &gpui::MouseMoveEvent, _, cx| {
				if !event.dragging() {
					this.drag = None;
					return;
				}
				let Some(drag) = &this.drag else { return };
				let Some(layer) = this.project.layers.get_mut(drag.index) else { return };
				layer.offset_x = (drag.offset.0 + f32::from(event.position.x - drag.start.x) / scale).clamp(-(this.output.0 as f32), this.output.0 as f32);
				layer.offset_y = (drag.offset.1 + f32::from(event.position.y - drag.start.y) / scale).clamp(-(this.output.1 as f32), this.output.1 as f32);
				this.recompose();
				cx.notify();
			}))
			.on_mouse_up(
				gpui::MouseButton::Left,
				cx.listener(|this, _, window, cx| {
					this.drag = None;
					this.load_sliders(window, cx);
					cx.notify();
				}),
			)
			.on_mouse_up_out(
				gpui::MouseButton::Left,
				cx.listener(|this, _, window, cx| {
					this.drag = None;
					this.load_sliders(window, cx);
					cx.notify();
				}),
			);
		let layers = self.project.layers.iter().enumerate().rev().map(|(index, layer)| {
			let active = self.selected == Some(index);
			div()
				.flex()
				.justify_between()
				.items_center()
				.px_2()
				.py_1()
				.rounded_md()
				.when(active, |this| this.bg(rgb(colour::raised())))
				.child(
					div()
						.id(SharedString::from(format!("layer-{index}")))
						.min_w_0()
						.truncate()
						.flex_1()
						.cursor_pointer()
						.text_sm()
						.child(layer.name.clone())
						.on_click(cx.listener(move |this, _, window, cx| {
							this.selected = Some(index);
							this.load_sliders(window, cx);
							cx.notify();
						})),
				)
				.child(
					div()
						.flex()
						.gap_1()
						.child(
							chip(format!("layer-up-{index}"), "Up", false)
								.disabled(index + 1 >= self.project.layers.len())
								.on_click(cx.listener(move |this, _, window, cx| {
									if index + 1 < this.project.layers.len() {
										this.project.layers.swap(index, index + 1);
										this.decoded.swap(index, index + 1);
										this.selected = Some(index + 1);
										this.load_sliders(window, cx);
										this.recompose();
										cx.notify();
									}
								})),
						)
						.child(
							chip(format!("layer-down-{index}"), "Down", false)
								.disabled(index == 0)
								.on_click(cx.listener(move |this, _, window, cx| {
									if index > 0 {
										this.project.layers.swap(index, index - 1);
										this.decoded.swap(index, index - 1);
										this.selected = Some(index - 1);
										this.load_sliders(window, cx);
										this.recompose();
										cx.notify();
									}
								})),
						)
						.child(
							chip(format!("layer-remove-{index}"), "Remove", false)
								.text_color(rgb(colour::danger()))
								.on_click(cx.listener(move |this, _, window, cx| {
									this.project.layers.remove(index);
									this.decoded.remove(index);
									this.selected = (!this.project.layers.is_empty()).then(|| index.min(this.project.layers.len() - 1));
									this.recompose();
									this.load_sliders(window, cx);
									cx.notify();
								})),
						),
				)
		});
		let control = |label: &'static str, slider: &Entity<SliderState>, cx: &Context<Self>| {
			let value = slider.read(cx).value().start();
			div()
				.flex()
				.items_center()
				.gap_3()
				.child(div().w(px(80.0)).text_sm().child(label))
				.child(div().flex_1().child(Slider::new(slider)))
				.child(div().w(px(56.0)).text_sm().child(format!("{value:.2}")))
		};
		let has_layer = self.selected.is_some();
		panel_frame(
			"Startup image",
			self.workspace.clone(),
			div()
				.flex()
				.flex_col()
				.gap_3()
				.child(
					div()
						.text_xs()
						.text_color(rgb(colour::muted()))
						.child(format!("Boot logo of {} ({} x {})", self.device.name, self.output.0, self.output.1)),
				)
				.child(
					div()
						.flex()
						.gap_2()
						.child(
							chip("startup-add", "Add image", !has_layer)
								.disabled(self.busy || self.project.layers.len() >= startup::MAX_LAYERS)
								.on_click(cx.listener(|this, _, _, cx| this.add_layer(cx))),
						)
						.child(
							chip("startup-save", "Save project", false)
								.disabled(self.busy || self.saved_revision == self.revision)
								.on_click(cx.listener(|this, _, _, cx| this.save(cx))),
						)
						.child(
							chip("startup-write", if self.busy { "Working…" } else { "Write to device" }, has_layer)
								.disabled(self.busy || !has_layer || !self.connected)
								.on_click(cx.listener(|this, _, _, cx| this.write(cx))),
						),
				)
				.when(!self.connected, |this| {
					this.child(div().text_sm().child("Device disconnected. You can still save the project on this computer."))
				})
				.when_some(self.status.clone(), |this, status| this.child(div().text_xs().text_color(rgb(colour::muted())).child(status)))
				.child(
					div().flex().gap_4().child(preview).child(
						div()
							.flex()
							.flex_col()
							.flex_1()
							.gap_3()
							.when(!has_layer, |this| {
								this.child("Add an image to start. Save project keeps a copy on this computer. Write to device updates the boot logo.")
							})
							.when(has_layer, |this| {
								this.child(div().text_sm().child("Drag the image to position the selected layer."))
									.child(control("Zoom", &self.zoom, cx))
									.child(control("Offset X", &self.offset_x, cx))
									.child(control("Offset Y", &self.offset_y, cx))
									.child(control("Rotation", &self.rotation, cx))
							}),
					),
				)
				.when(has_layer, |this| this.child(heading("LAYERS")).children(layers)),
		)
	}
}
