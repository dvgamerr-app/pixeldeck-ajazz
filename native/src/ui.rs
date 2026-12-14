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
use gpui_component::Disableable as _;
use image::RgbaImage;

const KEY_SIZE: f32 = 80.0;
const KEY_GAP: f32 = 12.0;
const ZONE_WIDTH: f32 = 112.0;
const ZONE_HEIGHT: f32 = 70.0;
const KNOB_SIZE: f32 = 40.0;
pub const SIDEBAR_WIDTH: f32 = 336.0;

/// The palette. Surfaces follow the dark-theme setting; accent and danger are shared.
pub mod colour {
	use std::sync::atomic::{AtomicBool, Ordering};

	static DARK: AtomicBool = AtomicBool::new(true);

	pub fn set_dark(dark: bool, cx: &mut gpui::App) {
		DARK.store(dark, Ordering::Relaxed);
		gpui_component::Theme::change(if dark { gpui_component::ThemeMode::Dark } else { gpui_component::ThemeMode::Light }, None, cx);
		let theme = gpui_component::Theme::global_mut(cx);
		theme.font_family = "Segoe UI".into();
		theme.background = gpui::rgb(app()).into();
		theme.foreground = gpui::rgb(text()).into();
		theme.border = gpui::rgb(border()).into();
		theme.input = gpui::rgb(pick(0x7b7b87, 0x898995)).into();
		theme.muted = gpui::rgb(raised()).into();
		theme.muted_foreground = gpui::rgb(muted()).into();
		theme.primary = gpui::rgb(ACCENT).into();
		theme.primary_hover = gpui::rgb(pick(0x97b4f4, 0x8daef1)).into();
		theme.primary_active = gpui::rgb(0x6488cf).into();
		theme.primary_foreground = gpui::rgb(0x151c2d).into();
		theme.ring = gpui::rgb(accent_text()).into();
		theme.caret = gpui::rgb(accent_text()).into();
		theme.accent = gpui::rgb(raised()).into();
		theme.accent_foreground = gpui::rgb(text()).into();
		theme.secondary = gpui::rgb(panel()).into();
		theme.secondary_hover = gpui::rgb(raised()).into();
		theme.secondary_foreground = gpui::rgb(text()).into();
	}

	fn pick(dark: u32, light: u32) -> u32 {
		if DARK.load(Ordering::Relaxed) {
			dark
		} else {
			light
		}
	}

