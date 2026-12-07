use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::{fs, io, path::Path, time::Duration};

// One extra second covers truncation of persisted wall-clock timestamps.
const WINDOWS: [(u64, usize); 3] = [(61, 5), (86_401, 500), (31 * 86_400 + 1, 10_000)];

#[derive(Debug)]
pub(super) struct Limited(pub Duration);

impl std::fmt::Display for Limited {
	fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		write!(formatter, "IQAir free quota reserved; retry in {} seconds", self.0.as_secs())
	}
}

impl std::error::Error for Limited {}

#[derive(Default, Serialize, Deserialize)]
struct Quota {
	calls: Vec<u64>,
}

impl Quota {
	fn reserve(&mut self, now: u64) -> Option<Duration> {
		self.calls.retain(|time| now.saturating_sub(*time) < WINDOWS[2].0);
		let wait = WINDOWS
			.iter()
			.filter_map(|(window, limit)| {
				let active: Vec<_> = self.calls.iter().filter(|time| now.saturating_sub(**time) < *window).collect();
				(active.len() >= *limit).then(|| active[active.len() - limit].saturating_add(*window).saturating_sub(now))
			})
			.max();
		if let Some(seconds) = wait {
			return Some(Duration::from_secs(seconds.max(1)));
		}
		// A backward clock change must not make persisted calls disappear after restarting.
		self.calls.push(now.max(self.calls.last().copied().unwrap_or_default()));
		None
	}
}

/// Reserve durably before sending, including requests that might fail after reaching IQAir.
pub(super) fn reserve(path: &Path, now: u64) -> Result<Option<Duration>> {
	let mut quota: Quota = match fs::read(path) {
		Ok(bytes) => serde_json::from_slice(&bytes).context("Cannot read IQAir quota; requests paused")?,
		Err(error) if error.kind() == io::ErrorKind::NotFound => Quota::default(),
		Err(error) => return Err(error).context("Cannot read IQAir quota; requests paused"),
	};
	if quota.calls.len() > WINDOWS[2].1 || !quota.calls.is_sorted() {
		bail!("Invalid IQAir quota history; requests paused");
	}
	let wait = quota.reserve(now);
	if wait.is_none() {
		crate::store::write_json(path, &quota).context("Cannot save IQAir quota; requests paused")?;
	}
	Ok(wait)
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn enforces_each_rolling_limit_and_releases_at_the_boundary() {
		for (window, limit, spacing) in [(61, 5, 0), (86_401, 500, 13), (31 * 86_400 + 1, 10_000, 200)] {
			let mut quota = Quota {
				calls: (0..limit).map(|index| index as u64 * spacing).collect(),
			};
			let now = quota.calls.last().copied().unwrap();
			assert_eq!(quota.reserve(now), Some(Duration::from_secs(window - now)));
			assert_eq!(quota.calls.len(), limit);
			assert_eq!(quota.reserve(window), None);
		}
	}

	#[test]
	fn restart_and_backward_clock_do_not_reset_the_budget() {
		let directory = tempfile::tempdir().unwrap();
		let path = directory.path().join("quota.json");
		for _ in 0..5 {
			assert_eq!(reserve(&path, 100).unwrap(), None);
		}
		assert_eq!(reserve(&path, 100).unwrap(), Some(Duration::from_secs(61)));
		assert_eq!(reserve(&path, 90).unwrap(), Some(Duration::from_secs(71)));
		assert_eq!(reserve(&path, 161).unwrap(), None);
	}

	#[test]
	fn unreadable_or_invalid_history_never_grants_a_request() {
		let directory = tempfile::tempdir().unwrap();
		let path = directory.path().join("quota.json");
		for text in ["invalid", "{}", r#"{"calls":[2,1]}"#] {
			fs::write(&path, text).unwrap();
			assert!(reserve(&path, 100).is_err());
			assert_eq!(fs::read_to_string(&path).unwrap(), text);
		}
		assert!(reserve(directory.path(), 100).is_err());
	}
}
