//! The main window: toolbar, device canvas, action library, slot inspector.

use crate::apps::ApplicationProfiles;
use crate::core::{Core, Snapshot, UiEvent};
use crate::inspector::{Inspector, Target};
use crate::model::{ActionInstance, ActionKind, Controller};
use crate::panels::{chip, ProfilesPanel, SettingsPanel, StartupEditor};
use crate::store::Settings;

use std::sync::Arc;

use gpui::{
	anchored, deferred, div, img, prelude::*, px, rgb, AnyElement, Context, Entity, FontWeight, Hsla, ImageSource, IntoElement, MouseButton, MouseDownEvent, ParentElement, Pixels, Point, Render,
	RenderImage, SharedString, Styled, Window,
};
use gpui_component::input::{Input, InputState};
use image::RgbaImage;

const KEY_SIZE: f32 = 112.0;
const KEY_GAP: f32 = 20.0;
const ZONE_WIDTH: f32 = 160.0;
const ZONE_HEIGHT: f32 = 100.0;
const KNOB_SIZE: f32 = 56.0;
pub const SIDEBAR_WIDTH: f32 = 336.0;

/// The palette. Surfaces follow the dark-theme setting; accent and danger are shared.
pub mod colour {
	use std::sync::atomic::{AtomicBool, Ordering};

	static DARK: AtomicBool = AtomicBool::new(true);

	pub fn set_dark(dark: bool) {
		DARK.store(dark, Ordering::Relaxed);
	}

	fn pick(dark: u32, light: u32) -> u32 {
		if DARK.load(Ordering::Relaxed) {
			dark
		} else {
			light
		}
	}

	pub fn app() -> u32 {
		pick(0x16171a, 0xf4f4f6)
	}
	pub fn panel() -> u32 {
		pick(0x1e1f23, 0xffffff)
	}
	pub fn raised() -> u32 {
		pick(0x2a2b30, 0xe9e9ee)
	}
	pub fn border() -> u32 {
		pick(0x34353b, 0xd4d4da)
	}
	pub fn text() -> u32 {
		pick(0xe6e6e9, 0x1c1c21)
	}
	pub fn muted() -> u32 {
		pick(0x9a9ba3, 0x62636b)
	}
	pub const ACCENT: u32 = 0x4f8cff;
	pub const DANGER: u32 = 0xe5484d;
}

/// Payload while dragging an action from the library.
#[derive(Clone, Copy)]
pub struct DragAction(pub ActionKind);

/// Payload while dragging a configured slot.
#[derive(Clone, Copy)]
struct DragSlot {
	controller: Controller,
	position: u8,
}

/// The floating label shown under the cursor while dragging.
struct DragPreview(SharedString);

impl Render for DragPreview {
	fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
		div().px_3().py_1().rounded_md().bg(rgb(colour::ACCENT)).text_color(rgb(0xffffff)).text_sm().child(self.0.clone())
	}
}

struct DeviceView {
	snapshot: Snapshot,
	keys: Vec<Arc<RenderImage>>,
	sliders: Vec<Arc<RenderImage>>,
}

struct ContextMenu {
	position: Point<Pixels>,
	controller: Controller,
	slot: u8,
}

struct UndoSlot {
	device: String,
	profile: String,
	controller: Controller,
	position: u8,
	instance: Option<ActionInstance>,
}

pub struct Workspace {
	core: Core,
	runtime: tokio::runtime::Handle,
	devices: Vec<DeviceView>,
	selected_device: Option<String>,
	settings: Settings,
	filter: Controller,
	selected_slot: Option<(Controller, u8)>,
	menu: Option<ContextMenu>,
	error: Option<String>,
	/// The child of the selected Multi/Toggle slot being edited, as `(controller, position, index)`.
	selected_child: Option<(Controller, u8, u16)>,
	inspector: Option<Entity<Inspector>>,
	panel: Option<Panel>,
	/// The action copied with the context menu.
	clipboard: Option<ActionInstance>,
	/// Discord connection details (global settings of the Discord actions).
	discord_settings: serde_json::Value,
	applications: Vec<String>,
	application_profiles: ApplicationProfiles,
	search: Option<Entity<InputState>>,
	search_subscription: Option<gpui::Subscription>,
	undo: Option<UndoSlot>,
	editing: bool,
}

/// The secondary screen shown over the workspace.
enum Panel {
	Settings(Entity<SettingsPanel>),
	Profiles(Entity<ProfilesPanel>),
	Startup(Entity<StartupEditor>),
}

/// Which panel the toolbar asked for; built on the next render, which has a window.
#[derive(Clone, Copy, PartialEq)]
enum PanelRequest {
	Settings,
	Profiles,
	Startup,
}

