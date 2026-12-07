//! Local CLI usage collectors. Configuration edits belong to the Settings install buttons.

mod limits;

use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use anyhow::{bail, Context as _};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

const MARKER: &str = "--pixeldeck-usage-hook";
const MAX_JSON: u64 = 8 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Provider {
	Codex,
	Claude,
}

impl Provider {
	pub const ALL: [Self; 2] = [Self::Codex, Self::Claude];

	pub fn name(self) -> &'static str {
		match self {
			Self::Codex => "Codex",
			Self::Claude => "Claude",
		}
	}

	fn key(self) -> &'static str {
		match self {
			Self::Codex => "codex",
			Self::Claude => "claude",
		}
	}

	fn events(self) -> &'static [&'static str] {
		match self {
			Self::Codex => &["PostModelRequest"],
			Self::Claude => &["Stop", "SubagentStop", "SessionEnd"],
		}
	}

	fn config(self) -> anyhow::Result<PathBuf> {
		let (variable, directory, file) = match self {
			Self::Codex => ("CODEX_HOME", ".codex", "hooks.json"),
			Self::Claude => ("CLAUDE_CONFIG_DIR", ".claude", "settings.json"),
		};
		let home = std::env::var_os(variable)
			.map(PathBuf::from)
			.or_else(|| dirs::home_dir().map(|home| home.join(directory)))
			.context("Could not find the CLI configuration directory")?;
		if !home.is_absolute() {
			bail!("{variable} must be an absolute directory");
		}
		Ok(home.join(file))
	}
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct Tokens {
	pub input: u64,
	pub output: u64,
	pub cached: u64,
	pub cache_write: u64,
}

