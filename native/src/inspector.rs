//! The panel under the device that edits the selected action: its look (title, image) and its
//! settings form. Replaces the HTML property inspectors.

use crate::core::Core;
use crate::forms::{self, Field, FieldKind};
use crate::model::{ActionInstance, ActionKind, ActionState, Alignment, Controller};
use crate::ui::{colour, DragAction, Workspace};

use base64::Engine as _;
use gpui::{div, prelude::*, px, rgb, AnyElement, Context, Entity, IntoElement, ParentElement, Render, SharedString, Styled, Subscription, WeakEntity, Window};
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::slider::{Slider, SliderEvent, SliderState};
use gpui_component::switch::Switch;
use serde_json::Value;

/// Which instance the inspector edits. `index` 0 is the slot, `n + 1` is child `n`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
	pub device: String,
	pub profile: String,
	pub controller: Controller,
	pub position: u8,
	pub index: u16,
	pub kind: ActionKind,
}

pub struct Inspector {
	target: Target,
	core: Core,
	runtime: tokio::runtime::Handle,
	workspace: WeakEntity<Workspace>,
	settings: Value,
	state_index: usize,
	state: ActionState,
	appearance_open: bool,
	children: Vec<ActionKind>,
	profiles: Vec<String>,
	inputs: Vec<(Field, Entity<InputState>)>,
	ranges: Vec<(Field, Entity<SliderState>)>,
	title: Entity<InputState>,
	title_colour: Entity<InputState>,
	title_size: Entity<SliderState>,
	/// Discord application id and secret inputs (Discord actions only).
	discord: Option<(Entity<InputState>, Entity<InputState>)>,
	discord_settings: Value,
	_subscriptions: Vec<Subscription>,
}

impl Inspector {
	#[allow(clippy::too_many_arguments)]
	pub fn new(
		target: Target,
		instance: &ActionInstance,
		profiles: Vec<String>,
		discord_settings: Value,
		core: Core,
		runtime: tokio::runtime::Handle,
		workspace: WeakEntity<Workspace>,
		window: &mut Window,
		cx: &mut Context<Self>,
	) -> Self {
		let mut subscriptions = Vec::new();
		let mut inputs = Vec::new();
		let mut ranges = Vec::new();
		for field in forms::fields(target.kind) {
			match field.kind {
				FieldKind::Text { placeholder } | FieldKind::Number { placeholder } | FieldKind::MultiLine { placeholder } => {
					let multi_line = matches!(field.kind, FieldKind::MultiLine { .. });
					let value = forms::display(instance.settings.get(field.key));
					let state = cx.new(|cx| {
						let state = InputState::new(window, cx).placeholder(placeholder).default_value(value);
						if multi_line {
							state.auto_grow(2, 6)
						} else {
							state
						}
					});
					let field = *field;
					subscriptions.push(cx.subscribe_in(&state, window, move |this, state, event: &InputEvent, _, cx| {
						if matches!(event, InputEvent::Change) {
							let text = state.read(cx).value().to_string();
							this.set_setting(field.key, forms::parse(field.kind, &text));
						}
					}));
					inputs.push((field, state));
				}
				FieldKind::Range { min, max, default, .. } => {
					let value = instance.settings.get(field.key).and_then(Value::as_i64).unwrap_or(default);
					let state = cx.new(|_| SliderState::new().min(min as f32).max(max as f32).step(1.0).default_value(value as f32));
					let field = *field;
					subscriptions.push(cx.subscribe_in(&state, window, move |this, _, event: &SliderEvent, _, cx| {
						let SliderEvent::Change(value) = event;
						this.set_setting(field.key, Value::from(value.start().round() as i64));
						cx.notify();
					}));
					ranges.push((field, state));
				}
				FieldKind::Toggle | FieldKind::Choice(_) | FieldKind::NumberChoice(_) | FieldKind::Profiles | FieldKind::Lookup { .. } => {}
			}
		}

		let state_index = usize::from(instance.current_state).min(instance.states.len().saturating_sub(1));
		let state = instance.states.get(state_index).cloned().unwrap_or_default();
		let title = cx.new(|cx| InputState::new(window, cx).placeholder("Title").default_value(state.text.clone()).auto_grow(1, 3));
		subscriptions.push(cx.subscribe_in(&title, window, |this, input, event: &InputEvent, _, cx| {
			if matches!(event, InputEvent::Change) {
				this.state.text = input.read(cx).value().to_string();
				this.push_state();
			}
		}));
		let title_colour = cx.new(|cx| InputState::new(window, cx).placeholder("#FFFFFF").default_value(state.colour.clone()));
		subscriptions.push(cx.subscribe_in(&title_colour, window, |this, input, event: &InputEvent, _, cx| {
			if matches!(event, InputEvent::Change) {
				this.state.colour = input.read(cx).value().to_string();
				this.push_state();
			}
		}));
		let title_size = cx.new(|_| SliderState::new().min(6.0).max(40.0).step(1.0).default_value(f32::from(state.size)));
		subscriptions.push(cx.subscribe_in(&title_size, window, |this, _, event: &SliderEvent, _, cx| {
			let SliderEvent::Change(value) = event;
			this.state.size = value.start().round() as u16;
			this.push_state();
			cx.notify();
		}));

		let discord = target.kind.uuid().starts_with("me.amankhanna.oadiscord.").then(|| {
			let text = |key: &str| discord_settings.get(key).and_then(Value::as_str).unwrap_or_default().to_owned();
			let id = cx.new(|cx| InputState::new(window, cx).placeholder("Client ID").default_value(text("clientId")));
			let secret = cx.new(|cx| InputState::new(window, cx).placeholder("Client Secret").masked(true).default_value(text("clientSecret")));
			(id, secret)
		});
		// Like a property inspector page opening: the action may send its option lists.
		let (message_core, message_target) = (core.clone(), target.clone());
		runtime.spawn(async move {
			message_core
				.inspector_message(&message_target.device, message_target.controller, message_target.position, message_target.index, None)
				.await
		});
		Self {
			discord,
			discord_settings,
			target,
			core,
			runtime,
			workspace,
			settings: instance.settings.clone(),
			state_index,
			state,
			appearance_open: false,
			children: instance.children.iter().map(|child| child.kind).collect(),
			profiles,
			inputs,
			ranges,
			title,
			title_colour,
			title_size,
			_subscriptions: subscriptions,
		}
	}