fn to_render_image(image: &RgbaImage) -> Arc<RenderImage> {
	let mut bgra = image.clone();
	for pixel in bgra.pixels_mut() {
		pixel.0.swap(0, 2);
	}
	Arc::new(RenderImage::new(vec![image::Frame::new(bgra)]))
}

impl Workspace {
	pub fn new(core: Core, runtime: tokio::runtime::Handle) -> Self {
		Self {
			core,
			runtime,
			devices: Vec::new(),
			selected_device: None,
			settings: Settings::default(),
			filter: Controller::Keypad,
			selected_slot: None,
			menu: None,
			error: None,
			selected_child: None,
			inspector: None,
			panel: None,
			clipboard: None,
			discord_settings: serde_json::Value::Null,
			applications: Vec::new(),
			application_profiles: ApplicationProfiles::new(),
			search: None,
			search_subscription: None,
			undo: None,
			editing: false,
		}
	}

	/// Close the open panel. Leaving the startup editor after writing resumes profile rendering.
	pub fn close_panel(&mut self, cx: &mut Context<Self>) {
		if let Some(Panel::Startup(editor)) = &self.panel {
			let editor = editor.read(cx);
			if editor.written() {
				let (core, device) = (self.core.clone(), editor.device_id().to_owned());
				self.runtime.spawn(async move { core.resume_rendering(&device).await });
			}
		}
		self.panel = None;
		cx.notify();
	}

	fn open_panel(&mut self, request: PanelRequest, window: &mut Window, cx: &mut Context<Self>) {
		self.close_panel(cx);
		let (core, runtime, workspace) = (self.core.clone(), self.runtime.clone(), cx.entity().downgrade());
		self.panel = match request {
			PanelRequest::Settings => {
				let settings = self.settings.clone();
				Some(Panel::Settings(cx.new(|cx| SettingsPanel::new(settings, core, runtime, workspace, window, cx))))
			}
			PanelRequest::Profiles => {
				let Some(device) = self.device() else { return };
				let (info, current, profiles) = (device.snapshot.info.clone(), device.snapshot.profile_id.clone(), device.snapshot.profiles.clone());
				let (applications, mapping) = (self.applications.clone(), self.application_profiles.clone());
				Some(Panel::Profiles(
					cx.new(|cx| ProfilesPanel::new(info, current, profiles, applications, mapping, core, runtime, workspace, window, cx)),
				))
			}
			PanelRequest::Startup => {
				let Some(device) = self.device() else { return };
				let info = device.snapshot.info.clone();
				let project = self.core.store().startup_project(&info.id).unwrap_or_default();
				Some(Panel::Startup(cx.new(|cx| StartupEditor::new(info, project, core, runtime, workspace, window, cx))))
			}
		};
		cx.notify();
	}

	/// Keep the open panel in step with new data; close it if its device went away.
	fn sync_panel(&mut self, cx: &mut Context<Self>) {
		let device = self
			.device()
			.map(|device| (device.snapshot.info.id.clone(), device.snapshot.profile_id.clone(), device.snapshot.profiles.clone()));
		match &self.panel {
			Some(Panel::Profiles(panel)) => match device {
				Some((id, current, profiles)) if panel.read(cx).device_id() == id => {
					let (applications, mapping) = (self.applications.clone(), self.application_profiles.clone());
					panel.update(cx, |panel, cx| panel.sync(current, profiles, applications, mapping, cx));
				}
				_ => self.panel = None,
			},
			Some(Panel::Startup(editor)) => {
				if device.is_none_or(|(id, _, _)| editor.read(cx).device_id() != id) {
					self.panel = None;
				}
			}
			Some(Panel::Settings(_)) | None => {}
		}
	}

