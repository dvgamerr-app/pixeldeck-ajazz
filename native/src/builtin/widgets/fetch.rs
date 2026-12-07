use anyhow::{anyhow, bail, Context, Result};
use regex::Regex;
use reqwest::{Client, Response, Url};
use serde_json::Value as SettingsValue;
use serde_json::Value;
use std::{
	sync::LazyLock,
	time::{Duration, Instant, SystemTime},
};

use crate::builtin::widgets::model::{setting_f64, setting_string, ActionKind, AirQualityData, CurrencyData, GoldData, StockData, WeatherData, WidgetData};

const DEFAULT_AQI_URL: &str = "https://www.iqair.com/th-en/thailand/bangkok/nong-khaem";

static CLIENT: LazyLock<Client> = LazyLock::new(|| {
	Client::builder()
		.user_agent(
			"Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 \
			 Chrome/138 Safari/537.36 PixelDeck-Widgets/1.0",
		)
		.timeout(Duration::from_secs(15))
		.connect_timeout(Duration::from_secs(7))
		.pool_idle_timeout(Duration::from_secs(90))
		.build()
		.expect("failed to build HTTP client")
});
static AQI_STRICT: LazyLock<Regex> = LazyLock::new(|| {
	Regex::new(
		r#"(?is)class=["']([^"']*aqi-legend-bg-[^"']*)["'][^>]*>\s*<p\b[^>]*>\s*([0-9]{1,5})(?:\s|<!--.*?-->|\*)*</p>\s*<span\b[^>]*>\s*US\s+AQI(?:⁺|\+)?\s*</span>\s*</div>\s*<p\b[^>]*class=["'][^"']*\bfont-body-l-medium\b[^"']*["'][^>]*>\s*([^<]+?)\s*</p>"#,
	)
	.unwrap()
});
static AQI_SCHEMA: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?is)<script\b[^>]*\btype\s*=\s*["']application/ld\+json["'][^>]*>(.*?)</script\s*>"#).unwrap());
static AQI_TEMPERATURE: LazyLock<Regex> =
	LazyLock::new(|| Regex::new(r#"(?is)<img\b[^>]*\balt=["']weather condition icon["'][^>]*>\s*<p\b[^>]*>\s*([+-]?[0-9]{1,3}(?:\.[0-9]+)?)(?:\s|<!--.*?-->)*(?:°|&deg;)(?:C|F)?\s*</p>"#).unwrap());
static AQI_WIND: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?is)<img\b[^>]*\balt=["']wind direction icon["'][^>]*>\s*<p\b[^>]*>\s*([0-9]{1,3}(?:\.[0-9]+)?)\s*km/h\s*</p>"#).unwrap());
static AQI_HUMIDITY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?is)<img\b[^>]*\balt=["']weather humid icon["'][^>]*>\s*<p\b[^>]*>\s*([0-9]{1,3})\s*%\s*</p>"#).unwrap());

/// A refresh that produced no data.
#[derive(Clone)]
pub struct Failure {
	pub message: String,
	/// The source was never reached — the machine is offline or the upstream API is
	/// down — rather than the widget being misconfigured. Those refreshes are skipped
	/// silently so a dropped connection never repaints a working widget.
	pub unreachable: bool,
	pub retry_after: Option<Duration>,
	pub blocked: bool,
	pub local_quota: bool,
}

impl From<anyhow::Error> for Failure {
	fn from(error: anyhow::Error) -> Self {
		Self {
			local_quota: error.downcast_ref::<super::iqair_quota::Limited>().is_some(),
			blocked: error.downcast_ref::<IqairRateLimited>().is_some_and(|error| error.blocked),
			// Every reqwest failure is a transport or HTTP-status problem; bad settings
			// surface as our own `bail!`/`anyhow!` messages instead.
			retry_after: error
				.downcast_ref::<IqairRateLimited>()
				.map(|error| error.delay)
				.or_else(|| error.downcast_ref::<super::iqair_quota::Limited>().map(|error| error.0)),
			unreachable: error.chain().any(|cause| cause.is::<reqwest::Error>()),
			message: format!("{error:#}"),
		}
	}
}

pub async fn widget(kind: ActionKind, settings: &SettingsValue) -> Result<WidgetData> {
	match kind {
		ActionKind::Gold => fetch_gold().await.map(WidgetData::Gold),
		ActionKind::Currency => fetch_currency(settings).await.map(WidgetData::Currency),
		ActionKind::Stock => fetch_stock(settings).await.map(WidgetData::Stock),
		ActionKind::AirQuality => fetch_air_quality(settings).await.map(WidgetData::AirQuality),
		ActionKind::Weather => fetch_weather(settings).await.map(WidgetData::Weather),
		ActionKind::WorkHours => Ok(WidgetData::WorkHours),
		ActionKind::AiLimitUsage => crate::usage::dial_snapshot().await.map(WidgetData::AiUsage),
		_ => bail!("action has no scheduled data source"),
	}
}

fn number(value: Option<&Value>) -> Option<f64> {
	value.and_then(|value| value.as_f64().or_else(|| value.as_str()?.trim().parse().ok())).filter(|value| value.is_finite())
}

async fn fetch_gold() -> Result<GoldData> {
	let payload: Value = CLIENT
		.get("https://register.ylgbullion.co.th/api/price/gold")
		.send()
		.await
		.context("YLG request failed")?
		.error_for_status()
		.context("YLG returned an error")?
		.json()
		.await
		.context("invalid YLG response")?;
	let price_usd = number(payload.pointer("/spot/tin")).ok_or_else(|| anyhow!("YLG spot price is missing"))?;
	let exchange_rate = number(payload.get("exchange_sale")).unwrap_or(1.0);
	Ok(GoldData { price_usd, exchange_rate })
}

fn yahoo_price(result: &Value) -> Option<f64> {
	number(result.pointer("/meta/regularMarketPrice")).or_else(|| result.pointer("/indicators/quote/0/close")?.as_array()?.iter().rev().find_map(|value| number(Some(value))))
}

async fn yahoo_chart(symbol: &str, interval: &str, range: &str) -> Result<Value> {
	let symbol = urlencoding::encode(symbol);
	let mut last_error = None;
	let mut payload = None;
	for host in ["query1.finance.yahoo.com", "query2.finance.yahoo.com"] {
		let url = format!("https://{host}/v8/finance/chart/{symbol}?interval={interval}&range={range}");
		match CLIENT.get(url).send().await.and_then(Response::error_for_status) {
			Ok(response) => {
				payload = Some(response.json::<Value>().await.context("invalid Yahoo Finance response")?);
				break;
			}
			Err(error) => last_error = Some(anyhow::Error::from(error).context("Yahoo Finance request failed")),
		}
	}
	let payload = payload.ok_or_else(|| last_error.unwrap_or_else(|| anyhow!("Yahoo Finance request failed")))?;
	payload.pointer("/chart/result/0").cloned().ok_or_else(|| anyhow!("Yahoo Finance returned no data"))
}

async fn fetch_currency(settings: &SettingsValue) -> Result<CurrencyData> {
	let from = setting_string(settings, "from", "USD").to_uppercase();
	let to = setting_string(settings, "to", "THB").to_uppercase();
	if !from.chars().all(|character| character.is_ascii_alphabetic()) || !to.chars().all(|character| character.is_ascii_alphabetic()) {
		bail!("invalid currency pair");
	}
	let pair = format!("{from}{to}");
	let result = yahoo_chart(&format!("{pair}=X"), "1d", "1d").await?;
	let price = yahoo_price(&result).ok_or_else(|| anyhow!("currency rate is missing"))?;
	let previous = number(result.pointer("/meta/previousClose"))
		.or_else(|| number(result.pointer("/meta/chartPreviousClose")))
		.unwrap_or(price);
	let change_percent = if previous.abs() > f64::EPSILON { (price - previous) / previous * 100.0 } else { 0.0 };
	Ok(CurrencyData { pair, price, change_percent })
}

async fn fetch_stock(settings: &SettingsValue) -> Result<StockData> {
	let symbol = setting_string(settings, "symbol", "AAPL").to_uppercase();
	if symbol.len() > 24 || !symbol.chars().all(|character| character.is_ascii_alphanumeric() || ".^-=".contains(character)) {
		bail!("invalid stock symbol");
	}
	let result = yahoo_chart(&symbol, "1mo", "1mo").await?;
	let price = yahoo_price(&result).ok_or_else(|| anyhow!("stock price is missing"))?;
	let open = number(result.pointer("/meta/regularMarketOpen")).or_else(|| result.pointer("/indicators/quote/0/open")?.as_array()?.iter().find_map(|value| number(Some(value))));
	let previous = number(result.pointer("/meta/previousClose"))
		.or_else(|| number(result.pointer("/meta/chartPreviousClose")))
		.unwrap_or(price);
	let cost = setting_f64(settings, "cost").filter(|value| *value > 0.0);
	let quantity = setting_f64(settings, "qty").filter(|value| *value > 0.0);
	let change_percent = cost
		.map(|cost| (price - cost) / cost * 100.0)
		.unwrap_or_else(|| if previous.abs() > f64::EPSILON { (price - previous) / previous * 100.0 } else { 0.0 });
	let profit_loss = cost.zip(quantity).map(|(cost, quantity)| (price - cost) * quantity);
	Ok(StockData {
		symbol,
		display_name: setting_string(settings, "displayName", ""),
		price,
		open,
		change_percent,
		profit_loss,
	})
}

fn iqair_url(settings: &SettingsValue) -> Result<Url> {
	let api_key = setting_string(settings, "apiKey", "");
	if !api_key.is_empty() {
		let coordinate = |key, fallback| {
			if settings
				.get(key)
				.is_none_or(|value: &Value| value.is_null() || value.as_str().is_some_and(|text| text.trim().is_empty()))
			{
				Ok(fallback)
			} else {
				setting_f64(settings, key).context("Invalid IQAir coordinates")
			}
		};
		let latitude = coordinate("lat", 13.72)?;
		let longitude = coordinate("lon", 100.41)?;
		if !(-90.0..=90.0).contains(&latitude) || !(-180.0..=180.0).contains(&longitude) {
			bail!("Invalid IQAir coordinates");
		}
		let mut url = Url::parse("https://api.airvisual.com/v2/nearest_city")?;
		url.query_pairs_mut()
			.append_pair("lat", &latitude.to_string())
			.append_pair("lon", &longitude.to_string())
			.append_pair("key", &api_key);
		return Ok(url);
	}
	let value = setting_string(settings, "url", DEFAULT_AQI_URL);
	let url = Url::parse(&value).or_else(|_| Url::parse(&format!("https://{value}")))?;
	let host = url.host_str().unwrap_or_default().to_ascii_lowercase();
	if url.scheme() != "https" || !(host == "iqair.com" || host.ends_with(".iqair.com")) {
		bail!("only HTTPS IQAir location URLs are allowed");
	}
	Ok(url)
}

fn decode_html(value: &str) -> String {
	value.replace("&amp;", "&").replace("&#39;", "'").replace("&quot;", "\"").replace("&nbsp;", " ")
}

fn observation_aqi(value: &Value) -> Result<Option<u16>> {
	if let Some(items) = value.as_array() {
		for item in items {
			if let Some(aqi) = observation_aqi(item)? {
				return Ok(Some(aqi));
			}
		}
	}
	if value["@id"].as_str().is_some_and(|id| id.ends_with("#aqi-observation")) {
		let measurements = value["variableMeasured"].as_array().context("IQAir observation has no measurements")?;
		for measurement in measurements {
			if measurement["unitText"].as_str().is_some_and(|unit| unit.starts_with("US AQI")) {
				let number = measurement["value"].as_f64().context("IQAir AQI is not numeric")?;
				if !number.is_finite() || number.fract() != 0.0 || !(0.0..=f64::from(u16::MAX)).contains(&number) {
					bail!("Invalid IQAir AQI value");
				}
				return Ok(Some(number as u16));
			}
		}
		bail!("IQAir observation has no US AQI measurement");
	}
	if let Some(graph) = value.get("@graph") {
		return observation_aqi(graph);
	}
	Ok(None)
}

fn weather_number(regex: &Regex, html: &str) -> Result<Option<f64>> {
	regex
		.captures(html)
		.map(|capture| {
			let value: f64 = capture[1].parse().context("Invalid IQAir weather value")?;
			if !value.is_finite() {
				bail!("Invalid IQAir weather value");
			}
			Ok(value)
		})
		.transpose()
}

fn parse_air_quality(html: &str) -> Result<AirQualityData> {
	let page = html.find("</h1>").map(|start| &html[start..]).unwrap_or(html);
	let badge = AQI_STRICT.captures(page);
	let mut aqi = badge.as_ref().map(|capture| capture[2].parse::<u16>().context("Invalid IQAir badge value")).transpose()?;
	if aqi.is_none() {
		for script in AQI_SCHEMA.captures_iter(html) {
			let data: Value = serde_json::from_str(&script[1]).context("Invalid IQAir structured data")?;
			if let Some(value) = observation_aqi(&data)? {
				aqi = Some(value);
				break;
			}
		}
	}
	let aqi = aqi.context("Current IQAir US AQI card was not found")?;
	let level = badge
		.as_ref()
		.filter(|capture| capture[2].parse::<u16>().ok() == Some(aqi))
		.map(|capture| decode_html(capture[3].trim()))
		.unwrap_or_default();
	let start = badge.as_ref().and_then(|capture| capture.get(0)).map(|matched| matched.start()).or_else(|| page.find("aqi-legend-bg-"));
	let weather = start.map(|start| page[start..].split("<h2").next().unwrap_or_default()).unwrap_or_default();
	let temperature = weather_number(&AQI_TEMPERATURE, weather)?;
	let wind_kph = weather_number(&AQI_WIND, weather)?;
	let humidity = weather_number(&AQI_HUMIDITY, weather)?;
	if wind_kph.is_some_and(|value| value < 0.0) || humidity.is_some_and(|value| !(0.0..=100.0).contains(&value)) {
		bail!("Invalid IQAir wind or humidity value");
	}
	Ok(AirQualityData {
		aqi,
		level,
		temperature,
		wind_kph,
		humidity: humidity.map(|value| value as u8),
	})
}

const IQAIR_RATE_LIMIT_PAUSE: Duration = Duration::from_secs(15 * 60);
const IQAIR_CACHE_TTL: Duration = Duration::from_secs(60);

fn parse_air_quality_api(payload: &Value) -> Result<AirQualityData> {
	if payload["status"] != "success" {
		match payload["data"]["message"].as_str() {
			Some("call_limit_reached" | "too_many_requests") => {
				return Err(IqairRateLimited {
					delay: IQAIR_RATE_LIMIT_PAUSE,
					blocked: false,
				}
				.into())
			}
			Some("api_key_expired" | "incorrect_api_key" | "api_key_not_found") => bail!("IQAir API key is invalid or expired"),
			Some("feature_not_available") => bail!("IQAir API plan does not support this request"),
			_ => bail!("IQAir API returned no data; check the key and location"),
		}
	}
	let current = &payload["data"]["current"];
	let aqi = current["pollution"]["aqius"]
		.as_u64()
		.and_then(|value| u16::try_from(value).ok())
		.context("IQAir API has no valid US AQI")?;
	let weather = &current["weather"];
	let temperature = weather
		.get("tp")
		.map(|value| value.as_f64().filter(|value| value.is_finite()).context("Invalid IQAir temperature"))
		.transpose()?;
	let wind_kph = weather
		.get("ws")
		.map(|value| {
			value
				.as_f64()
				.filter(|value| value.is_finite() && *value >= 0.0 && (*value * 3.6).is_finite())
				.map(|value| value * 3.6)
				.context("Invalid IQAir wind speed")
		})
		.transpose()?;
	let humidity = weather
		.get("hu")
		.map(|value| value.as_u64().filter(|value| *value <= 100).map(|value| value as u8).context("Invalid IQAir humidity"))
		.transpose()?;
	Ok(AirQualityData {
		aqi,
		level: String::new(),
		temperature,
		wind_kph,
		humidity,
	})
}

#[derive(Debug)]
struct IqairRateLimited {
	delay: Duration,
	blocked: bool,
}

impl std::fmt::Display for IqairRateLimited {
	fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		let reason = if self.blocked {
			"IQAir blocked this client (Vercel challenge)"
		} else {
			"IQAir rate limited (HTTP 429)"
		};
		write!(f, "{reason}; retry in {} seconds", self.delay.as_secs())
	}
}

impl std::error::Error for IqairRateLimited {}

#[derive(Default)]
struct IqairRequests {
	limited_until: Option<Instant>,
	blocked: bool,
	cached: Option<(Url, Instant, AirQualityData)>,
}

// Shared across slots, refresh clicks and profile changes so they cannot bypass a server cooldown.
static IQAIR_REQUESTS: tokio::sync::Mutex<IqairRequests> = tokio::sync::Mutex::const_new(IqairRequests {
	limited_until: None,
	blocked: false,
	cached: None,
});

static IQAIR_API_REQUESTS: tokio::sync::Mutex<IqairRequests> = tokio::sync::Mutex::const_new(IqairRequests {
	limited_until: None,
	blocked: false,
	cached: None,
});

fn iqair_requests(settings: &SettingsValue) -> &'static tokio::sync::Mutex<IqairRequests> {
	if setting_string(settings, "apiKey", "").is_empty() {
		&IQAIR_REQUESTS
	} else {
		&IQAIR_API_REQUESTS
	}
}

fn iqair_retry_after(value: Option<&str>, now: SystemTime) -> Duration {
	let delay = value.and_then(|value| {
		value.trim().parse::<u64>().ok().map(Duration::from_secs).or_else(|| {
			let date = jiff::Timestamp::strptime("%a, %d %b %Y %H:%M:%S GMT %z", format!("{} +0000", value.trim())).ok()?;
			let seconds = u64::try_from(date.as_second()).ok()?;
			SystemTime::UNIX_EPOCH.checked_add(Duration::from_secs(seconds))?.duration_since(now).ok()
		})
	});
	delay.unwrap_or(IQAIR_RATE_LIMIT_PAUSE).max(Duration::from_secs(60)).min(Duration::from_secs(86_400))
}

async fn fetch_air_quality(settings: &SettingsValue) -> Result<AirQualityData> {
	let url = iqair_url(settings)?;
	let mut requests = iqair_requests(settings).lock().await;
	if let Some(remaining) = requests.limited_until.and_then(|until| until.checked_duration_since(Instant::now())) {
		return Err(IqairRateLimited {
			delay: remaining,
			blocked: requests.blocked,
		}
		.into());
	}
	if let Some((cached_url, fetched, data)) = &requests.cached
		&& cached_url == &url
		&& fetched.elapsed() < IQAIR_CACHE_TTL
	{
		return Ok(data.clone());
	}
	if !setting_string(settings, "apiKey", "").is_empty() {
		let path = crate::store::Store::default_root()?.join("iqair-quota.json");
		let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).context("Invalid clock; IQAir requests paused")?.as_secs();
		if let Some(wait) = tokio::task::spawn_blocking(move || super::iqair_quota::reserve(&path, now))
			.await
			.context("IQAir quota task failed")??
		{
			return Err(super::iqair_quota::Limited(wait).into());
		}
	}
	let response = CLIENT
		.get(url.clone())
		.header(
			reqwest::header::USER_AGENT,
			"Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/138.0.0.0 Safari/537.36",
		)
		.header(
			reqwest::header::ACCEPT,
			"text/html,application/xhtml+xml,application/xml;q=0.9,image/avif,image/webp,image/apng,*/*;q=0.8,application/signed-exchange;v=b3;q=0.7",
		)
		.header(reqwest::header::ACCEPT_LANGUAGE, "en-US,en;q=0.9,th;q=0.8")
		.header("sec-ch-ua", "\"Not)A;Brand\";v=\"8\", \"Chromium\";v=\"138\", \"Google Chrome\";v=\"138\"")
		.header("sec-ch-ua-mobile", "?0")
		.header("sec-ch-ua-platform", "\"Windows\"")
		.header("sec-fetch-dest", "document")
		.header("sec-fetch-mode", "navigate")
		.header("sec-fetch-site", "none")
		.header("sec-fetch-user", "?1")
		.header("upgrade-insecure-requests", "1")
		.send()
		.await
		.map_err(reqwest::Error::without_url)
		.context("IQAir request failed")?;
	let blocked = response.headers().get("x-vercel-mitigated").is_some_and(|value| value == "challenge");
	if blocked || response.status() == reqwest::StatusCode::TOO_MANY_REQUESTS {
		let delay = iqair_retry_after(response.headers().get(reqwest::header::RETRY_AFTER).and_then(|value| value.to_str().ok()), SystemTime::now());
		requests.limited_until = Some(Instant::now() + delay);
		requests.blocked = blocked;
		requests.cached = None;
		return Err(IqairRateLimited { delay, blocked }.into());
	}
	let parsed = if setting_string(settings, "apiKey", "").is_empty() {
		let response = response.error_for_status().map_err(reqwest::Error::without_url).context("IQAir returned an error")?;
		parse_air_quality(&response.text().await.map_err(reqwest::Error::without_url).context("Invalid IQAir response")?)
	} else {
		let status = response.status();
		let parsed = parse_air_quality_api(&response.json::<Value>().await.map_err(reqwest::Error::without_url).context("Invalid IQAir API response")?);
		if parsed.is_ok() && !status.is_success() {
			bail!("IQAir API returned HTTP {status}");
		}
		parsed
	};
	let data = match parsed {
		Ok(data) => data,
		Err(error) => {
			if let Some(limited) = error.downcast_ref::<IqairRateLimited>() {
				requests.limited_until = Some(Instant::now() + limited.delay);
				requests.blocked = false;
				requests.cached = None;
			}
			return Err(error);
		}
	};
	requests.limited_until = None;
	requests.blocked = false;
	requests.cached = Some((url, Instant::now(), data.clone()));
	if !setting_string(settings, "apiKey", "").is_empty() {
		log::info!(
			"IQAir API refreshed: US AQI {}, temperature {:?} C, wind {:?} km/h, humidity {:?}%",
			data.aqi,
			data.temperature,
			data.wind_kph,
			data.humidity
		);
	}
	Ok(data)
}