impl Tokens {
	fn add(&mut self, other: Self) {
		self.input = self.input.saturating_add(other.input);
		self.output = self.output.saturating_add(other.output);
		self.cached = self.cached.saturating_add(other.cached);
		self.cache_write = self.cache_write.saturating_add(other.cache_write);
	}
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Limit {
	#[serde(default)]
	pub window: String,
	pub label: String,
	pub used_percent: f64,
	pub resets_at: Option<i64>,
}

#[derive(Default, Serialize, Deserialize)]
struct Quota {
	updated_at: u64,
	windows: Vec<Limit>,
}

#[derive(Default, Serialize, Deserialize)]
struct Session {
	updated_at: u64,
	offset: u64,
	transcript: String,
	requests: BTreeMap<String, Tokens>,
}

#[derive(Clone, Debug)]
pub struct Summary {
	pub provider: Provider,
	pub installed: bool,
	pub tokens: Tokens,
	pub sessions: usize,
	pub updated_at: u64,
	pub limits: Vec<Limit>,
	pub quota_updated_at: u64,
	pub error: Option<String>,
}

fn root() -> anyhow::Result<PathBuf> {
	Ok(crate::store::Store::default_root()?.join("usage"))
}

fn now() -> u64 {
	std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs()
}

fn read_json(path: &Path) -> anyhow::Result<Option<Value>> {
	let file = match File::open(path) {
		Ok(file) => file,
		Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
		Err(error) => return Err(error.into()),
	};
	if file.metadata()?.len() > MAX_JSON {
		bail!("JSON file exceeds the 8 MiB limit: {}", path.display());
	}
	Ok(Some(serde_json::from_reader(file).with_context(|| format!("Invalid JSON: {}", path.display()))?))
}

fn lock(path: &Path) -> anyhow::Result<File> {
	fs::create_dir_all(path.parent().context("Missing lock directory")?)?;
	let file = OpenOptions::new().read(true).write(true).create(true).truncate(false).open(path)?;
	file.lock()?;
	Ok(file)
}

fn owned(handler: &Value) -> bool {
	handler["statusMessage"] == "PixelDeck usage collector"
		|| handler["command"].as_str().is_some_and(|command| command.contains(MARKER))
		|| handler["args"].as_array().is_some_and(|args| args.iter().any(|argument| argument.as_str() == Some(MARKER)))
}

fn installed(provider: Provider, config: &Value) -> bool {
	provider.events().iter().all(|event| {
		config["hooks"][event]
			.as_array()
			.is_some_and(|groups| groups.iter().any(|group| group["hooks"].as_array().is_some_and(|hooks| hooks.iter().any(owned))))
	}) && (provider != Provider::Claude || owned(&config["statusLine"]))
}

fn edit_hooks(config: &mut Value, provider: Provider, handler: Option<&Value>) -> anyhow::Result<()> {
	let object = config.as_object_mut().context("CLI configuration must be a JSON object")?;
	let hooks = object.entry("hooks").or_insert_with(|| json!({})).as_object_mut().context("hooks must be an object")?;
	for event in provider.events() {
		if handler.is_none() && !hooks.contains_key(*event) {
			continue;
		}
		let groups = hooks.entry(*event).or_insert_with(|| json!([])).as_array_mut().context("Hook events must contain arrays")?;
		let mut removed = false;
		for group in groups.iter_mut() {
			let handlers = group.get_mut("hooks").and_then(Value::as_array_mut).context("Hook groups must contain a hooks array")?;
			let had_owned = handlers.iter().any(owned);
			removed |= had_owned;
			handlers.retain(|handler| !owned(handler));
			if had_owned && handlers.is_empty() {
				*group = Value::Null;
			}
		}
		groups.retain(|group| !group.is_null());
		if let Some(handler) = handler {
			groups.push(json!({"hooks": [handler]}));
		} else if removed && groups.is_empty() {
			hooks.remove(*event);
		}
	}
	Ok(())
}

fn collector_path() -> anyhow::Result<PathBuf> {
	Ok(root()?.join("pixeldeck-usage-hook.exe"))
}

/// Install idempotently, or remove only PixelDeck's entries and restore the original status line.
pub fn configure(provider: Provider, install: bool) -> anyhow::Result<()> {
	let directory = root()?;
	let _guard = lock(&directory.join("install.lock"))?;
	let path = provider.config()?;
	let original = read_json(&path)?.unwrap_or_else(|| json!({}));
	let mut config = original.clone();
	let executable = collector_path()?;
	let status_backup = directory.join("claude-status-line.json");
	if install {
		let temporary = directory.join("collector.new.exe");
		fs::copy(std::env::current_exe()?, &temporary).context("Could not install the usage collector")?;
		fs::rename(&temporary, &executable).context("Could not update the usage collector; try again after active hooks finish")?;
		let mut handler = json!({"type": "command", "timeout": 10, "async": true});
		if provider == Provider::Claude {
			handler["command"] = json!(executable);
			handler["args"] = json!([MARKER, "claude"]);
		} else {
			handler["command"] = json!(limits::collector_command(&executable, "codex"));
			handler["statusMessage"] = json!("PixelDeck usage collector");
		}
		edit_hooks(&mut config, provider, Some(&handler))?;
		if provider == Provider::Claude {
			if !owned(&config["statusLine"]) {
				crate::store::write_json(&status_backup, &config["statusLine"])?;
			}
			let mut status = config["statusLine"].as_object().cloned().unwrap_or_default();
			status.insert("type".into(), json!("command"));
			status.insert("command".into(), json!(limits::status_command(&executable)));
			config["statusLine"] = Value::Object(status);
		}
	} else {
		edit_hooks(&mut config, provider, None)?;
		if provider == Provider::Claude && owned(&config["statusLine"]) {
			let previous = read_json(&status_backup)?.context("Original Claude status line backup is missing")?;
			if previous.is_null() {
				config.as_object_mut().context("Invalid Claude settings")?.remove("statusLine");
			} else {
				config["statusLine"] = previous;
			}
		}
	}
	if read_json(&path)?.unwrap_or_else(|| json!({})) != original {
		bail!("CLI settings changed during installation; retry to preserve those edits");
	}
	crate::store::write_json(&path, &config)
}

pub fn summaries() -> anyhow::Result<Vec<Summary>> {
	let directory = root()?;
	let mut result = Vec::new();
	for provider in Provider::ALL {
		let mut summary = Summary {
			provider,
			installed: false,
			tokens: Tokens::default(),
			sessions: 0,
			updated_at: 0,
			limits: Vec::new(),
			quota_updated_at: 0,
			error: None,
		};
		let load = (|| -> anyhow::Result<()> {
			summary.installed = installed(provider, &read_json(&provider.config()?)?.unwrap_or_else(|| json!({})));
			let sessions = directory.join(provider.key());
			if sessions.exists() {
				for entry in fs::read_dir(sessions)? {
					let path = entry?.path();
					if path.extension().is_some_and(|extension| extension == "json") {
						let state: Session = serde_json::from_value(read_json(&path)?.context("Session disappeared while reading usage")?)?;
						for tokens in state.requests.values() {
							summary.tokens.add(*tokens);
						}
						summary.sessions += usize::from(!state.requests.is_empty());
						summary.updated_at = summary.updated_at.max(state.updated_at);
					}
				}
			}
			if let Some(value) = read_json(&directory.join(format!("{}-quota.json", provider.key())))? {
				let quota: Quota = serde_json::from_value(value)?;
				summary.limits = quota.windows;
				summary.quota_updated_at = quota.updated_at;
			}
			Ok(())
		})();
		if let Err(error) = load {
			summary.error = Some(format!("{error:#}"));
		}
		result.push(summary);
	}
	Ok(result)
}

fn identifier(value: &Value, field: &str) -> anyhow::Result<String> {
	let id = value[field].as_str().context("Hook is missing its session identifier")?;
	if id.is_empty() || id.len() > 160 || !id.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_')) {
		bail!("Invalid hook session identifier");
	}
	Ok(id.to_owned())
}