	pub fn target(&self) -> &Target {
		&self.target
	}

	/// New data from a snapshot. Inputs keep their text so typing is never interrupted.
	pub fn sync(&mut self, instance: &ActionInstance, profiles: Vec<String>, cx: &mut Context<Self>) {
		self.children = instance.children.iter().map(|child| child.kind).collect();
		self.profiles = profiles;
		if let Some(state) = instance.states.get(self.state_index) {
			self.state.image = state.image.clone();
		}
		cx.notify();
	}

	pub fn set_discord_settings(&mut self, value: Value, cx: &mut Context<Self>) {
		self.discord_settings = value;
		cx.notify();
	}

	fn context(&self) -> String {
		crate::builtin::context_string(&self.target.device, &self.target.profile, self.target.controller, self.target.position, self.target.index)
	}

	/// Save the Discord application details; the Discord code then reconnects and authorises.
	fn connect_discord(&self, cx: &mut Context<Self>) {
		let Some((id, secret)) = &self.discord else { return };
		let mut value = if self.discord_settings.is_object() {
			self.discord_settings.clone()
		} else {
			Value::Object(Default::default())
		};
		value["clientId"] = Value::from(id.read(cx).value().trim().to_owned());
		value["clientSecret"] = Value::from(secret.read(cx).value().trim().to_owned());
		let core = self.core.clone();
		self.runtime.spawn(async move { core.set_discord_settings(value).await });
	}