	pub fn app() -> u32 {
		pick(0x171719, 0xededee)
	}
	pub fn panel() -> u32 {
		pick(0x202023, 0xf8f8f9)
	}
	pub fn raised() -> u32 {
		pick(0x2b2b30, 0xe2e2e6)
	}
	pub fn border() -> u32 {
		pick(0x3b3b42, 0xc9c9d0)
	}
	pub fn text() -> u32 {
		pick(0xe8e8ec, 0x232329)
	}
	pub fn muted() -> u32 {
		pick(0xa6a6b0, 0x5c5c68)
	}
	pub fn accent_text() -> u32 {
		pick(0xa8bfff, 0x335bb0)
	}
	pub const ACCENT: u32 = 0x779bea;
	pub fn danger() -> u32 {
		pick(0xff8888, 0xb02232)
	}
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
		div().px_3().py_2().rounded_lg().bg(rgb(colour::ACCENT)).text_color(rgb(0x151c2d)).text_sm().child(self.0.clone())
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

#[derive(Debug, Default, PartialEq)]
enum Assignment {
	#[default]
	Browse,
	PickSlot(ActionKind),
	PickReplacement,
	Confirm {
		controller: Controller,
		position: u8,
		action: ActionKind,
		paste: bool,
	},
}

fn slot_name(controller: Controller, position: u8) -> String {
	let name = match controller {
		Controller::Keypad => "Key",
		Controller::Encoder => "Dial",
	};
	format!("{name} {}", u16::from(position) + 1)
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
	refresh_inspector: bool,
	panel: Option<Panel>,
	panel_focus: Option<gpui::FocusHandle>,
	/// The action copied with the context menu.
	clipboard: Option<ActionInstance>,
	/// Discord connection details (global settings of the Discord actions).
	discord_settings: serde_json::Value,
	applications: Vec<String>,
	application_profiles: ApplicationProfiles,
	search: Option<Entity<InputState>>,
	search_subscription: Option<gpui::Subscription>,
	undo: Option<UndoSlot>,
	assignment: Assignment,
	results_scroll: gpui::ScrollHandle,
	inspector_scroll: gpui::ScrollHandle,
	scanning: bool,
	scan_finished: bool,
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
			refresh_inspector: false,
			panel: None,
			panel_focus: None,
			clipboard: None,
			discord_settings: serde_json::Value::Null,
			applications: Vec::new(),
			application_profiles: ApplicationProfiles::new(),
			search: None,
			search_subscription: None,
			undo: None,
			assignment: Assignment::Browse,
			results_scroll: gpui::ScrollHandle::new(),
			inspector_scroll: gpui::ScrollHandle::new(),
			scanning: false,
			scan_finished: false,
		}
	}

	/// Close the open panel. Leaving the startup editor after writing resumes profile rendering.
	pub fn close_panel(&mut self, cx: &mut Context<Self>) {
		if let Some(Panel::Startup(editor)) = &self.panel
			&& !editor.update(cx, |editor, cx| editor.request_close(cx))
		{
			return;
		}
		self.finish_close_panel(cx);
	}

	pub fn finish_close_panel(&mut self, cx: &mut Context<Self>) {
		if let Some(Panel::Startup(editor)) = &self.panel {
			let editor = editor.read(cx);
			if editor.written() {
				let (core, device) = (self.core.clone(), editor.device_id().to_owned());
				self.runtime.spawn(async move { core.resume_rendering(&device).await });
			}
		}
		self.panel = None;
		self.panel_focus = None;
		cx.notify();
	}

	fn open_panel(&mut self, request: PanelRequest, window: &mut Window, cx: &mut Context<Self>) {
		if self.panel.is_some() {
			return;
		}
		self.menu = None;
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
				let project = match self.core.store().startup_project(&info.id) {
					Ok(project) => project,
					Err(error) => {
						self.error = Some(format!("Could not open the startup image project: {error:#}"));
						cx.notify();
						return;
					}
				};
				Some(Panel::Startup(cx.new(|cx| StartupEditor::new(info, project, core, runtime, workspace, window, cx))))
			}
		};
		let focus = cx.focus_handle();
		window.focus(&focus);
		self.panel_focus = Some(focus);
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
					if panel.read(cx).switching_to.as_ref() == Some(&current) {
						self.panel = None;
						return;
					}
					let (applications, mapping) = (self.applications.clone(), self.application_profiles.clone());
					panel.update(cx, |panel, cx| panel.sync(current, profiles, applications, mapping, cx));
				}
				_ => self.panel = None,
			},
			Some(Panel::Startup(editor)) => {
				let connected = self.devices.iter().any(|d| d.snapshot.info.id == editor.read(cx).device_id());
				if !connected && !editor.read(cx).has_work() {
					self.finish_close_panel(cx);
				} else {
					editor.update(cx, |e, cx| e.set_connected(connected, cx));
				}
			}
			Some(Panel::Settings(_)) | None => {}
		}
	}

	pub fn apply(&mut self, event: UiEvent, cx: &mut Context<Self>) {
		match event {
			UiEvent::Device(snapshot) => {
				self.scan_finished = false;
				let previous = self.device();
				if self.selected_device.as_deref() == Some(&snapshot.info.id) && previous.is_some_and(|view| view.snapshot.profile_id != snapshot.profile_id) {
					self.clear_selection();
				}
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
					self.selected_device = Some(id.clone());
				}
				if self.refresh_inspector && self.selected_device.as_ref() == Some(&id) {
					self.inspector = None;
					self.refresh_inspector = false;
				} else {
					self.sync_inspector(cx);
				}
				self.sync_panel(cx);
			}
			UiEvent::DeviceRemoved(id) => {
				self.devices.retain(|device| device.snapshot.info.id != id);
				if self.selected_device.as_deref() == Some(&id) {
					self.selected_device = self.devices.first().map(|device| device.snapshot.info.id.clone());
					self.clear_selection();
				}
				self.sync_panel(cx);
			}
			UiEvent::Settings(settings) => {
				colour::set_dark(settings.darktheme, cx);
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
			UiEvent::Error(message) => {
				if let Some(Panel::Profiles(panel)) = &self.panel {
					panel.update(cx, |p, _| p.switching_to = None);
				}
				self.error = Some(message);
			}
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
		self.assign(kind, controller, position, false, cx);
	}

	fn assign(&mut self, kind: ActionKind, controller: Controller, position: u8, paste: bool, cx: &mut Context<Self>) {
		if !kind.controllers().contains(&controller) {
			self.error = Some(format!("{} cannot be placed on {}. Choose a compatible slot.", kind.name(), slot_name(controller, position)));
			cx.notify();
			return;
		}
		self.set_target(controller, position);
		if self.current_action().is_some() {
			self.assignment = Assignment::Confirm {
				controller,
				position,
				action: kind,
				paste,
			};
		} else {
			self.commit_assignment(kind, controller, position, paste);
		}
		cx.notify();
	}

	fn commit_assignment(&mut self, kind: ActionKind, controller: Controller, position: u8, paste: bool) {
		self.remember_slot(controller, position);
		self.assignment = Assignment::Browse;
		self.refresh_inspector = true;
		if kind.has_children() {
			self.search = None;
			self.results_scroll.set_offset(gpui::point(px(0.), px(0.)));
		}
		if paste {
			if let Some(instance) = self.clipboard.clone() {
				self.command(move |core, device| async move { core.paste_instance(&device, controller, position, instance).await });
			}
		} else {
			self.command(move |core, device| async move { core.create_instance(&device, controller, position, kind).await });
		}
	}

	fn current_action(&self) -> Option<&ActionInstance> {
		let (controller, position) = self.selected_slot?;
		self.device()?.snapshot.profile.slots(controller).get(usize::from(position))?.as_ref()
	}

	fn clear_selection(&mut self) {
		self.selected_slot = None;
		self.selected_child = None;
		self.inspector = None;
		self.refresh_inspector = false;
		self.menu = None;
		self.assignment = Assignment::Browse;
	}

	fn change_filter(&mut self, controller: Controller) {
		if self.filter != controller {
			self.clear_selection();
			self.filter = controller;
			self.results_scroll.set_offset(gpui::point(px(0.), px(0.)));
		}
	}

	fn set_target(&mut self, controller: Controller, position: u8) {
		self.change_filter(controller);
		if self.selected_slot != Some((controller, position)) {
			self.refresh_inspector = false;
		}
		self.selected_slot = Some((controller, position));
		self.selected_child = None;
		self.menu = None;
		self.assignment = Assignment::Browse;
	}

	fn select_slot(&mut self, controller: Controller, position: u8, cx: &mut Context<Self>) {
		if let Assignment::PickSlot(kind) = self.assignment {
			if kind.controllers().contains(&controller) {
				self.drop_action(kind, controller, position, cx);
			}
			return;
		}
		self.set_target(controller, position);
		cx.notify();
	}

	fn child_target(&self) -> Option<(u8, ActionKind)> {
		let (controller, position) = self.selected_slot?;
		let kind = self.current_action()?.kind;
		(controller == Controller::Keypad && kind.has_children() && self.assignment == Assignment::Browse).then_some((position, kind))
	}

	fn choose_library_action(&mut self, kind: ActionKind, cx: &mut Context<Self>) {
		if self.device().is_none() {
			return;
		}
		if let Some((position, _)) = self.child_target() {
			self.append_step(position, kind, cx);
		} else if let Some((controller, position)) = self.selected_slot {
			self.drop_action(kind, controller, position, cx);
		} else {
			self.assignment = Assignment::PickSlot(kind);
		}
		cx.notify();
	}

	pub fn append_step(&mut self, position: u8, kind: ActionKind, cx: &mut Context<Self>) {
		if self.child_target().is_none_or(|(key, _)| key != position) || !kind.supported_in_multi_actions() {
			return;
		}
		self.remember_slot(Controller::Keypad, position);
		self.selected_child = None;
		if let Some(inspector) = &self.inspector
			&& inspector.read(cx).appearance_open()
		{
			inspector.update(cx, |i, cx| i.toggle_appearance(cx));
		}
		self.command(move |core, device| async move { core.add_child(&device, position, kind).await });
		self.inspector_scroll.scroll_to_bottom();
		cx.notify();
	}

	pub fn move_step(&mut self, from: usize, to: usize, cx: &mut Context<Self>) {
		let Some((position, _)) = self.child_target() else { return };
		self.remember_slot(Controller::Keypad, position);
		self.command(move |core, device| async move { core.move_child(&device, position, from, to).await });
		cx.notify();
	}

	pub fn remove_step(&mut self, index: usize, cx: &mut Context<Self>) {
		let Some((position, _)) = self.child_target() else { return };
		self.remember_slot(Controller::Keypad, position);
		self.selected_child = None;
		self.command(move |core, device| async move { core.remove_child(&device, position, index).await });
		cx.notify();
	}

	fn remove_selected(&mut self, cx: &mut Context<Self>) {
		if let Some((_, _, index)) = self.selected_child {
			self.remove_step(usize::from(index) - 1, cx);
		} else if let Some((controller, position)) = self.selected_slot {
			self.remember_slot(controller, position);
			self.clear_selection();
			self.command(move |core, device| async move { core.remove_instance(&device, controller, position).await });
			cx.notify();
		}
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
		if let Some(undo) = &self.undo
			&& !self.device().is_some_and(|device| device.snapshot.info.id == undo.device && device.snapshot.profile_id == undo.profile)
		{
			self.error = Some(format!("Select the original device and profile '{}' to restore this action.", undo.profile));
			cx.notify();
			return;
		}
		if let Some(undo) = self.undo.take() {
			self.clear_selection();
			self.selected_slot = Some((undo.controller, undo.position));
			self.filter = undo.controller;
			self.refresh_inspector = true;
			self.error = None;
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
		self.undo = None;
		self.set_target(controller, position);
		self.refresh_inspector = true;
		self.command(move |core, device| async move { core.move_instance(&device, controller, from.position, position).await });
	}

	fn render_slot(&self, controller: Controller, position: u8, image: Arc<RenderImage>, configured: bool, (width, height): (f32, f32), cx: &mut Context<Self>) -> AnyElement {
		let selected = self.selected_slot == Some((controller, position));
		let id = SharedString::from(format!("{controller:?}-{position}"));
		let slot = div()
			.debug_selector(|| format!("{controller:?}-{position}"))
			.id(id)
			.tab_index(0)
			.focus(|style| style.border_color(rgb(colour::ACCENT)))
			.w(px(width))
			.h(px(height))
			.flex_shrink_0()
			.relative()
			.overflow_hidden()
			.border_2()
			.border_color(rgb(if selected {
				colour::ACCENT
			} else if controller == Controller::Encoder {
				0
			} else {
				colour::border()
			}))
			.when(matches!(self.assignment, Assignment::PickSlot(kind) if kind.controllers().contains(&controller)), |this| {
				this.border_color(rgb(colour::ACCENT))
			})
			.hover(|style| style.border_color(rgb(colour::ACCENT)))
			.bg(rgb(0x000000))
			.when(controller == Controller::Keypad, |this| this.rounded_lg())
			.child(img(ImageSource::from(image)).size_full())
			.when(!configured, |this| {
				this.child(div().absolute().inset_0().flex().items_center().justify_center().text_lg().text_color(rgb(colour::muted())).child("+"))
			})
			.drag_over::<DragAction>(|style, _, _, _| style.border_color(rgb(colour::ACCENT)))
			.drag_over::<DragSlot>(|style, _, _, _| style.border_color(rgb(colour::ACCENT)))
			.on_drop(cx.listener(move |this, payload: &DragAction, _, cx| this.drop_action(payload.0, controller, position, cx)))
			.on_drop(cx.listener(move |this, payload: &DragSlot, _, cx| this.drop_slot(*payload, controller, position, cx)))
			.on_click(cx.listener(move |this, _, _, cx| this.select_slot(controller, position, cx)))
			.on_key_down(cx.listener(move |this, event: &gpui::KeyDownEvent, _, cx| {
				if matches!(event.keystroke.key.as_str(), "enter" | "space") {
					this.select_slot(controller, position, cx);
					cx.stop_propagation();
					cx.notify();
				}
			}))
			.on_mouse_down(
				MouseButton::Right,
				cx.listener(move |this, event: &MouseDownEvent, _, cx| {
					this.set_target(controller, position);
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
				.gap_3()
				.child(
					div()
						.text_lg()
						.font_weight(FontWeight::SEMIBOLD)
						.child(if self.settings.disabledevices { "Devices are paused" } else { "No device connected" }),
				)
				.child(div().text_color(rgb(colour::muted())).child(if self.settings.disabledevices {
					"Enable devices to reconnect and use your profiles."
				} else if self.scan_finished {
					"Check the USB connection, then try again."
				} else {
					"Connect your device over USB, then choose Find devices."
				}))
				.child(
					chip(
						"find-devices",
						if self.scanning {
							"Searching…"
						} else if self.settings.disabledevices {
							"Enable devices"
						} else {
							"Find devices"
						},
						true,
					)
					.disabled(self.scanning)
					.on_click(cx.listener(|this, _, _, cx| {
						let core = this.core.clone();
						let mut settings = this.settings.clone();
						let job = this.runtime.spawn(async move {
							if settings.disabledevices {
								settings.disabledevices = false;
								core.save_settings(settings).await;
							} else {
								core.rescan_devices().await;
							}
						});
						this.scanning = true;
						this.scan_finished = false;
						cx.spawn(async move |this, cx| {
							let result = job.await;
							let _ = this.update(cx, |this, cx| {
								this.scanning = false;
								this.scan_finished = this.device().is_none();
								if let Err(error) = result {
									this.error = Some(format!("Device search failed: {error}"));
								}
								cx.notify();
							});
						})
						.detach();
						cx.notify();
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
		let knobs = (0..info.encoders).map(|position| {
			let selected = self.selected_slot == Some((Controller::Encoder, position));
			div().w(px(ZONE_WIDTH)).flex().justify_center().child(
				div()
					.id(("dial", usize::from(position)))
					.debug_selector(move || format!("dial-{position}"))
					.cursor_pointer()
					.hover(|style| style.border_color(rgb(colour::ACCENT)))
					.on_click(cx.listener(move |this, _, _, cx| this.select_slot(Controller::Encoder, position, cx)))
					.size(px(KNOB_SIZE))
					.rounded_full()
					.bg(rgb(colour::raised()))
					.border_2()
					.border_color(rgb(if selected { colour::ACCENT } else { colour::border() }))
					.flex()
					.justify_center()
					.pt_1()
					.shadow_md()
					.child(div().w(px(3.0)).h(px(10.0)).rounded_full().bg(rgb(colour::ACCENT))),
			)
		});
		div()
			.debug_selector(|| "device-shell".into())
			.flex()
			.flex_col()
			.items_center()
			.gap(px(KEY_GAP))
			.flex_shrink_0()
			.p_4()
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

	fn render_assignment_prompt(&self, cx: &mut Context<Self>) -> AnyElement {
		let prompt = match self.assignment {
			Assignment::Browse => return div().into_any_element(),
			Assignment::PickSlot(kind) => {
				let targets = match kind.controllers() {
					[Controller::Keypad] => "a key",
					[Controller::Encoder] => "a dial",
					_ => "a key or dial",
				};
				format!("Select {targets} for {}", kind.name())
			}
			Assignment::PickReplacement => "Choose a new action from the library.".into(),
			Assignment::Confirm { controller, position, action, paste } => {
				let current = self.current_action().map_or("the action", |instance| instance.kind.name());
				let name = slot_name(controller, position);
				let source = if paste { "copied " } else { "" };
				format!("Replace {current} on {name} with {source}{}? The existing settings and steps will be removed.", action.name())
			}
		};
		div()
			.flex()
			.gap_3()
			.items_center()
			.px_4()
			.py_3()
			.bg(rgb(colour::raised()))
			.text_sm()
			.child(div().flex_1().min_w_0().child(prompt))
			.when(matches!(self.assignment, Assignment::Confirm { .. }), |row| {
				row.child(chip("confirm-replace", "Replace", true).on_click(cx.listener(|this, _, _, cx| {
					if let Assignment::Confirm { controller, position, action, paste } = this.assignment {
						this.commit_assignment(action, controller, position, paste);
						cx.notify();
					}
				})))
			})
			.child(chip("cancel-assignment", "Cancel", false).on_click(cx.listener(|this, _, _, cx| {
				this.assignment = Assignment::Browse;
				cx.notify();
			})))
			.into_any_element()
	}

	fn render_details(&self, inspector: Option<AnyElement>, cx: &mut Context<Self>) -> AnyElement {
		if self.assignment != Assignment::Browse {
			return self.render_assignment_prompt(cx);
		}
		let Some((controller, position)) = self.selected_slot else {
			return div()
				.text_sm()
				.text_color(rgb(colour::muted()))
				.text_center()
				.py_3()
				.child("Select a key or dial to edit it, or drag an action onto the device.")
				.into_any_element();
		};
		let slot = slot_name(controller, position);
		let parent = self.current_action();
		let step = self.selected_child.map(|(_, _, index)| index);
		let editor = self.inspector.as_ref().map(|i| i.read(cx));
		let title = match (parent, step) {
			(_, Some(index)) => format!("{slot}  /  Step {index}  /  {}", editor.map_or("", |i| i.target().kind.name())),
			(Some(instance), None) => format!("{slot}  /  {}", instance.kind.name()),
			(None, _) => format!("{slot} is empty"),
		};
		div()
			.flex()
			.flex_col()
			.min_h_0()
			.when(parent.is_some(), |panel| panel.flex_1())
			.when(parent.is_none(), |panel| panel.pb_4())
			.bg(rgb(colour::panel()))
			.border_t_1()
			.border_color(rgb(colour::border()))
			.child(
				div()
					.flex()
					.items_center()
					.gap_2()
					.px_4()
					.min_h(px(46.))
					.py_1()
					.flex_shrink_0()
					.child(div().flex_1().min_w_0().text_sm().font_weight(FontWeight::SEMIBOLD).child(title))
					.when(editor.is_some_and(|i| i.target().kind != ActionKind::Toggle), |row| {
						let open = editor.is_some_and(Inspector::appearance_open);
						row.child(
							chip("appearance-toggle", if open { "Action settings" } else { "Appearance" }, open).on_click(cx.listener(|this, _, _, cx| {
								if let Some(i) = &this.inspector {
									i.update(cx, |i, cx| i.toggle_appearance(cx));
								}
								this.inspector_scroll.set_offset(gpui::point(px(0.), px(0.)));
								cx.notify();
							})),
						)
					})
					.when(step.is_some(), |row| {
						row.child(chip("back-to-steps", "Back to steps", false).on_click(cx.listener(|this, _, _, cx| this.select_child(None, cx))))
					})
					.when(parent.is_some_and(|a| a.kind.has_children()) && step.is_none(), |row| {
						row.child(chip("replace-selected", "Replace…", false).on_click(cx.listener(|this, _, _, cx| {
							this.assignment = Assignment::PickReplacement;
							this.search = None;
							this.results_scroll.set_offset(gpui::point(px(0.), px(0.)));
							cx.notify();
						})))
					})
					.when(parent.is_some(), |row| {
						row.child(
							chip("remove-selected", if step.is_some() { "Remove step" } else { "Remove action" }, false)
								.text_color(rgb(colour::danger()))
								.on_click(cx.listener(|this, _, _, cx| this.remove_selected(cx))),
						)
					})
					.child(chip("done-editing", "Done", false).on_click(cx.listener(|this, _, _, cx| {
						this.clear_selection();
						cx.notify();
					}))),
			)
			.when(parent.is_none(), |panel| {
				panel.child(div().px_4().text_sm().text_color(rgb(colour::muted())).child("Click an action in the library to assign it here."))
			})
			.when_some(inspector, |panel, inspector| {
				panel.child(
					div()
						.id("selection-settings")
						.debug_selector(|| "selection-settings".into())
						.flex_1()
						.min_h_0()
						.overflow_y_scroll()
						.track_scroll(&self.inspector_scroll)
						.px_4()
						.pb_4()
						.child(inspector),
				)
			})
			.into_any_element()
	}

	fn render_library(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		if self.search.is_none() {
			let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search actions…").clean_on_escape());
			self.search_subscription = Some(cx.subscribe(&search, |this, _, event: &gpui_component::input::InputEvent, cx| {
				if matches!(event, gpui_component::input::InputEvent::Change) {
					this.results_scroll.set_offset(gpui::point(px(0.), px(0.)));
					cx.notify();
				}
			}));
			self.search = Some(search);
		}
		let search = self.search.as_ref().expect("search is initialized");
		let query = search.read(cx).value().trim().to_lowercase();
		let tab = |label: &'static str, controller: Controller, cx: &mut Context<Self>| {
			let active = self.filter == controller;
			chip(label, label, active).flex_1().on_click(cx.listener(move |this, _, _, cx| {
				this.change_filter(controller);
				cx.notify();
			}))
		};
		// Keys/Dials is a real filter on the action's controllers.
		let filter = self.filter;
		let child_target = self.child_target();
		let groups = [
			("OpenDeck", "opendeck."),
			("Starter Pack", "com.amansprojects.starterpack."),
			("Widgets", "com.dvgamerr.widgets."),
			("Discord", "me.amankhanna.oadiscord."),
		];
		let sections: Vec<_> = groups
			.into_iter()
			.filter_map(|(title, prefix)| {
				let kinds: Vec<ActionKind> = ActionKind::ALL
					.into_iter()
					.filter(|kind| kind.uuid().starts_with(prefix) && kind.controllers().contains(&filter))
					.filter(|kind| child_target.is_none() || kind.supported_in_multi_actions())
					.filter(|kind| query.is_empty() || kind.name().to_lowercase().contains(&query) || kind.tooltip().to_lowercase().contains(&query))
					.collect();
				(!kinds.is_empty()).then_some((title, kinds))
			})
			.collect();
		let heading = match (self.selected_slot, child_target) {
			(_, Some((pos, _))) => format!("Add a step to Key {}", pos + 1),
			(Some((controller, pos)), _) if self.current_action().is_none() => format!("Assign to {}", slot_name(controller, pos)),
			(Some((controller, pos)), _) => format!("Replace action on {}", slot_name(controller, pos)),
			_ => "Actions".into(),
		};
		let results = div()
			.id("action-library-scroll")
			.debug_selector(|| "action-library".into())
			.flex_1()
			.min_h_0()
			.overflow_y_scroll()
			.track_scroll(&self.results_scroll)
			.when(sections.is_empty(), |this| {
				this.child(div().py_3().text_sm().text_color(rgb(colour::muted())).child("No matching actions."))
			})
			.children(sections.into_iter().flat_map(|(title, kinds)| {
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
			}));
		div()
			.flex()
			.flex_col()
			.flex_1()
			.min_h_0()
			.gap_2()
			.child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child(heading))
			.child(div().flex().gap_1().child(tab("Keys", Controller::Keypad, cx)).child(tab("Dials", Controller::Encoder, cx)))
			.child(
				div()
					.flex()
					.items_center()
					.gap_1()
					.child(div().flex_1().min_w_0().child(Input::new(search)))
					.when(!search.read(cx).value().is_empty(), |row| {
						row.child(chip("clear-search", "Clear", false).on_click(cx.listener(|this, _, window, cx| {
							if let Some(input) = &this.search {
								input.update(cx, |state, cx| {
									state.set_value("", window, cx);
									state.focus(window, cx);
								});
							}
						})))
					}),
			)
			.child(results)
	}
}

/// A draggable action in the library.
fn library_item(kind: ActionKind, cx: &mut Context<Workspace>) -> AnyElement {
	let bytes = kind.spec().icon;
	let format = if bytes.starts_with(b"\x89PNG") { gpui::ImageFormat::Png } else { gpui::ImageFormat::Svg };
	let icon = Arc::new(gpui::Image::from_bytes(format, bytes.to_vec()));
	div()
		.debug_selector(|| kind.name().to_owned())
		.id(SharedString::from(kind.name()))
		.tab_index(0)
		.focus(|style| style.border_1().border_color(rgb(colour::ACCENT)))
		.flex()
		.items_center()
		.gap_3()
		.px_3()
		.py_2()
		.rounded_sm()
		.border_1()
		.border_color(gpui::transparent_black())
		.hover(|style| style.bg(rgb(colour::raised())))
		.cursor_pointer()
		.child(div().size(px(32.0)).flex_shrink_0().flex().items_center().justify_center().p_1().child(img(icon).size(px(24.0))))
		.child(
			div()
				.flex_1()
				.min_w_0()
				.flex()
				.flex_col()
				.gap_1()
				.child(div().text_sm().font_weight(FontWeight::MEDIUM).child(kind.name()))
				.child(div().text_xs().text_color(rgb(colour::muted())).child(kind.tooltip())),
		)
		.on_drag(DragAction(kind), move |_, _, _, cx| cx.new(|_| DragPreview(kind.name().into())))
		.on_key_down(cx.listener(move |this, event: &gpui::KeyDownEvent, _, cx| {
			if matches!(event.keystroke.key.as_str(), "enter" | "space") {
				this.choose_library_action(kind, cx);
				cx.stop_propagation();
			}
		}))
		.on_click(cx.listener(move |this, _, _, cx| {
			this.choose_library_action(kind, cx);
		}))
		.into_any_element()
}

impl Workspace {
	fn render_selectors(&self, cx: &mut Context<Self>) -> impl IntoElement {
		let devices = self.devices.iter().map(|device| {
			let id = device.snapshot.info.id.clone();
			let active = self.selected_device.as_deref() == Some(&id);
			list_item(SharedString::from(format!("device-{id}")), device.snapshot.info.name.clone(), active).on_click(cx.listener(move |this, _, _, cx| {
				if active {
					return;
				}
				this.selected_device = Some(id.clone());
				this.clear_selection();
				cx.notify();
			}))
		});
		let profiles = self.device().map(|device| device.snapshot.profiles.clone()).unwrap_or_default();
		let current = self.device().map(|device| device.snapshot.profile_id.clone());
		let profiles = profiles.into_iter().map(|profile| {
			let active = current.as_deref() == Some(&profile);
			let target = profile.clone();
			list_item(SharedString::from(format!("profile-{profile}")), profile, active).on_click(cx.listener(move |this, _, _, cx| {
				if active {
					return;
				}
				let target = target.clone();
				this.clear_selection();
				this.command(move |core, device| async move { core.select_profile(&device, &target).await });
				cx.notify();
			}))
		});
		div()
			.flex()
			.flex_col()
			.gap_2()
			.flex_shrink_0()
			.pb_3()
			.border_b_1()
			.border_color(rgb(colour::border()))
			.when(self.devices.len() > 1, |section| {
				section
					.child(div().text_xs().text_color(rgb(colour::muted())).child("Device"))
					.child(div().id("devices").max_h(px(72.)).overflow_y_scroll().children(devices))
			})
			.child(
				div()
					.flex()
					.items_center()
					.justify_between()
					.child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child("Profile"))
					.child(chip("manage-profiles", "Manage…", false).on_click(cx.listener(|this, _, window, cx| this.open_panel(PanelRequest::Profiles, window, cx)))),
			)
			.child(div().id("profiles").max_h(px(92.)).overflow_y_scroll().children(profiles))
	}

	/// Edit a child of the selected Multi/Toggle slot (`Some(n + 1)`), or the slot itself (`None`).
	pub fn select_child(&mut self, index: Option<u16>, cx: &mut Context<Self>) {
		self.assignment = Assignment::Browse;
		self.selected_child = match (
			index.filter(|index| *index > 0 && self.current_action().is_some_and(|a| usize::from(*index) <= a.children.len())),
			self.selected_slot,
		) {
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
			self.inspector_scroll.set_offset(gpui::point(px(0.), px(0.)));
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
					this.assign(instance.kind, controller, position, true, cx);
				}
				cx.notify();
			})))
			.child(menu_item("menu-delete", "Delete", configured).on_click(cx.listener(move |this, _, _, cx| {
				this.menu = None;
				if !configured {
					cx.notify();
					return;
				}
				this.remove_selected(cx);
			})));
		// `anchored` keeps the menu inside the window, like the clamped menu in the original.
		Some(deferred(anchored().position(menu.position).snap_to_window().child(items)).with_priority(1).into_any_element())
	}
}

fn list_item(id: SharedString, label: String, active: bool) -> gpui_component::button::Button {
	chip(id, label, active).w_full().justify_start()
}

fn menu_item(id: &'static str, label: &'static str, enabled: bool) -> gpui_component::button::Button {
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
					} else if this.menu.take().is_some() {
						cx.notify();
					} else if this.assignment != Assignment::Browse {
						this.assignment = Assignment::Browse;
						cx.notify();
					} else if this.selected_child.is_some() {
						this.select_child(None, cx);
					} else {
						this.clear_selection();
						cx.notify();
					}
					cx.stop_propagation();
				}
			}))
			.size_full()
			.flex()
			.flex_col()
			.font_family("Segoe UI")
			.bg(rgb(colour::app()))
			.text_color(rgb(colour::text()))
			.child(
				div()
					.h(px(44.0))
					.flex_shrink_0()
					.px_5()
					.bg(rgb(colour::panel()))
					.flex()
					.items_center()
					.justify_between()
					.border_b_1()
					.border_color(rgb(colour::border()))
					.child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child(title))
					.child(
						div()
							.flex()
							.items_center()
							.gap_2()
							.when_some(
								self.undo
									.as_ref()
									.filter(|undo| self.device().is_some_and(|d| d.snapshot.info.id == undo.device && d.snapshot.profile_id == undo.profile)),
								|this, undo| {
									this.child(chip("undo-slot", format!("Undo · {}", slot_name(undo.controller, undo.position)), false).on_click(cx.listener(|this, _, _, cx| this.undo_slot(cx))))
								},
							)
							.when(self.device().is_some(), |this| {
								this.child(
									chip("toolbar-brightness", format!("Brightness {}%", self.settings.brightness), false)
										.on_click(cx.listener(|this, _, window, cx| this.open_panel(PanelRequest::Settings, window, cx))),
								)
								.child(chip("toolbar-startup", "Startup image…", false).on_click(cx.listener(|this, _, window, cx| this.open_panel(PanelRequest::Startup, window, cx))))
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
						.bg(Hsla::from(rgb(colour::danger())).opacity(0.2))
						.text_sm()
						.items_center()
						.gap_4()
						.child(div().flex_1().min_w_0().child(message))
						.child(chip("dismiss-error", "Dismiss", false).on_click(cx.listener(|this, _, _, cx| {
							this.error = None;
							cx.notify();
						}))),
				)
			})
			.when(self.device().is_none(), |root| {
				root.child(div().flex_1().flex().items_center().justify_center().child(self.render_device(cx)))
			})
			.when(self.device().is_some(), |root| {
				root.child(
					div()
						.flex_1()
						.min_h_0()
						.flex()
						.child(
							div()
								.id("device-stage")
								.flex_1()
								.min_w_0()
								.min_h_0()
								.flex()
								.flex_col()
								.child(
									div()
										.id("device-preview")
										.debug_selector(|| "device-preview".into())
										.flex()
										.flex_col()
										.items_center()
										.justify_center()
										.flex_shrink_0()
										.h(gpui::relative(0.55))
										.min_h(px(364.))
										.max_h(px(504.))
										.child(self.render_device(cx)),
								)
								.child(self.render_details(inspector, cx)),
						)
						.child(
							div()
								.id("sidebar")
								.w(px(SIDEBAR_WIDTH))
								.flex_shrink_0()
								.h_full()
								.min_h_0()
								.flex()
								.flex_col()
								.gap_3()
								.p_3()
								.bg(rgb(colour::panel()))
								.border_l_1()
								.border_color(rgb(colour::border()))
								.child(self.render_selectors(cx))
								.child(self.render_library(window, cx)),
						),
				)
			})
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
							.tab_group()
							.when_some(self.panel_focus.as_ref(), |panel, focus| panel.track_focus(focus))
							.occlude()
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
	fn preview_settings_and_library_fit_the_minimum_window(cx: &mut TestAppContext) {
		cx.update(gpui_component::init);
		let directory = tempfile::tempdir().unwrap();
		let (core, mut events) = crate::core::tests::fixture(crate::store::Store::new(directory.path()));
		let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
		runtime.block_on(core.create_instance("sd-1", Controller::Keypad, 0, ActionKind::Multi));
		let initial = runtime.block_on(events.recv()).unwrap();
		let layer = crate::startup::Layer::new(
			"1".into(),
			"Logo".into(),
			"data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+/aZkAAAAASUVORK5CYII=".into(),
		);
		core.store().save_startup_project("sd-1", &crate::startup::Project { layers: vec![layer] }).unwrap();
		let workspace = cx.new(|_| Workspace::new(core, runtime.handle().clone()));
		workspace.update(cx, |workspace, cx| {
			workspace.apply(initial, cx);
			workspace.select_slot(Controller::Keypad, 0, cx);
		});
		let (_, cx) = cx.add_window_view(|window, cx| gpui_component::Root::new(workspace.clone(), window, cx));
		for (width, height) in [(1052.0, 640.0), (1280.0, 760.0)] {
			cx.simulate_resize(gpui::size(px(width), px(height)));
			cx.run_until_parked();
			for selector in ["device-preview", "selection-settings", "action-library"] {
				let bounds = cx.debug_bounds(selector).unwrap_or_else(|| panic!("{selector} must render"));
				assert!(bounds.size.height > px(80.0), "{selector} needs usable height at {width}×{height}: {bounds:?}");
				assert!(bounds.origin.y >= px(0.0) && bounds.bottom() <= px(height), "{selector} must stay on screen: {bounds:?}");
				assert!(bounds.origin.x >= px(0.0) && bounds.right() <= px(width), "{selector} must stay inside the window: {bounds:?}");
			}
			let preview = cx.debug_bounds("device-preview").unwrap();
			let shell = cx.debug_bounds("device-shell").unwrap();
			assert!(shell.bottom() <= preview.bottom(), "the dial row is clipped at {width}x{height}: {shell:?} in {preview:?}");
			assert!(shell.origin.y >= preview.origin.y, "the first row must remain reachable when the preview scrolls: {shell:?}");
			assert!(shell.origin.x >= preview.origin.x && shell.right() <= preview.right(), "the full device width must fit the preview");
		}
		cx.simulate_resize(gpui::size(px(1052.), px(640.)));
		cx.run_until_parked();
		for selector in [
			"toolbar-settings",
			"Settings-close",
			"manage-profiles",
			"Profiles-close",
			"toolbar-startup",
			"layer-remove-0",
			"Startup image-close",
			"startup-keep",
			"Startup image-close",
			"startup-discard",
		] {
			let bounds = cx.debug_bounds(selector).unwrap_or_else(|| panic!("missing {selector}"));
			assert!(
				bounds.origin.y >= px(0.) && bounds.bottom() <= px(640.) && bounds.right() <= px(1052.),
				"{selector} must be reachable: {bounds:?}"
			);
			cx.simulate_click(bounds.center(), gpui::Modifiers::none());
			cx.run_until_parked();
		}
		workspace.update(cx, |workspace, _| assert!(workspace.panel.is_none()));
		let dial = cx.debug_bounds("dial-3").unwrap();
		cx.simulate_click(dial.center(), gpui::Modifiers::none());
		workspace.update(cx, |workspace, _| assert_eq!(workspace.selected_slot, Some((Controller::Encoder, 3))));
		assert_eq!(cx.debug_bounds("dial-3").unwrap(), dial, "selecting a dial must not move the device");
		let key = cx.debug_bounds("Keypad-0").unwrap();
		cx.simulate_click(key.center(), gpui::Modifiers::none());
		let action = cx.debug_bounds("Run Command").unwrap();
		cx.simulate_click(action.center(), gpui::Modifiers::none());
		workspace.update(cx, |workspace, _| {
			assert!(workspace.undo.is_some(), "clicking a step should modify the selected Multi Action");
			assert!(!matches!(workspace.assignment, Assignment::Confirm { .. }));
		});
	}

	#[gpui::test]
	fn action_first_selection_child_steps_and_undo_preserve_the_target(cx: &mut TestAppContext) {
		let directory = tempfile::tempdir().unwrap();
		let (core, mut events) = crate::core::tests::fixture(crate::store::Store::new(directory.path()));
		let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
		runtime.block_on(core.create_instance("sd-1", Controller::Keypad, 0, ActionKind::Multi));
		let initial = runtime.block_on(events.recv()).expect("creating a Multi Action must send a snapshot");
		let workspace = cx.new(|_| Workspace::new(core, runtime.handle().clone()));
		workspace.update(cx, |workspace, cx| {
			workspace.apply(initial, cx);
			workspace.choose_library_action(ActionKind::SystemMonitor, cx);
			assert_eq!(workspace.assignment, Assignment::PickSlot(ActionKind::SystemMonitor));
			workspace.select_slot(Controller::Keypad, 1, cx);
			assert_eq!(
				workspace.assignment,
				Assignment::PickSlot(ActionKind::SystemMonitor),
				"an incompatible slot must keep the chosen action available"
			);
			workspace.select_slot(Controller::Encoder, 0, cx);
			assert_eq!(
				workspace.assignment,
				Assignment::Confirm {
					controller: Controller::Encoder,
					position: 0,
					action: ActionKind::SystemMonitor,
					paste: false
				},
				"an occupied slot requires confirmation"
			);
			assert!(workspace.undo.is_none(), "asking to replace must not change the profile");
			workspace.select_slot(Controller::Keypad, 0, cx);
			assert!(!matches!(workspace.assignment, Assignment::Confirm { .. }), "choosing another slot cancels the old replacement");
			workspace.choose_library_action(ActionKind::RunCommand, cx);
		});
		let added = runtime.block_on(events.recv()).expect("adding a step must send a snapshot");
		workspace.update(cx, |workspace, cx| {
			workspace.apply(added, cx);
			let (_, instance) = workspace.inspected().expect("the parent must remain selected");
			assert_eq!(instance.kind, ActionKind::Multi);
			assert_eq!(instance.children.len(), 1);
			assert_eq!(instance.children[0].kind, ActionKind::RunCommand);
			workspace.remove_selected(cx);
			assert!(workspace.selected_slot.is_none());
		});
		let removed = runtime.block_on(events.recv()).expect("removing an action must send a snapshot");
		workspace.update(cx, |workspace, cx| {
			workspace.apply(removed, cx);
			assert!(workspace.device().unwrap().snapshot.profile.keys[0].is_none());
			workspace.undo_slot(cx);
		});
		let restored = runtime.block_on(events.recv()).expect("undo must send a restored snapshot");
		workspace.update(cx, |workspace, cx| {
			workspace.apply(restored, cx);
			assert_eq!(workspace.selected_slot, Some((Controller::Keypad, 0)), "undo must reopen the restored action");
			let (_, instance) = workspace.inspected().unwrap();
			assert_eq!(instance.kind, ActionKind::Multi);
			assert_eq!(instance.children.len(), 1, "undo must restore the steps as well as the parent");
			workspace.choose_library_action(ActionKind::InputSimulation, cx);
		});
		let second = runtime.block_on(events.recv()).unwrap();
		workspace.update(cx, |workspace, cx| {
			workspace.apply(second, cx);
			workspace.move_step(1, 0, cx);
		});
		let reordered = runtime.block_on(events.recv()).unwrap();
		workspace.update(cx, |workspace, cx| {
			workspace.apply(reordered, cx);
			let (_, parent) = workspace.inspected().unwrap();
			assert_eq!(parent.children[0].kind, ActionKind::InputSimulation);
			assert_eq!(parent.children[1].kind, ActionKind::RunCommand);
			workspace.select_child(Some(1), cx);
			workspace.remove_selected(cx);
			assert_eq!(workspace.selected_slot, Some((Controller::Keypad, 0)));
		});
		let removed_step = runtime.block_on(events.recv()).expect("removing a step must send a snapshot");
		workspace.update(cx, |workspace, cx| {
			workspace.apply(removed_step, cx);
			let (_, parent) = workspace.inspected().expect("removing a step must keep its parent");
			assert_eq!(parent.kind, ActionKind::Multi);
			assert_eq!(parent.children.len(), 1);
			assert_eq!(parent.children[0].kind, ActionKind::RunCommand);
			workspace.assign(ActionKind::RunCommand, Controller::Keypad, 0, true, cx);
			assert!(matches!(workspace.assignment, Assignment::Confirm { paste: true, .. }));
			workspace.assignment = Assignment::PickReplacement;
			workspace.choose_library_action(ActionKind::RunCommand, cx);
			assert!(matches!(workspace.assignment, Assignment::Confirm { .. }));
			let mut next_profile = workspace.device().unwrap().snapshot.clone();
			next_profile.profile_id = "Another profile".into();
			workspace.apply(UiEvent::Device(Box::new(next_profile)), cx);
			assert!(!matches!(workspace.assignment, Assignment::Confirm { .. }), "a profile change must cancel a pending replacement");
			assert!(workspace.selected_slot.is_none());
		});
	}

	#[gpui::test]
	fn workspace_checks_drops_moves_and_context_menu(cx: &mut TestAppContext) {
		let directory = tempfile::tempdir().unwrap();
		let (core, _) = crate::core::tests::fixture(crate::store::Store::new(directory.path()));
		let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
		let workspace = cx.new(|_| Workspace::new(core, runtime.handle().clone()));
		workspace.update(cx, |workspace, cx| {
			workspace.drop_action(ActionKind::RunCommand, Controller::Encoder, 0, cx);
			assert_eq!(workspace.selected_slot, Some((Controller::Encoder, 0)));
			assert_eq!(workspace.selected_child, None);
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
