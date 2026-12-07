use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use anyhow::{bail, Context as _};
use base64::Engine as _;
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader};

use super::{now, read_json, root, Limit, Quota};

fn window(key: &str, label: &str, value: &Value, percent: &str, reset: &str) -> anyhow::Result<Option<Limit>> {
	let Some(used) = value[percent].as_f64() else { return Ok(None) };
	if !used.is_finite() || !(0.0..=100.0).contains(&used) {
		bail!("Invalid usage percentage from provider");
	}
	Ok(Some(Limit {
		window: key.to_owned(),
		label: label.to_owned(),
		used_percent: used,
		resets_at: value[reset].as_i64(),
	}))
}

pub(super) fn collect_claude(event: &Value) -> anyhow::Result<()> {
	let mut windows = Vec::new();
	for (key, label) in [("five_hour", "5 hours"), ("seven_day", "7 days"), ("spend_limit", "Spend limit")] {
		if let Some(limit) = window(key, label, &event["rate_limits"][key], "used_percentage", "resets_at")? {
			windows.push(limit);
		}
	}
	if !windows.is_empty() {
		crate::store::write_json(&root()?.join("claude-quota.json"), &Quota { updated_at: now(), windows })?;
	}
	Ok(())
}

/// Hooks carry no quota, and the VS Code extension never runs the status line, so the hook asks the
/// same endpoint `/usage` uses. The token is only read; Claude Code stays responsible for refreshing it.
pub(super) fn refresh_claude_oauth() -> anyhow::Result<()> {
	let path = root()?.join("claude-quota.json");
	let updated_at = read_json(&path)?.and_then(|value| value["updated_at"].as_u64()).unwrap_or(0);
	if now().saturating_sub(updated_at) < 60 {
		return Ok(());
	}
	let credentials = super::Provider::Claude.config()?.with_file_name(".credentials.json");
	let credentials = read_json(&credentials)?.context("Claude is not signed in with a Claude.ai account")?;
	let oauth = &credentials["claudeAiOauth"];
	let token = oauth["accessToken"]
		.as_str()
		.filter(|token| !token.is_empty())
		.context("Claude credentials have no OAuth access token")?;
	if oauth["expiresAt"].as_u64().is_some_and(|expires| expires / 1000 <= now()) {
		bail!("Claude OAuth token has expired; it refreshes on the next Claude Code request");
	}
	let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
	let body: Value = runtime.block_on(async {
		let response = reqwest::Client::builder()
			.timeout(Duration::from_secs(5))
			.build()?
			.get("https://api.anthropic.com/api/oauth/usage")
			.bearer_auth(token)
			.header("anthropic-beta", "oauth-2025-04-20")
			.header(reqwest::header::USER_AGENT, concat!("pixeldeck/", env!("CARGO_PKG_VERSION")))
			.send()
			.await?
			.error_for_status()?;
		anyhow::Ok(response.json().await?)
	})?;
	let windows = oauth_windows(&body)?;
	if windows.is_empty() {
		bail!("Claude did not return plan quota windows for this account");
	}
	crate::store::write_json(&path, &Quota { updated_at: now(), windows })
}

fn oauth_windows(body: &Value) -> anyhow::Result<Vec<Limit>> {
	let mut windows = Vec::new();
	for (key, label) in [("five_hour", "5 hours"), ("seven_day", "7 days")] {
		let value = &body[key];
		let Some(used) = value["utilization_precise"].as_f64().or_else(|| value["utilization"].as_f64()) else {
			continue;
		};
		if !used.is_finite() {
			bail!("Invalid usage percentage from Claude");
		}
		let resets_at = value["resets_at"]
			.as_str()
			.map(|text| text.parse::<jiff::Timestamp>().map(|time| time.as_second()))
			.transpose()
			.context("Invalid Claude quota reset time")?;
		windows.push(Limit {
			window: key.to_owned(),
			label: label.to_owned(),
			used_percent: used.clamp(0.0, 100.0),
			resets_at,
		});
	}
	Ok(windows)
}

/// PowerShell's encoded command avoids path quoting differences between Git Bash and PowerShell.
pub(super) fn collector_command(executable: &Path, mode: &str) -> String {
	let executable = executable.to_string_lossy().replace('\'', "''");
	let script =
		format!("$ProgressPreference = 'SilentlyContinue'; $ErrorActionPreference = 'Stop'; $OutputEncoding = [System.Text.UTF8Encoding]::new($false); $payload = [Console]::In.ReadToEnd(); $payload | & '{executable}' --pixeldeck-usage-hook {mode}; exit $LASTEXITCODE");
	let bytes: Vec<u8> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
	format!(
		"powershell.exe -NoProfile -NonInteractive -WindowStyle Hidden -EncodedCommand {}",
		base64::engine::general_purpose::STANDARD.encode(bytes)
	)
}

pub(super) fn status_command(executable: &Path) -> String {
	format!("{} # --pixeldeck-usage-hook", collector_command(executable, "claude-statusline"))
}

fn git_bash() -> Option<PathBuf> {
	if let Some(path) = std::env::var_os("CLAUDE_CODE_GIT_BASH_PATH").map(PathBuf::from).filter(|path| path.is_file()) {
		return Some(path);
	}
	let mut candidates = Vec::new();
	for directory in std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()) {
		if directory.join("git.exe").is_file() {
			candidates.push(directory.join("bash.exe"));
			if let Some(parent) = directory.parent() {
				candidates.push(parent.join("bin/bash.exe"));
			}
		}
	}
	for variable in ["ProgramFiles", "ProgramFiles(x86)"] {
		if let Some(directory) = std::env::var_os(variable) {
			candidates.push(PathBuf::from(directory).join("Git/bin/bash.exe"));
		}
	}
	candidates.into_iter().find(|path| path.is_file())
}