async fn fetch_weather(settings: &SettingsValue) -> Result<WeatherData> {
	let latitude = setting_f64(settings, "lat").unwrap_or(13.72).clamp(-90.0, 90.0);
	let longitude = setting_f64(settings, "lon").unwrap_or(100.41).clamp(-180.0, 180.0);
	let payload: Value = CLIENT
		.get("https://api.open-meteo.com/v1/forecast")
		.query(&[
			("latitude", latitude.to_string()),
			("longitude", longitude.to_string()),
			("current", "temperature_2m,apparent_temperature,weather_code,is_day,wind_speed_10m".to_owned()),
			("hourly", "precipitation_probability".to_owned()),
			("timeformat", "unixtime".to_owned()),
			("wind_speed_unit", "kmh".to_owned()),
			("timezone", "auto".to_owned()),
			("forecast_days", "1".to_owned()),
		])
		.send()
		.await
		.context("Open-Meteo request failed")?
		.error_for_status()
		.context("Open-Meteo returned an error")?
		.json()
		.await
		.context("invalid Open-Meteo response")?;
	parse_weather(&payload)
}

fn parse_weather(payload: &Value) -> Result<WeatherData> {
	let current = payload.get("current").ok_or_else(|| anyhow!("weather data is missing"))?;
	let rain = (|| {
		let now = current.get("time")?.as_i64()?;
		let times = payload.pointer("/hourly/time")?.as_array()?;
		let index = times.iter().position(|time| time.as_i64().is_some_and(|time| now >= time && now.saturating_sub(time) < 3600))?;
		number(payload.pointer("/hourly/precipitation_probability")?.get(index)).filter(|value| (0.0..=100.0).contains(value))
	})();
	Ok(WeatherData {
		temperature: number(current.get("temperature_2m")).ok_or_else(|| anyhow!("temperature is missing"))?.round() as i16,
		apparent: number(current.get("apparent_temperature")).unwrap_or_default().round() as i16,
		wind_kph: number(current.get("wind_speed_10m")).filter(|value| *value >= 0.0),
		code: number(current.get("weather_code")).unwrap_or_default() as u8,
		is_day: number(current.get("is_day")).unwrap_or(1.0) == 1.0,
		precipitation: rain.map(|value| value.round() as u8),
	})
}