	pub fn apply(&mut self, event: UiEvent, cx: &mut Context<Self>) {
		match event {
			UiEvent::Device(snapshot) => {
				let previous = self.devices.iter().find(|device| device.snapshot.info.id == snapshot.info.id);
				let reuse = |images: &[Arc<RgbaImage>], old: Option<&DeviceView>, controller: Controller| {
					images
						.iter()
						.enumerate()
						.map(|(index, image)| {
							old.and_then(|view| match controller {
								Controller::Keypad => view.snapshot.keys.get(index).zip(view.keys.get(index)),
								Controller::Encoder => view.snapshot.sliders.get(index).zip(view.sliders.get(index)),
							})
							.filter(|(source, _)| Arc::ptr_eq(source, image))
							.map(|(_, rendered)| rendered.clone())
							.unwrap_or_else(|| to_render_image(image))
						})
						.collect()
				};
				let view = DeviceView {
					keys: reuse(&snapshot.keys, previous, Controller::Keypad),
					sliders: reuse(&snapshot.sliders, previous, Controller::Encoder),
					snapshot: *snapshot,
				};
				let id = view.snapshot.info.id.clone();
				match self.devices.iter_mut().find(|device| device.snapshot.info.id == id) {
					Some(existing) => *existing = view,
					None => {
						self.devices.push(view);
						self.devices.sort_by(|a, b| a.snapshot.info.id.cmp(&b.snapshot.info.id));
					}
				}
				if self.selected_device.is_none() {
					self.selected_device = Some(id);
				}
				self.sync_inspector(cx);
				self.sync_panel(cx);
			}
			UiEvent::DeviceRemoved(id) => {
				self.devices.retain(|device| device.snapshot.info.id != id);
				if self.selected_device.as_deref() == Some(&id) {
					self.selected_device = self.devices.first().map(|device| device.snapshot.info.id.clone());
					self.selected_slot = None;
					self.menu = None;
				}
				self.sync_panel(cx);
			}
			UiEvent::Settings(settings) => {
				colour::set_dark(settings.darktheme);
				self.settings = settings.clone();
				if let Some(Panel::Settings(panel)) = &self.panel {
					let panel = panel.clone();
					if let Some(window) = cx.windows().first().copied() {
						let _ = window.update(cx, |_, window, cx| panel.update(cx, |panel, cx| panel.sync(settings, window, cx)));
					}
				}
			}
			UiEvent::InspectorData => {
				if let Some(inspector) = &self.inspector {
					inspector.update(cx, |_, cx| cx.notify());
				}
			}
			UiEvent::GlobalSettings { plugin, value } => {
				if plugin == crate::builtin::DISCORD_PLUGIN {
					self.discord_settings = value.clone();
					if let Some(inspector) = &self.inspector {
						inspector.update(cx, |inspector, cx| inspector.set_discord_settings(value, cx));
					}
				}
			}
			UiEvent::Applications { seen, profiles } => {
				self.applications = seen;
				self.application_profiles = profiles;
				self.sync_panel(cx);
			}
			UiEvent::Error(message) => self.error = Some(message),
		}
		cx.notify();
	}

	pub fn settings(&self) -> &Settings {
		&self.settings
	}

	fn device(&self) -> Option<&DeviceView> {
		let id = self.selected_device.as_deref()?;
		self.devices.iter().find(|device| device.snapshot.info.id == id)
	}

	/// Run a core command on the Tokio runtime for the selected device.
	fn command<F>(&self, run: impl FnOnce(Core, String) -> F)
	where
		F: Future<Output = ()> + Send + 'static,
	{
		if let Some(device) = self.selected_device.clone() {
			self.runtime.spawn(run(self.core.clone(), device));
		}
	}

	fn drop_action(&mut self, kind: ActionKind, controller: Controller, position: u8, cx: &mut Context<Self>) {
		// Check the controller before replacing what is on the slot.
		if !kind.controllers().contains(&controller) {
			self.error = Some(format!("{} cannot be placed on this slot", kind.name()));
			cx.notify();
			return;
		}
		self.remember_slot(controller, position);
		self.editing = true;
		self.selected_slot = Some((controller, position));
		self.command(move |core, device| async move { core.create_instance(&device, controller, position, kind).await });
	}

	fn remember_slot(&mut self, controller: Controller, position: u8) {
		self.undo = self.device().and_then(|device| {
			let instance = device.snapshot.profile.slots(controller).get(usize::from(position))?.clone();
			Some(UndoSlot {
				device: device.snapshot.info.id.clone(),
				profile: device.snapshot.profile_id.clone(),
				controller,
				position,
				instance,
			})
		});
	}

	fn undo_slot(&mut self, cx: &mut Context<Self>) {
		if let Some(undo) = self.undo.take() {
			let core = self.core.clone();
			self.runtime
				.spawn(async move { core.restore_instance(&undo.device, &undo.profile, undo.controller, undo.position, undo.instance).await });
			cx.notify();
		}
	}

	fn drop_slot(&mut self, from: DragSlot, controller: Controller, position: u8, cx: &mut Context<Self>) {
		if from.controller != controller {
			self.error = Some("Actions can only move between slots of the same type".to_owned());
			cx.notify();
			return;
		}
		if from.position == position {
			return;
		}
		self.selected_slot = Some((controller, position));
		self.command(move |core, device| async move { core.move_instance(&device, controller, from.position, position).await });
	}