	fn render_discord(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
		let (id, secret) = self.discord.as_ref()?;
		let connected = self.discord_settings.get("accessToken").and_then(Value::as_str).is_some_and(|token| !token.is_empty());
		let error = self.discord_settings.get("error").and_then(Value::as_str).map(str::to_owned);
		Some(
			div()
				.flex()
				.flex_col()
				.gap_2()
				.child(div().text_xs().text_color(rgb(colour::muted())).child("DISCORD APPLICATION"))
				.child(
					div()
						.text_xs()
						.text_color(rgb(colour::muted()))
						.child("Create an application at discord.com/developers, add http://localhost as a redirect URI, then paste its client ID and secret."),
				)
				.child(Input::new(id))
				.child(Input::new(secret))
				.child(
					div()
						.flex()
						.items_center()
						.gap_2()
						.child(chip("discord-connect".into(), "Connect", false).on_click(cx.listener(|this, _, _, cx| this.connect_discord(cx))))
						.child(div().text_xs().text_color(rgb(colour::muted())).child(if connected { "Authorised" } else { "Not authorised" })),
				)
				.when_some(error, |this, error| this.child(div().text_xs().text_color(rgb(colour::danger())).child(error)))
				.into_any_element(),
		)
	}

	/// A list the action sent to its inspector, as selectable chips.
	fn render_lookup(&self, key: &'static str, list: &str, label: &str, whole: bool, request: Option<&'static str>, cx: &mut Context<Self>) -> AnyElement {
		let items = crate::builtin::openaction::inspector_data(&self.context())
			.and_then(|data| data.get(list).and_then(Value::as_array).cloned())
			.unwrap_or_default();
		if items.is_empty() {
			return div()
				.text_xs()
				.text_color(rgb(colour::muted()))
				.child("Nothing to choose yet (is Discord connected?)")
				.into_any_element();
		}
		let current = self.settings.get(key).cloned().unwrap_or(Value::Null);
		div()
			.flex()
			.flex_wrap()
			.gap_1()
			.children(items.into_iter().enumerate().map(|(index, item)| {
				let id = item.get("id").or_else(|| item.get("sound_id")).cloned().unwrap_or(Value::Null);
				let text = item.get(label).and_then(Value::as_str).unwrap_or("?").to_owned();
				let value = if whole { item.clone() } else { id.clone() };
				let active = current == value;
				chip(SharedString::from(format!("{key}-{index}")), text, active).on_click(cx.listener(move |this, _, _, cx| {
					this.set_setting(key, value.clone());
					if let Some(request) = request {
						let payload = serde_json::json!({ "action": request, key: id.clone() });
						let (core, target) = (this.core.clone(), this.target.clone());
						this.runtime
							.spawn(async move { core.inspector_message(&target.device, target.controller, target.position, target.index, Some(payload)).await });
					}
					cx.notify();
				}))
			}))
			.into_any_element()
	}

	fn set_setting(&mut self, key: &str, value: Value) {
		if !self.settings.is_object() {
			self.settings = Value::Object(Default::default());
		}
		self.settings[key] = value;
		let (core, target, settings) = (self.core.clone(), self.target.clone(), self.settings.clone());
		self.runtime
			.spawn(async move { core.set_settings(&target.device, target.controller, target.position, target.index, settings).await });
	}

	fn push_state(&self) {
		let (core, target, state, index) = (self.core.clone(), self.target.clone(), self.state.clone(), self.state_index);
		self.runtime
			.spawn(async move { core.set_state(&target.device, target.controller, target.position, target.index, index, state).await });
	}

	fn choose_image(&mut self, cx: &mut Context<Self>) {
		cx.spawn(async move |this, cx| {
			let Some(file) = rfd::AsyncFileDialog::new().add_filter("Images", &["png", "jpg", "jpeg", "gif", "bmp", "svg", "webp"]).pick_file().await else {
				return;
			};
			let bytes = file.read().await;
			let Some(source) = image_data_url(file.file_name().as_str(), &bytes) else { return };
			let _ = this.update(cx, |this, cx| {
				this.state.image = source;
				this.push_state();
				cx.notify();
			});
		})
		.detach();
	}