#[cfg(test)]
mod tests {
	use super::*;

	#[tokio::test]
	async fn transport_failures_are_skippable_but_bad_settings_are_not() {
		let refused = CLIENT.get("http://127.0.0.1:1/").send().await.expect_err("a closed port must not answer");
		let refused = Failure::from(anyhow::Error::from(refused).context("request failed"));
		assert!(refused.unreachable);

		let rejected = fetch_currency(&serde_json::json!({ "from": "US1", "to": "THB" }))
			.await
			.expect_err("a non-alphabetic currency must be rejected before any request");
		assert!(!Failure::from(rejected).unreachable);
	}

	#[test]
	fn parses_community_api_readings_and_rejects_invalid_data() {
		let payload = serde_json::json!({ "status": "success", "data": { "current": {
			"pollution": { "aqius": 66, "mainus": "p2", "aqicn": 25 },
			"weather": { "tp": 31, "ws": 3.06, "hu": 51 }
		} } });
		let parsed = parse_air_quality_api(&payload).unwrap();
		assert_eq!(parsed.aqi, 66);
		assert_eq!(parsed.temperature, Some(31.0));
		assert_eq!(parsed.humidity, Some(51));
		assert!((parsed.wind_kph.unwrap() - 11.016).abs() < 0.001);
		for (path, value) in [
			("/data/current/pollution/aqius", serde_json::json!(-1)),
			("/data/current/weather/hu", serde_json::json!(101)),
			("/data/current/weather/ws", serde_json::json!(-1)),
		] {
			let mut invalid = payload.clone();
			*invalid.pointer_mut(path).unwrap() = value;
			assert!(parse_air_quality_api(&invalid).is_err());
		}
		let quota = serde_json::json!({ "status": "fail", "data": { "message": "call_limit_reached" } });
		assert_eq!(Failure::from(parse_air_quality_api(&quota).unwrap_err()).retry_after, Some(IQAIR_RATE_LIMIT_PAUSE));
	}