fn count(value: &Value, field: &str) -> anyhow::Result<u64> {
	match value.get(field) {
		None | Some(Value::Null) => Ok(0),
		Some(value) => value.as_u64().with_context(|| format!("Usage field {field} must be a non-negative integer")),
	}
}

fn claude_tokens(value: &Value) -> anyhow::Result<Tokens> {
	let cached = count(value, "cache_read_input_tokens")?;
	let cache_write = count(value, "cache_creation_input_tokens")?;
	Ok(Tokens {
		input: count(value, "input_tokens")?.saturating_add(cached).saturating_add(cache_write),
		output: count(value, "output_tokens")?,
		cached,
		cache_write,
	})
}

fn read_transcript(event: &Value, state: &mut Session) -> anyhow::Result<()> {
	let Some(path) = event["agent_transcript_path"].as_str().or_else(|| event["transcript_path"].as_str()) else {
		return Ok(());
	};
	let path = Path::new(path);
	if !path.is_absolute() || path.extension().is_none_or(|extension| extension != "jsonl") {
		bail!("Claude transcript must be an absolute JSONL path");
	}
	let mut file = match File::open(path) {
		Ok(file) => file,
		// Some Claude Code hosts report subagent transcripts they never write to disk.
		Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
		Err(error) => return Err(error).context("Could not open Claude usage transcript"),
	};
	if state.transcript != path.to_string_lossy() || file.metadata()?.len() < state.offset {
		state.offset = 0;
		state.transcript = path.to_string_lossy().into_owned();
	}
	file.seek(SeekFrom::Start(state.offset))?;
	let mut reader = BufReader::new(file);
	let start = state.offset;
	let mut line = Vec::new();
	while state.offset.saturating_sub(start) < 16 * 1024 * 1024 {
		line.clear();
		let length = reader.by_ref().take(MAX_JSON + 1).read_until(b'\n', &mut line)?;
		if length as u64 > MAX_JSON {
			bail!("Claude transcript line exceeds 8 MiB");
		}
		if length == 0 || line.last() != Some(&b'\n') {
			break;
		}
		let record: Value = serde_json::from_slice(&line).context("Invalid Claude transcript record")?;
		if record["type"] == "assistant" && record["message"]["usage"].is_object() {
			let id = record["message"]["id"]
				.as_str()
				.or_else(|| record["uuid"].as_str())
				.context("Claude usage record has no message identifier")?;
			let tokens = claude_tokens(&record["message"]["usage"])?;
			let previous = state.requests.entry(id.to_owned()).or_default();
			previous.input = previous.input.max(tokens.input);
			previous.output = previous.output.max(tokens.output);
			previous.cached = previous.cached.max(tokens.cached);
			previous.cache_write = previous.cache_write.max(tokens.cache_write);
		}
		state.offset += length as u64;
	}
	Ok(())
}

/// Runs before logging, GPUI, the single-instance listener or any hardware is initialized.
fn record(provider: Provider, event: &Value) -> anyhow::Result<()> {
	let mut id = identifier(event, "session_id")?;
	if (provider == Provider::Codex && event["agent_id"].is_string()) || (provider == Provider::Claude && event["agent_transcript_path"].is_string()) {
		id.push('-');
		id.push_str(&identifier(event, "agent_id")?);
	}
	let directory = root()?.join(provider.key());
	let _guard = lock(&directory.join(format!("{id}.lock")))?;
	let path = directory.join(format!("{id}.json"));
	let mut state: Session = read_json(&path)?.map(serde_json::from_value).transpose()?.unwrap_or_default();
	if provider == Provider::Codex {
		if event["token_usage"].is_object() {
			let usage = &event["token_usage"];
			let attempt = count(event, "attempt_number")?;
			let request = event["response_id"]
				.as_str()
				.map(str::to_owned)
				.or_else(|| event["request_id"].as_str().map(|id| format!("{id}:{attempt}")))
				.context("Codex usage event has no response or request identifier")?;
			state.requests.insert(
				request,
				Tokens {
					input: count(usage, "input_tokens")?,
					output: count(usage, "output_tokens")?,
					cached: count(usage, "cached_input_tokens")?,
					cache_write: 0,
				},
			);
		}
	} else {
		read_transcript(event, &mut state)?;
	}
	state.updated_at = now();
	crate::store::write_json(&path, &state)?;
	Ok(())
}