	fn render_field(&self, field: &Field, cx: &mut Context<Self>) -> AnyElement {
		let label = match (field.key, self.target.controller) {
			("down", Controller::Keypad) => "On press",
			("up", Controller::Keypad) => "On release",
			("down", Controller::Encoder) => "Press dial",
			("up", Controller::Encoder) => "Release dial",
			("rotate", _) => "Turn (%d = ticks)",
			("anticlockwise", _) => "Turn left",
			("clockwise", _) => "Turn right",
			_ => field.label,
		};
		let label = div().w(px(145.)).flex_shrink_0().pt_1().text_sm().text_color(rgb(colour::muted())).child(label);
		let body: AnyElement = match field.kind {
			FieldKind::Text { .. } | FieldKind::Number { .. } | FieldKind::MultiLine { .. } => match self.inputs.iter().find(|(candidate, _)| candidate.key == field.key) {
				Some((_, state)) => Input::new(state).into_any_element(),
				None => div().into_any_element(),
			},
			FieldKind::Toggle => {
				let key = field.key;
				let checked = self
					.settings
					.get(key)
					.and_then(Value::as_bool)
					.unwrap_or_else(|| self.target.kind == ActionKind::Weather && forms::defaults(self.target.kind).get(key).and_then(Value::as_bool).unwrap_or(false));
				let entity = cx.entity().downgrade();
				Switch::new(SharedString::from(format!("toggle-{key}")))
					.checked(checked)
					.on_click(move |checked, _, cx| {
						let checked = *checked;
						let _ = entity.update(cx, |this, cx| {
							this.set_setting(key, Value::Bool(checked));
							cx.notify();
						});
					})
					.into_any_element()
			}
			FieldKind::Choice(options) => {
				let current = self.settings.get(field.key).and_then(Value::as_str).map(str::to_owned);
				let fallback = options.first().map(|(value, _)| *value);
				let selected = current.as_deref().or(fallback);
				let key = field.key;
				chips(options.iter().map(|(value, label)| (Value::from(*value), *label, selected == Some(*value))).collect(), key, cx)
			}
			FieldKind::NumberChoice(options) => {
				let current = self.settings.get(field.key).and_then(Value::as_i64);
				let key = field.key;
				chips(options.iter().map(|(value, label)| (Value::from(*value), *label, current == Some(*value))).collect(), key, cx)
			}
			FieldKind::Range { suffix, .. } => match self.ranges.iter().find(|(candidate, _)| candidate.key == field.key) {
				Some((_, state)) => {
					let value = state.read(cx).value().start().round() as i64;
					div()
						.flex()
						.items_center()
						.gap_3()
						.child(div().flex_1().child(Slider::new(state)))
						.child(div().w(px(48.0)).text_sm().child(format!("{value}{suffix}")))
						.into_any_element()
				}
				None => div().into_any_element(),
			},
			FieldKind::Profiles => self.render_profiles(field.key, cx),
			FieldKind::Lookup { list, label, whole, request } => self.render_lookup(field.key, list, label, whole, request, cx),
		};
		div().flex().gap_3().child(label).child(div().flex_1().min_w_0().child(body)).into_any_element()
	}

	/// Profile Pagination: checked profiles in page order; click to add or remove.
	fn render_profiles(&self, key: &'static str, cx: &mut Context<Self>) -> AnyElement {
		let selected = forms::profile_list(&self.settings);
		let rows = self.profiles.iter().map(|profile| {
			let page = selected.iter().position(|candidate| candidate == profile);
			let name = profile.clone();
			div()
				.id(SharedString::from(format!("page-{profile}")))
				.flex()
				.justify_between()
				.px_2()
				.py_1()
				.rounded_md()
				.cursor_pointer()
				.text_sm()
				.when(page.is_some(), |this| this.bg(rgb(colour::raised())))
				.hover(|this| this.bg(rgb(colour::border())))
				.child(profile.clone())
				.child(div().text_color(rgb(colour::muted())).child(page.map(|page| format!("Page {}", page + 1)).unwrap_or_default()))
				.on_click(cx.listener(move |this, _, _, cx| {
					let mut pages = forms::profile_list(&this.settings);
					match pages.iter().position(|candidate| *candidate == name) {
						Some(index) => {
							pages.remove(index);
						}
						None => pages.push(name.clone()),
					}
					this.set_setting(key, Value::from(pages));
					cx.notify();
				}))
		});
		div().flex().flex_col().gap_1().children(rows).into_any_element()
	}