	#[test]
	fn iqair_rate_limits_preserve_the_retry_deadline() {
		let now = SystemTime::UNIX_EPOCH + Duration::from_secs(1_445_412_480);
		for (header, seconds) in [(None, 900), (Some("120"), 120), (Some("Wed, 21 Oct 2015 07:30:00 GMT"), 120), (Some("invalid"), 900), (Some("0"), 60)] {
			let delay = iqair_retry_after(header, now);
			assert_eq!(delay.as_secs(), seconds, "header {header:?}");
			let failure = Failure::from(anyhow::Error::new(IqairRateLimited { delay, blocked: false }));
			assert_eq!(failure.retry_after, Some(delay));
			assert!(!failure.blocked);
		}
	}

	#[test]
	fn iqair_challenges_are_distinct_from_rate_limits() {
		let error = anyhow::Error::new(IqairRateLimited {
			delay: Duration::from_secs(900),
			blocked: true,
		})
		.context("refresh failed");
		let failure = Failure::from(error);
		assert!(failure.blocked);
		assert_eq!(failure.retry_after, Some(Duration::from_secs(900)));
		assert!(failure.message.contains("Vercel challenge"));
	}

	#[tokio::test]
	async fn website_challenge_does_not_pause_api_requests() {
		let website = iqair_requests(&serde_json::json!({}));
		let api = iqair_requests(&serde_json::json!({ "apiKey": "test-key" }));
		let mut website = website.lock().await;
		website.limited_until = Some(Instant::now() + Duration::from_secs(900));
		website.blocked = true;
		let api = api.try_lock().expect("the API must not share the website request lock");
		assert!(api.limited_until.is_none());
		assert!(!api.blocked);
		website.limited_until = None;
		website.blocked = false;
	}