pub fn collect(mode: &str) -> anyhow::Result<()> {
	let provider = match mode {
		"codex" => Provider::Codex,
		"claude" | "claude-statusline" => Provider::Claude,
		_ => bail!("Unknown usage collector"),
	};
	let mut input = Vec::new();
	std::io::stdin().take(256 * 1024 + 1).read_to_end(&mut input)?;
	if input.len() > 256 * 1024 {
		bail!("Usage hook payload exceeds 256 KiB");
	}
	let event: Value = serde_json::from_slice(&input).context("Invalid usage hook payload")?;
	if mode == "claude-statusline" {
		if let Err(error) = record(provider, &event) {
			eprintln!("PixelDeck could not collect Claude tokens: {error:#}");
		}
		if let Err(error) = limits::collect_claude(&event) {
			eprintln!("PixelDeck could not collect Claude quota: {error:#}");
		}
		limits::forward_status_line(&input)?;
	} else {
		let recorded = record(provider, &event);
		if provider == Provider::Claude
			&& let Err(error) = limits::refresh_claude_oauth()
		{
			eprintln!("PixelDeck could not collect Claude quota: {error:#}");
		}
		recorded?;
		std::io::stdout().write_all(b"{}\n")?;
	}
	Ok(())
}

pub async fn refresh_codex_limits() -> anyhow::Result<()> {
	let windows = limits::codex().await?;
	crate::store::write_json(&root()?.join("codex-quota.json"), &Quota { updated_at: now(), windows })
}

#[derive(Default)]
struct DialSnapshot {
	updated: Option<std::time::Instant>,
	quota_attempt: Option<std::time::Instant>,
	summaries: Vec<Summary>,
}

static DIAL_SNAPSHOT: std::sync::LazyLock<tokio::sync::Mutex<DialSnapshot>> = std::sync::LazyLock::new(Default::default);

pub async fn invalidate_dial_snapshot() {
	DIAL_SNAPSHOT.lock().await.updated = None;
}

/// Visible usage dials share disk reads; quota queries run in the background at most once a minute.
pub async fn dial_snapshot() -> anyhow::Result<Vec<Summary>> {
	use std::time::{Duration, Instant};
	let mut cache = DIAL_SNAPSHOT.lock().await;
	if cache.updated.is_none_or(|updated| updated.elapsed() >= Duration::from_secs(5)) {
		cache.summaries = tokio::task::spawn_blocking(summaries).await??;
		cache.updated = Some(Instant::now());
	}
	let needs_quota = cache
		.summaries
		.iter()
		.any(|summary| summary.provider == Provider::Codex && summary.installed && now().saturating_sub(summary.quota_updated_at) >= 60);
	if needs_quota && cache.quota_attempt.is_none_or(|attempt| attempt.elapsed() >= Duration::from_secs(60)) {
		cache.quota_attempt = Some(Instant::now());
		tokio::spawn(async {
			if let Err(error) = refresh_codex_limits().await {
				log::warn!("Could not refresh Codex dial quota: {error:#}");
			}
			invalidate_dial_snapshot().await;
		});
	}
	Ok(cache.summaries.clone())
}

pub async fn update(action: Option<(Provider, bool)>) -> anyhow::Result<Vec<Summary>> {
	if let Some((provider, install)) = action {
		tokio::task::spawn_blocking(move || configure(provider, install)).await??;
	}
	let mut result = tokio::task::spawn_blocking(summaries).await??;
	if (action.is_none() || action == Some((Provider::Codex, true))) && result.iter().any(|summary| summary.provider == Provider::Codex && summary.installed) {
		match refresh_codex_limits().await {
			Ok(()) => result = tokio::task::spawn_blocking(summaries).await??,
			Err(error) => {
				if let Some(summary) = result.iter_mut().find(|summary| summary.provider == Provider::Codex) {
					summary.error = Some(format!("Quota refresh failed: {error:#}"));
				}
			}
		}
	}
	Ok(result)
}