	fn render_children(&self) -> AnyElement {
		let position = self.target.position;
		let drop_workspace = self.workspace.clone();
		let rows = self.children.iter().enumerate().map(|(index, kind)| {
			let workspace = self.workspace.clone();
			let remove_workspace = self.workspace.clone();
			let move_button = |label: &'static str, to: Option<usize>| {
				use gpui_component::Disableable as _;
				let workspace = self.workspace.clone();
				chip(format!("step-{index}-{label}").into(), label, false).disabled(to.is_none()).on_click(move |_, _, cx| {
					if let Some(to) = to {
						let _ = workspace.update(cx, |ws, cx| ws.move_step(index, to, cx));
					}
				})
			};
			div()
				.id(SharedString::from(format!("child-{index}")))
				.gap_1()
				.flex()
				.items_center()
				.justify_between()
				.px_2()
				.py_1()
				.rounded_md()
				.bg(rgb(colour::raised()))
				.text_sm()
				.child(
					chip(SharedString::from(format!("child-edit-{index}")), format!("{}. {}", index + 1, kind.name()), false)
						.flex_1()
						.on_click(move |_, _, cx| {
							let _ = workspace.update(cx, |workspace, cx| workspace.select_child(Some(index as u16 + 1), cx));
						}),
				)
				.when(self.children.len() > 1, |row| {
					row.child(move_button("Up", index.checked_sub(1)))
						.child(move_button("Down", (index + 1 < self.children.len()).then_some(index + 1)))
				})
				.child(
					chip(SharedString::from(format!("child-remove-{index}")), "Remove", false)
						.text_color(rgb(colour::danger()))
						.on_click(move |_, _, cx| {
							let _ = remove_workspace.update(cx, |ws, cx| ws.remove_step(index, cx));
						}),
				)
		});
		div()
			.flex()
			.flex_col()
			.gap_1()
			.children(rows)
			.child(
				div()
					.id("child-drop")
					.p_3()
					.rounded_md()
					.border_1()
					.border_dashed()
					.border_color(rgb(colour::border()))
					.text_sm()
					.text_color(rgb(colour::muted()))
					.text_center()
					.child(if self.children.is_empty() {
						"Click an action on the right or drop it here to add the first step."
					} else {
						"Drop here to add another step"
					})
					.drag_over::<DragAction>(|style, _, _, _| style.border_color(rgb(colour::ACCENT)))
					.on_drop(move |payload: &DragAction, _, cx| {
						let _ = drop_workspace.update(cx, |ws, cx| ws.append_step(position, payload.0, cx));
					}),
			)
			.into_any_element()
	}

	fn render_appearance(&self, cx: &mut Context<Self>) -> AnyElement {
		let alignments = [(Alignment::Top, "Top"), (Alignment::Middle, "Middle"), (Alignment::Bottom, "Bottom")];
		let entity = cx.entity().downgrade();
		let show = self.state.show;
		let underline = self.state.underline;
		let size = self.title_size.read(cx).value().start().round() as i64;
		let underline_entity = entity.clone();
		div()
			.flex()
			.flex_col()
			.gap_2()
			.child(
				div()
					.flex()
					.gap_2()
					.child(chip("image-choose".into(), "Choose image", false).on_click(cx.listener(|this, _, _, cx| this.choose_image(cx))))
					.child(chip("image-reset".into(), "Reset image", false).on_click(cx.listener(|this, _, _, cx| {
						this.state.image.clear();
						this.push_state();
						cx.notify();
					}))),
			)
			.child(div().text_xs().text_color(rgb(colour::muted())).child("Title"))
			.child(Input::new(&self.title))
			.child(
				div()
					.flex()
					.gap_4()
					.items_center()
					.child(Switch::new("title-show").checked(show).label("Show title").on_click(move |checked, _, cx| {
						let checked = *checked;
						let _ = entity.update(cx, |this, cx| {
							this.state.show = checked;
							this.push_state();
							cx.notify();
						});
					}))
					.child(Switch::new("title-underline").checked(underline).label("Underline").on_click(move |checked, _, cx| {
						let checked = *checked;
						let _ = underline_entity.update(cx, |this, cx| {
							this.state.underline = checked;
							this.push_state();
							cx.notify();
						});
					})),
			)
			.child(div().flex().gap_1().children(alignments.into_iter().map(|(alignment, label)| {
				let active = self.state.alignment == alignment;
				chip(SharedString::from(format!("align-{label}")), label, active).on_click(cx.listener(move |this, _, _, cx| {
					this.state.alignment = alignment;
					this.push_state();
					cx.notify();
				}))
			})))
			.child(
				div()
					.flex()
					.items_center()
					.gap_3()
					.child(div().text_sm().child("Colour"))
					.child(div().w(px(96.0)).child(Input::new(&self.title_colour)))
					.child(div().text_sm().child("Size"))
					.child(div().flex_1().child(Slider::new(&self.title_size)))
					.child(div().w(px(40.0)).text_sm().child(format!("{size}px"))),
			)
			.into_any_element()
	}
}