	#[test]
	fn parses_the_iqair_badge_shape_used_by_the_source_widget() {
		let legacy = r#"<div class="x aqi-legend-bg-green"><p>42</p><span>US AQI</span></div><p class="font-body-l-medium">Good</p>"#;
		let current = r#"<h1>Air quality</h1><div class="aqi-legend-bg-yellow"><p>70<!-- -->*</p><span>US AQI⁺</span></div><p class="font-body-l-medium min-w-0">Moderate</p><img alt="weather condition icon"/><p>30<!-- -->°</p><img alt="wind direction icon"/><p>14 km/h</p><img alt="weather humid icon"/><p>57 %</p><h2>Hourly forecast</h2><img alt="weather condition icon"/><p>99°</p>"#;
		let schema = r##"<p>999</p><span>US AQI</span><script type="application/ld+json">{"@graph":[{"@id":"https://www.iqair.com/example/#aqi-observation","variableMeasured":[{"unitText":"US AQI⁺","value":70},{"unitText":"µg/m³","value":19.3}]}]}</script>"##;
		for (html, aqi, level, weather) in [
			(legacy, 42, "Good", (None, None, None)),
			(current, 70, "Moderate", (Some(30.0), Some(14.0), Some(57))),
			(schema, 70, "", (None, None, None)),
		] {
			let parsed = parse_air_quality(html).unwrap();
			assert_eq!((parsed.aqi, parsed.level.as_str()), (aqi, level));
			assert_eq!((parsed.temperature, parsed.wind_kph, parsed.humidity), weather);
		}
	}

	#[test]
	fn rejects_unrelated_page_numbers_and_invalid_humidity() {
		for html in [
			r#"<p>999</p><span>US AQI</span><h2>Hourly forecast</h2><p>70</p>"#,
			r#"<div class="aqi-legend-bg-yellow"><p>70*</p><span>US AQI⁺</span></div><p class="font-body-l-medium">Moderate</p><img alt="weather humid icon"/><p>101 %</p>"#,
		] {
			assert!(parse_air_quality(html).is_err());
		}
	}
}