	fn render_slot(&self, controller: Controller, position: u8, image: Arc<RenderImage>, configured: bool, (width, height): (f32, f32), cx: &mut Context<Self>) -> AnyElement {
		let selected = self.selected_slot == Some((controller, position));
		let id = SharedString::from(format!("{controller:?}-{position}"));
		let slot = div()
			.id(id)
			.tab_index(0)
			.focus(|style| style.border_color(rgb(colour::ACCENT)))
			.w(px(width))
			.h(px(height))
			.overflow_hidden()
			.border_2()
			.border_color(rgb(if selected { colour::ACCENT } else { colour::border() }))
			.bg(rgb(0x000000))
			.when(controller == Controller::Keypad, |this| this.rounded_lg())
			.child(img(ImageSource::from(image)).size_full())
			.drag_over::<DragAction>(|style, _, _, _| style.border_color(rgb(colour::ACCENT)))
			.drag_over::<DragSlot>(|style, _, _, _| style.border_color(rgb(colour::ACCENT)))
			.on_drop(cx.listener(move |this, payload: &DragAction, _, cx| this.drop_action(payload.0, controller, position, cx)))
			.on_drop(cx.listener(move |this, payload: &DragSlot, _, cx| this.drop_slot(*payload, controller, position, cx)))
			.on_click(cx.listener(move |this, _, _, cx| {
				this.selected_slot = Some((controller, position));
				this.selected_child = None;
				this.editing = configured;
				this.filter = controller;
				this.menu = None;
				cx.notify();
			}))
			.on_key_down(cx.listener(move |this, event: &gpui::KeyDownEvent, _, cx| {
				if matches!(event.keystroke.key.as_str(), "enter" | "space") {
					this.selected_slot = Some((controller, position));
					this.selected_child = None;
					this.editing = configured;
					this.filter = controller;
					this.menu = None;
					cx.stop_propagation();
					cx.notify();
				}
			}))
			.on_mouse_down(
				MouseButton::Right,
				cx.listener(move |this, event: &MouseDownEvent, _, cx| {
					this.selected_slot = Some((controller, position));
					this.menu = Some(ContextMenu {
						position: event.position,
						controller,
						slot: position,
					});
					cx.notify();
				}),
			);
		if configured {
			slot.on_drag(DragSlot { controller, position }, |_, _, _, cx| cx.new(|_| DragPreview("Move".into()))).into_any_element()
		} else {
			slot.into_any_element()
		}
	}

	fn render_device(&self, cx: &mut Context<Self>) -> AnyElement {
		let Some(device) = self.device() else {
			return div()
				.flex()
				.flex_col()
				.items_center()
				.gap_2()
				.child(div().text_xl().child(if self.settings.disabledevices { "Devices are paused" } else { "Connect your Ajazz device" }))
				.child(div().text_color(rgb(colour::muted())).child(if self.settings.disabledevices {
					"Enable devices to reconnect and use your profiles."
				} else {
					"Connect your device over USB, then choose Find devices."
				}))
				.child(
					chip("find-devices", if self.settings.disabledevices { "Enable devices" } else { "Find devices" }, true).on_click(cx.listener(|this, _, _, _| {
						let core = this.core.clone();
						if this.settings.disabledevices {
							let mut settings = this.settings.clone();
							settings.disabledevices = false;
							this.runtime.spawn(async move { core.save_settings(settings).await });
						} else {
							this.runtime.spawn(async move { core.rescan_devices().await });
						}
					})),
				)
				.into_any_element();
		};
		let info = &device.snapshot.info;
		let columns = usize::from(info.columns.max(1));
		let rows = device
			.keys
			.chunks(columns)
			.enumerate()
			.map(|(row, images)| {
				div().flex().gap(px(KEY_GAP)).children(images.iter().enumerate().map(|(column, image)| {
					let position = (row * columns + column) as u8;
					let configured = device.snapshot.profile.keys.get(usize::from(position)).is_some_and(Option::is_some);
					self.render_slot(Controller::Keypad, position, image.clone(), configured, (KEY_SIZE, KEY_SIZE), cx)
				}))
			})
			.collect::<Vec<_>>();
		let zones = device
			.sliders
			.iter()
			.enumerate()
			.map(|(position, image)| {
				let configured = device.snapshot.profile.sliders.get(position).is_some_and(Option::is_some);
				self.render_slot(Controller::Encoder, position as u8, image.clone(), configured, (ZONE_WIDTH, ZONE_HEIGHT), cx)
			})
			.collect::<Vec<_>>();
		let knobs = (0..info.encoders).map(|_| {
			div()
				.w(px(ZONE_WIDTH))
				.flex()
				.justify_center()
				.child(div().size(px(KNOB_SIZE)).rounded_full().bg(rgb(colour::raised())).border_2().border_color(rgb(colour::border())))
		});
		div()
			.flex()
			.flex_col()
			.items_center()
			.gap(px(KEY_GAP))
			.p_6()
			.rounded_xl()
			.bg(rgb(colour::panel()))
			.border_1()
			.border_color(rgb(colour::border()))
			.children(rows)
			// One continuous touch screen; internally four Encoder zones.
			.when(info.encoders > 0, |this| {
				this.child(div().flex().rounded_lg().overflow_hidden().border_2().border_color(rgb(colour::border())).children(zones))
					.child(div().flex().children(knobs))
			})
			.into_any_element()
	}

