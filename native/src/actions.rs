//! Routes device input to actions. Port of `src-tauri/src/events/outbound/{keypad,encoder}.rs`
//! with the plugin round-trip replaced by a direct call to the built-in action.

pub use crate::builtin::Input as InputEvent;
use crate::model::ActionInstance;

use std::time::Duration;

/// Pause between the steps of a Multi Action, as in the original.
const MULTI_ACTION_STEP: Duration = Duration::from_millis(100);

/// Runs a leaf (non-container) action. `index` is 0 for the slot itself and `n + 1` for child `n`.
pub trait LeafRunner {
	fn run(&self, index: u16, instance: &mut ActionInstance, event: InputEvent) -> impl Future<Output = ()>;
}

fn child_index(position: usize) -> u16 {
	u16::try_from(position + 1).unwrap_or(u16::MAX)
}

/// Key pressed on a slot holding `instance`.
pub async fn key_down(instance: &mut ActionInstance, runner: &impl LeafRunner) {
	use crate::model::ActionKind::*;
	if !instance.kind.has_children() {
		runner.run(0, instance, InputEvent::KeyDown).await;
		return;
	}
	match instance.kind {
		Multi => {
			for (position, child) in instance.children.iter_mut().enumerate() {
				runner.run(child_index(position), child, InputEvent::KeyDown).await;
				tokio::time::sleep(MULTI_ACTION_STEP).await;
				child.advance_automatic_state();
				runner.run(child_index(position), child, InputEvent::KeyUp).await;
				tokio::time::sleep(MULTI_ACTION_STEP).await;
			}
		}
		Toggle => {
			let index = usize::from(instance.current_state);
			if let Some(child) = instance.children.get_mut(index) {
				runner.run(child_index(index), child, InputEvent::KeyDown).await;
			}
		}
		_ => {}
	}
}

/// Key released on a slot holding `instance`.
pub async fn key_up(instance: &mut ActionInstance, runner: &impl LeafRunner) {
	use crate::model::ActionKind::*;
	if !instance.kind.has_children() {
		// Two-state actions flip before the key-up reaches them, as in the original.
		instance.advance_automatic_state();
		runner.run(0, instance, InputEvent::KeyUp).await;
		return;
	}
	match instance.kind {
		// Multi Action already sent key up to every child on key down.
		Multi => {}
		Toggle => {
			let count = instance.children.len();
			let index = usize::from(instance.current_state);
			let Some(child) = instance.children.get_mut(index) else { return };
			runner.run(child_index(index), child, InputEvent::KeyUp).await;
			instance.current_state = ((index + 1) % count) as u16;
		}
		_ => {}
	}
}

/// Dial or touch-zone input. Containers never sit on `Encoder` slots, so this only reaches leaves.
pub async fn dial(instance: &mut ActionInstance, event: InputEvent, runner: &impl LeafRunner) {
	if !instance.kind.has_children() {
		runner.run(0, instance, event).await;
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::model::ActionKind;

	use std::cell::RefCell;

	/// Records `(child id from settings, event)` for each call and checks the context index.
	#[derive(Default)]
	struct Recorder(RefCell<Vec<(u64, InputEvent)>>);

	impl LeafRunner for Recorder {
		async fn run(&self, index: u16, instance: &mut ActionInstance, event: InputEvent) {
			let id = instance.settings["id"].as_u64().unwrap_or(u64::MAX);
			assert_eq!(u64::from(index), id + 1, "child n runs with index n + 1");
			self.0.borrow_mut().push((id, event));
		}
	}

	fn child(id: u64) -> ActionInstance {
		let mut instance = ActionInstance::new(ActionKind::RunCommand);
		instance.settings = serde_json::json!({ "id": id });
		instance
	}

	fn container(kind: ActionKind, children: usize) -> ActionInstance {
		let mut instance = ActionInstance::new(kind);
		instance.children = (0..children as u64).map(child).collect();
		instance
	}

	#[tokio::test(start_paused = true)]
	async fn multi_action_presses_and_releases_every_child_in_order() {
		let recorder = Recorder::default();
		let mut multi = container(ActionKind::Multi, 2);
		key_down(&mut multi, &recorder).await;
		key_up(&mut multi, &recorder).await;
		assert_eq!(
			*recorder.0.borrow(),
			vec![(0, InputEvent::KeyDown), (0, InputEvent::KeyUp), (1, InputEvent::KeyDown), (1, InputEvent::KeyUp)]
		);
	}

	#[tokio::test(start_paused = true)]
	async fn toggle_action_alternates_children_and_wraps() {
		let recorder = Recorder::default();
		let mut toggle = container(ActionKind::Toggle, 2);
		for _ in 0..3 {
			key_down(&mut toggle, &recorder).await;
			key_up(&mut toggle, &recorder).await;
		}
		let pressed: Vec<u64> = recorder.0.borrow().iter().filter(|(_, event)| *event == InputEvent::KeyDown).map(|(id, _)| *id).collect();
		assert_eq!(pressed, vec![0, 1, 0]);
		assert_eq!(toggle.current_state, 1);
	}

	#[tokio::test(start_paused = true)]
	async fn empty_toggle_action_does_nothing() {
		let recorder = Recorder::default();
		let mut toggle = container(ActionKind::Toggle, 0);
		key_down(&mut toggle, &recorder).await;
		key_up(&mut toggle, &recorder).await;
		assert!(recorder.0.borrow().is_empty());
		assert_eq!(toggle.current_state, 0);
	}

	#[tokio::test(start_paused = true)]
	async fn dial_input_never_reaches_a_container() {
		let recorder = Recorder::default();
		let mut multi = container(ActionKind::Multi, 1);
		dial(&mut multi, InputEvent::DialRotate(1), &recorder).await;
		assert!(recorder.0.borrow().is_empty());
	}
}