/// Run the user's existing status line with the same payload, keeping its terminal output.
pub(super) fn forward_status_line(input: &[u8]) -> anyhow::Result<()> {
	let previous = read_json(&root()?.join("claude-status-line.json"))?.unwrap_or(Value::Null);
	let Some(command) = previous["command"].as_str() else {
		println!("PixelDeck usage tracking");
		return Ok(());
	};
	if super::owned(&previous) {
		bail!("Refusing to recursively run the usage collector");
	}
	let mut process = if let Some(bash) = git_bash() {
		let mut process = Command::new(bash);
		process.args(["-c", command]);
		process
	} else {
		let mut process = Command::new("powershell.exe");
		process.args(["-NoProfile", "-NonInteractive", "-Command", command]);
		process
	};
	#[cfg(windows)]
	{
		use std::os::windows::process::CommandExt as _;
		process.creation_flags(0x0800_0000);
	}
	let mut child = process
		.stdin(Stdio::piped())
		.stdout(Stdio::inherit())
		.stderr(Stdio::inherit())
		.spawn()
		.context("Could not run the original Claude status line")?;
	let mut stdin = child.stdin.take().context("Status line stdin is unavailable")?;
	let payload = input.to_vec();
	let writer = std::thread::spawn(move || stdin.write_all(&payload));
	let deadline = Instant::now() + Duration::from_secs(3);
	let status = loop {
		if let Some(status) = child.try_wait()? {
			break status;
		}
		if Instant::now() >= deadline {
			child.kill()?;
			child.wait()?;
			bail!("Original Claude status line exceeded 3 seconds");
		}
		std::thread::sleep(Duration::from_millis(25));
	};
	let written = writer.join().map_err(|_| anyhow::anyhow!("Status line input writer failed"))?;
	if !status.success() {
		bail!("Original Claude status line exited unsuccessfully");
	}
	written.context("Could not forward the status line input")?;
	Ok(())
}

pub(super) async fn codex() -> anyhow::Result<Vec<Limit>> {
	let mut command = tokio::process::Command::new("codex");
	command.arg("app-server").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).kill_on_drop(true);
	#[cfg(windows)]
	command.creation_flags(0x0800_0000);
	let mut child = command.spawn().context("Could not start Codex; install the Codex CLI and sign in first")?;
	let mut stdin = child.stdin.take().context("Codex stdin is unavailable")?;
	let stdout = child.stdout.take().context("Codex stdout is unavailable")?;
	let result = tokio::time::timeout(Duration::from_secs(10), async {
		let mut reader = BufReader::new(stdout);
		let mut line = String::new();
		let initialize = json!({"id": 1, "method": "initialize", "params": {"clientInfo": {"name": "pixeldeck_usage", "version": env!("CARGO_PKG_VERSION")}}});
		stdin.write_all(format!("{initialize}\n").as_bytes()).await?;
		let mut initialized = false;
		loop {
			line.clear();
			if tokio::io::AsyncReadExt::take(&mut reader, 1024 * 1024 + 1).read_line(&mut line).await? == 0 {
				bail!("Codex app-server closed before returning usage limits");
			}
			if line.len() > 1024 * 1024 {
				bail!("Codex response exceeded 1 MiB");
			}
			let value: Value = serde_json::from_str(&line).context("Invalid Codex app-server response")?;
			if value["id"] == 1 && !initialized {
				if value.get("error").is_some() {
					bail!("Codex app-server rejected initialization");
				}
				stdin.write_all(b"{\"method\":\"initialized\"}\n{\"id\":2,\"method\":\"account/rateLimits/read\"}\n").await?;
				initialized = true;
			} else if value["id"] == 2 {
				if value.get("error").is_some() {
					bail!("Codex could not read plan usage; sign in with a supported ChatGPT account");
				}
				let limits = &value["result"]["rateLimits"];
				let mut windows = Vec::new();
				for (key, label) in [("primary", "Primary"), ("secondary", "Secondary")] {
					let minutes = limits[key]["windowDurationMins"].as_u64();
					let label = match minutes.filter(|minutes| *minutes > 0) {
						Some(minutes) if minutes % 1440 == 0 => format!("{} days", minutes / 1440),
						Some(minutes) if minutes % 60 == 0 => format!("{} hours", minutes / 60),
						Some(minutes) => format!("{minutes} minutes"),
						None => label.to_owned(),
					};
					if let Some(limit) = window(key, &label, &limits[key], "usedPercent", "resetsAt")? {
						windows.push(limit);
					}
				}
				if windows.is_empty() {
					bail!("Codex did not return plan quota windows for this account");
				}
				return Ok(windows);
			}
		}
	})
	.await
	.context("Codex usage request timed out")?;
	if child.try_wait()?.is_none() {
		child.kill().await?;
	}
	result
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn reads_claude_oauth_windows() {
		let body = json!({
			"five_hour": {"utilization": 16.0, "utilization_precise": 15.6, "resets_at": "2026-12-06T19:10:00.120050+00:00"},
			"seven_day": {"utilization": 103.0, "resets_at": null},
			"seven_day_opus": null
		});
		let windows = oauth_windows(&body).unwrap();
		assert_eq!(windows.len(), 2);
		assert_eq!((windows[0].window.as_str(), windows[0].used_percent, windows[0].resets_at), ("five_hour", 15.6, Some(1_796_584_200)));
		assert_eq!((windows[1].window.as_str(), windows[1].used_percent, windows[1].resets_at), ("seven_day", 100.0, None));
		assert!(oauth_windows(&json!({"five_hour": {"utilization": 1.0, "resets_at": "soon"}})).is_err());
	}
}