	fn render_library(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		if self.search.is_none() {
			let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search actions…"));
			self.search_subscription = Some(cx.subscribe(&search, |_, _, _: &gpui_component::input::InputEvent, cx| cx.notify()));
			self.search = Some(search);
		}
		let search = self.search.as_ref().expect("search is initialized");
		let query = search.read(cx).value().to_lowercase();
		let tab = |label: &'static str, controller: Controller, cx: &mut Context<Self>| {
			let active = self.filter == controller;
			div()
				.id(label)
				.flex_1()
				.py_1()
				.text_center()
				.rounded_md()
				.text_sm()
				.when(active, |this| this.bg(rgb(colour::raised())).font_weight(FontWeight::SEMIBOLD))
				.text_color(rgb(if active { colour::text() } else { colour::muted() }))
				.child(label)
				.on_click(cx.listener(move |this, _, _, cx| {
					this.filter = controller;
					cx.notify();
				}))
		};
		// Keys/Dials is a real filter on the action's controllers.
		let filter = self.filter;
		let groups = [
			("OpenDeck", "opendeck."),
			("Starter Pack", "com.amansprojects.starterpack."),
			("Widgets", "com.dvgamerr.widgets."),
			("Discord", "me.amankhanna.oadiscord."),
		];
		let sections = groups.into_iter().filter_map(|(title, prefix)| {
			let kinds: Vec<ActionKind> = ActionKind::ALL
				.into_iter()
				.filter(|kind| kind.uuid().starts_with(prefix) && kind.controllers().contains(&filter))
				.filter(|kind| query.is_empty() || kind.name().to_lowercase().contains(&query) || kind.tooltip().to_lowercase().contains(&query))
				.collect();
			(!kinds.is_empty()).then_some((title, kinds))
		});
		div()
			.flex()
			.flex_col()
			.gap_2()
			.child(div().text_xs().text_color(rgb(colour::muted())).child("ACTIONS"))
			.child(Input::new(search))
			.child(
				div()
					.text_xs()
					.text_color(rgb(colour::muted()))
					.child("Select a slot, then click an action to add it. You can also drag actions onto the device."),
			)
			.child(
				div()
					.flex()
					.gap_1()
					.p_1()
					.rounded_md()
					.bg(rgb(colour::app()))
					.child(tab("Keys", Controller::Keypad, cx))
					.child(tab("Dials", Controller::Encoder, cx)),
			)
			.children(sections.flat_map(|(title, kinds)| {
				std::iter::once(
					div()
						.mt_2()
						.text_xs()
						.font_weight(FontWeight::SEMIBOLD)
						.text_color(rgb(colour::muted()))
						.child(title)
						.into_any_element(),
				)
				.chain(kinds.into_iter().map(|kind| library_item(kind, cx)))
				.collect::<Vec<_>>()
			}))
	}
}

/// A draggable action in the library.
fn library_item(kind: ActionKind, cx: &mut Context<Workspace>) -> AnyElement {
	div()
		.id(SharedString::from(kind.name()))
		.tab_index(0)
		.focus(|style| style.border_1().border_color(rgb(colour::ACCENT)))
		.flex()
		.flex_col()
		.px_3()
		.py_2()
		.rounded_md()
		.bg(rgb(colour::raised()))
		.cursor_move()
		.child(div().text_sm().child(kind.name()))
		.child(div().text_xs().text_color(rgb(colour::muted())).child(kind.tooltip()))
		.on_drag(DragAction(kind), move |_, _, _, cx| cx.new(|_| DragPreview(kind.name().into())))
		.on_key_down(cx.listener(move |this, event: &gpui::KeyDownEvent, _, cx| {
			if matches!(event.keystroke.key.as_str(), "enter" | "space") {
				if let Some((controller, position)) = this.selected_slot {
					this.drop_action(kind, controller, position, cx);
				}
				cx.stop_propagation();
			}
		}))
		.on_click(cx.listener(move |this, _, _, cx| {
			if let Some((controller, position)) = this.selected_slot {
				this.drop_action(kind, controller, position, cx);
			} else {
				this.error = Some("Select a button or touch zone on your device first.".into());
				cx.notify();
			}
		}))
		.into_any_element()
}