/// A row of selectable values for a setting.
fn chips(options: Vec<(Value, &'static str, bool)>, key: &'static str, cx: &mut Context<Inspector>) -> AnyElement {
	div()
		.flex()
		.flex_wrap()
		.gap_1()
		.children(options.into_iter().map(|(value, label, active)| {
			chip(SharedString::from(format!("{key}-{label}")), label, active).on_click(cx.listener(move |this, _, _, cx| {
				this.set_setting(key, value.clone());
				cx.notify();
			}))
		}))
		.into_any_element()
}

fn chip(id: SharedString, label: impl Into<SharedString>, active: bool) -> gpui_component::button::Button {
	crate::panels::chip(id, label, active)
}

/// A chosen image as a data URL: fitted into a 288 px square (port of `resizeImage`); GIF and SVG kept as-is.
fn image_data_url(name: &str, bytes: &[u8]) -> Option<String> {
	let lower = name.to_ascii_lowercase();
	let encode = |mime: &str, data: &[u8]| format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(data));
	if lower.ends_with(".gif") {
		return Some(encode("image/gif", bytes));
	}
	if lower.ends_with(".svg") {
		return Some(encode("image/svg+xml", bytes));
	}
	let image = image::load_from_memory(bytes).ok()?.to_rgba8();
	let fitted = crate::render::fit_square(&image);
	let mut png = Vec::new();
	fitted.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).ok()?;
	Some(encode("image/png", &png))
}

impl Inspector {
	pub fn appearance_open(&self) -> bool {
		self.appearance_open
	}
	pub fn toggle_appearance(&mut self, cx: &mut Context<Self>) {
		self.appearance_open = !self.appearance_open;
		cx.notify();
	}
}

impl Render for Inspector {
	fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		if self.appearance_open {
			return self.render_appearance(cx);
		}
		let kind = self.target.kind;
		let fields = forms::fields(kind);
		let field_elements: Vec<_> = fields
			.iter()
			.filter(|field| self.target.controller == Controller::Encoder || !matches!(field.key, "rotate" | "clockwise" | "anticlockwise"))
			.map(|field| self.render_field(field, cx))
			.collect();
		div()
			.id("inspector")
			.w_full()
			.flex()
			.flex_col()
			.gap_2()
			.when(kind.has_children(), |this| this.child(self.render_children()))
			.when(kind == ActionKind::Toggle, |this| {
				this.child(div().text_xs().text_color(rgb(colour::muted())).child("The key displays the active step’s title and image."))
			})
			.children(self.render_discord(cx))
			.children(field_elements)
			.when_some(forms::note(kind), |this, note| this.child(div().text_xs().text_color(rgb(colour::muted())).child(note)))
			.when(!kind.has_children() && fields.is_empty() && forms::note(kind).is_none(), |this| {
				this.child(div().text_sm().text_color(rgb(colour::muted())).child(kind.tooltip()))
			})
			.into_any_element()
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn chosen_png_is_fitted_into_a_288_square() {
		let mut png = Vec::new();
		image::RgbaImage::from_pixel(100, 50, image::Rgba([1, 2, 3, 255]))
			.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
			.unwrap();
		let url = image_data_url("photo.PNG", &png).unwrap();
		let data = url.strip_prefix("data:image/png;base64,").unwrap();
		let decoded = image::load_from_memory(&base64::engine::general_purpose::STANDARD.decode(data).unwrap()).unwrap();
		assert_eq!((decoded.width(), decoded.height()), (288, 288));
	}

	#[test]
	fn gif_is_kept_unchanged() {
		let url = image_data_url("a.gif", b"GIF89a").unwrap();
		assert_eq!(url, format!("data:image/gif;base64,{}", base64::engine::general_purpose::STANDARD.encode(b"GIF89a")));
	}
}