impl Workspace {
	fn render_selectors(&self, cx: &mut Context<Self>) -> impl IntoElement {
		let devices = self.devices.iter().map(|device| {
			let id = device.snapshot.info.id.clone();
			let active = self.selected_device.as_deref() == Some(&id);
			list_item(SharedString::from(format!("device-{id}")), device.snapshot.info.name.clone(), active).on_click(cx.listener(move |this, _, _, cx| {
				this.selected_device = Some(id.clone());
				this.selected_slot = None;
				this.menu = None;
				cx.notify();
			}))
		});
		let profiles = self.device().map(|device| device.snapshot.profiles.clone()).unwrap_or_default();
		let current = self.device().map(|device| device.snapshot.profile_id.clone());
		let profiles = profiles.into_iter().map(|profile| {
			let active = current.as_deref() == Some(&profile);
			let target = profile.clone();
			list_item(SharedString::from(format!("profile-{profile}")), profile, active).on_click(cx.listener(move |this, _, _, cx| {
				let target = target.clone();
				this.selected_slot = None;
				this.command(move |core, device| async move { core.select_profile(&device, &target).await });
				cx.notify();
			}))
		});
		div()
			.flex()
			.flex_col()
			.gap_1()
			.child(div().text_xs().text_color(rgb(colour::muted())).child("DEVICE"))
			.children(devices)
			.child(div().mt_3().text_xs().text_color(rgb(colour::muted())).child("PROFILE"))
			.children(profiles)
	}

	/// Edit a child of the selected Multi/Toggle slot (`Some(n + 1)`), or the slot itself (`None`).
	pub fn select_child(&mut self, index: Option<u16>, cx: &mut Context<Self>) {
		self.editing = true;
		self.selected_child = match (index, self.selected_slot) {
			(Some(index), Some((controller, position))) => Some((controller, position, index)),
			_ => None,
		};
		cx.notify();
	}

	/// The instance the inspector should edit, with its target.
	fn inspected(&self) -> Option<(Target, ActionInstance)> {
		let device = self.device()?;
		let (controller, position) = self.selected_slot?;
		let top = device.snapshot.profile.slots(controller).get(usize::from(position))?.as_ref()?;
		let index = match self.selected_child {
			Some((c, p, index)) if c == controller && p == position && index > 0 && top.children.len() >= usize::from(index) => index,
			_ => 0,
		};
		let instance = if index == 0 { top.clone() } else { top.children[usize::from(index - 1)].clone() };
		let target = Target {
			device: device.snapshot.info.id.clone(),
			profile: device.snapshot.profile_id.clone(),
			controller,
			position,
			index,
			kind: instance.kind,
		};
		Some((target, instance))
	}

	/// Pass a new snapshot to the open inspector if it still edits the same instance.
	fn sync_inspector(&mut self, cx: &mut Context<Self>) {
		let Some(inspector) = self.inspector.clone() else { return };
		let profiles = self.device().map(|device| device.snapshot.profiles.clone()).unwrap_or_default();
		match self.inspected() {
			Some((target, instance)) if inspector.read(cx).target() == &target => inspector.update(cx, |inspector, cx| inspector.sync(&instance, profiles, cx)),
			_ => {}
		}
	}

	/// The inspector for the selection, created when the selection changes. Kept otherwise so inputs keep focus.
	fn render_inspector(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
		let Some((target, instance)) = self.inspected() else {
			self.inspector = None;
			return None;
		};
		let reuse = self.inspector.as_ref().is_some_and(|inspector| inspector.read(cx).target() == &target);
		if !reuse {
			let profiles = self.device().map(|device| device.snapshot.profiles.clone()).unwrap_or_default();
			let (core, runtime, workspace) = (self.core.clone(), self.runtime.clone(), cx.entity().downgrade());
			let discord = self.discord_settings.clone();
			self.inspector = Some(cx.new(|cx| Inspector::new(target, &instance, profiles, discord, core, runtime, workspace, window, cx)));
		}
		let inspector = self.inspector.clone()?;
		Some(div().w_full().flex().child(inspector).into_any_element())
	}

	fn render_menu(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
		let menu = self.menu.as_ref()?;
		let current = self.device()?.snapshot.profile.slots(menu.controller).get(usize::from(menu.slot)).cloned().flatten();
		let configured = current.is_some();
		let pasteable = self.clipboard.as_ref().is_some_and(|copied| copied.kind.controllers().contains(&menu.controller));
		let (controller, position) = (menu.controller, menu.slot);
		let items = div()
			.id("context-menu")
			.w(px(160.0))
			.p_1()
			.rounded_md()
			.bg(rgb(colour::raised()))
			.border_1()
			.border_color(rgb(colour::border()))
			.shadow_lg()
			.on_mouse_down_out(cx.listener(|this, _, _, cx| {
				this.menu = None;
				cx.notify();
			}))
			.child(menu_item("menu-edit", "Edit", configured).on_click(cx.listener(move |this, _, _, cx| {
				this.menu = None;
				this.selected_child = None;
				this.editing = true;
				this.selected_slot = Some((controller, position));
				cx.notify();
			})))
			.child(menu_item("menu-copy", "Copy", configured).on_click(cx.listener(move |this, _, _, cx| {
				this.menu = None;
				if let Some(instance) = current.clone() {
					this.clipboard = Some(instance);
				}
				cx.notify();
			})))
			.child(menu_item("menu-paste", "Paste", pasteable).on_click(cx.listener(move |this, _, _, cx| {
				this.menu = None;
				// The copied action must support this slot's controller.
				if let Some(instance) = this.clipboard.clone().filter(|copied| copied.kind.controllers().contains(&controller)) {
					this.remember_slot(controller, position);
					this.selected_slot = Some((controller, position));
					this.command(move |core, device| async move { core.paste_instance(&device, controller, position, instance).await });
				}
				cx.notify();
			})))
			.child(menu_item("menu-delete", "Delete", configured).on_click(cx.listener(move |this, _, _, cx| {
				this.menu = None;
				if !configured {
					cx.notify();
					return;
				}
				this.selected_slot = None;
				this.remember_slot(controller, position);
				this.command(move |core, device| async move { core.remove_instance(&device, controller, position).await });
				cx.notify();
			})));
		// `anchored` keeps the menu inside the window, like the clamped menu in the original.
		Some(deferred(anchored().position(menu.position).snap_to_window().child(items)).with_priority(1).into_any_element())
	}
}

fn list_item(id: SharedString, label: String, active: bool) -> gpui_component::button::Button {
	chip(id, label, active).w_full().justify_start()
}

fn menu_item(id: &'static str, label: &'static str, enabled: bool) -> gpui_component::button::Button {
	use gpui_component::Disableable as _;
	chip(id, label, false).w_full().justify_start().disabled(!enabled)
}

impl Render for Workspace {
	fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		let title = self.device().map(|device| device.snapshot.info.name.clone()).unwrap_or_else(|| "PixelDeck".to_owned());
		let error = self.error.clone();
		let inspector = self.render_inspector(window, cx);
		div()
			.id("workspace")
			.tab_group()
			.on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
				if event.keystroke.key == "escape" {
					if this.panel.is_some() {
						this.close_panel(cx);
					} else {
						this.menu = None;
						cx.notify();
					}
					cx.stop_propagation();
				}
			}))
			.size_full()
			.flex()
			.flex_col()
			.bg(rgb(colour::app()))
			.text_color(rgb(colour::text()))
			.child(
				div()
					.h(px(48.0))
					.px_4()
					.flex()
					.items_center()
					.justify_between()
					.border_b_1()
					.border_color(rgb(colour::border()))
					.child(div().font_weight(FontWeight::SEMIBOLD).child(title))
					.child(
						div()
							.flex()
							.items_center()
							.gap_2()
							.when(self.undo.is_some(), |this| {
								this.child(chip("undo-slot", "Restore previous action", false).on_click(cx.listener(|this, _, _, cx| this.undo_slot(cx))))
							})
							.child(div().text_xs().text_color(rgb(colour::muted())).child(format!("Brightness {}%", self.settings.brightness)))
							.when(self.device().is_some(), |this| {
								this.child(chip("toolbar-profiles", "Profiles", false).on_click(cx.listener(|this, _, window, cx| this.open_panel(PanelRequest::Profiles, window, cx))))
									.child(chip("toolbar-startup", "Startup image", false).on_click(cx.listener(|this, _, window, cx| this.open_panel(PanelRequest::Startup, window, cx))))
							})
							.child(chip("toolbar-settings", "Settings", false).on_click(cx.listener(|this, _, window, cx| this.open_panel(PanelRequest::Settings, window, cx)))),
					),
			)
			.when_some(error, |this, message| {
				this.child(
					div()
						.id("error-banner")
						.px_4()
						.py_2()
						.flex()
						.justify_between()
						.bg(Hsla::from(rgb(colour::DANGER)).opacity(0.2))
						.text_sm()
						.child(message)
						.child(div().cursor_pointer().child("Dismiss"))
						.on_click(cx.listener(|this, _, _, cx| {
							this.error = None;
							cx.notify();
						})),
				)
			})
			.child(
				div()
					.flex_1()
					.flex()
					.min_h_0()
					.child(div().flex_1().flex().flex_col().items_center().justify_center().gap_6().child(self.render_device(cx)))
					.child(
						div()
							.id("sidebar")
							.w(px(SIDEBAR_WIDTH))
							.h_full()
							.overflow_y_scroll()
							.flex()
							.flex_col()
							.gap_6()
							.p_4()
							.bg(rgb(colour::panel()))
							.border_l_1()
							.border_color(rgb(colour::border()))
							.child(self.render_selectors(cx))
							.child(
								div()
									.flex()
									.gap_2()
									.child(chip("sidebar-actions", "Actions", !self.editing).on_click(cx.listener(|this, _, _, cx| {
										this.editing = false;
										cx.notify();
									})))
									.child(chip("sidebar-edit", "Edit selected", self.editing).on_click(cx.listener(|this, _, _, cx| {
										this.editing = true;
										cx.notify();
									}))),
							)
							.when(!self.editing, |this| this.child(self.render_library(window, cx)))
							.when(self.editing, |this| this.children(inspector))
							.when(self.editing && self.inspected().is_none(), |this| {
								this.child(
									div()
										.text_sm()
										.text_color(rgb(colour::muted()))
										.child("Select a configured button or touch zone to edit it. To add an action, open Actions."),
								)
							}),
					),
			)
			.children(self.render_menu(cx))
			.when_some(
				self.panel.as_ref().map(|panel| match panel {
					Panel::Settings(panel) => panel.clone().into_any_element(),
					Panel::Profiles(panel) => panel.clone().into_any_element(),
					Panel::Startup(editor) => editor.clone().into_any_element(),
				}),
				|this, panel| {
					this.child(
						div()
							.id("panel-backdrop")
							.absolute()
							.inset_0()
							.flex()
							.items_center()
							.justify_center()
							.bg(Hsla::from(rgb(0x000000)).opacity(0.5))
							.child(panel),
					)
				},
			)
	}
}

/// Smallest window that fits the device row/strip plus the sidebar: `max(columns, encoders) * 132 + 392`.
pub fn minimum_width(columns: u8, encoders: u8) -> f32 {
	f32::from(columns.max(encoders)) * 132.0 + 392.0
}

#[cfg(test)]
mod tests {
	use super::*;
	use gpui::TestAppContext;

	#[gpui::test]
	fn workspace_checks_drops_moves_and_context_menu(cx: &mut TestAppContext) {
		let directory = tempfile::tempdir().unwrap();
		let (core, _) = crate::core::tests::fixture(crate::store::Store::new(directory.path()));
		let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
		let workspace = cx.new(|_| Workspace::new(core, runtime.handle().clone()));
		workspace.update(cx, |workspace, cx| {
			workspace.drop_action(ActionKind::RunCommand, Controller::Encoder, 0, cx);
			assert_eq!(workspace.selected_slot, Some((Controller::Encoder, 0)));
			assert!(workspace.editing);
			workspace.selected_slot = None;
			workspace.drop_action(ActionKind::SystemMonitor, Controller::Keypad, 0, cx);
			assert!(workspace.error.as_ref().unwrap().contains("cannot be placed"));
			assert_eq!(workspace.selected_slot, None);
			workspace.drop_slot(
				DragSlot {
					controller: Controller::Keypad,
					position: 1,
				},
				Controller::Encoder,
				0,
				cx,
			);
			assert!(workspace.error.as_ref().unwrap().contains("same type"));
			workspace.drop_slot(
				DragSlot {
					controller: Controller::Keypad,
					position: 1,
				},
				Controller::Keypad,
				0,
				cx,
			);
			assert_eq!(workspace.selected_slot, Some((Controller::Keypad, 0)));
			assert!(workspace.render_menu(cx).is_none());
			let info = crate::core::tests::device();
			let profile = crate::model::Profile::for_device(&info);
			workspace.selected_device = Some(info.id.clone());
			workspace.devices.push(DeviceView {
				snapshot: Snapshot {
					info,
					profile_id: "Default".into(),
					profiles: vec!["Default".into()],
					profile,
					keys: vec![],
					sliders: vec![],
				},
				keys: vec![],
				sliders: vec![],
			});
			workspace.menu = Some(ContextMenu {
				position: gpui::point(px(10000.0), px(10000.0)),
				controller: Controller::Keypad,
				slot: 0,
			});
			assert!(workspace.render_menu(cx).is_some(), "menu must build at the click position and delegate clamping to anchored");
		});
		assert_eq!(minimum_width(5, 4), 1052.0);
		assert_eq!(minimum_width(3, 4), 920.0);
	}
}
