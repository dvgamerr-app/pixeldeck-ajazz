//! IQAir artwork selected from the WMO weather code supplied by Open-Meteo.

pub(super) fn icon(code: u8, is_day: bool) -> &'static str {
	match (code, is_day) {
		(0, true) => include_str!("../../../../assets/icons/weather/ic-weather-01d.svg"),
		(0, false) => include_str!("../../../../assets/icons/weather/ic-weather-01n.svg"),
		(1, true) => include_str!("../../../../assets/icons/weather/ic-weather-02d.svg"),
		(1, false) => include_str!("../../../../assets/icons/weather/ic-weather-02n.svg"),
		(2, _) => include_str!("../../../../assets/icons/weather/ic-weather-03d.svg"),
		(3, _) => include_str!("../../../../assets/icons/weather/ic-weather-04d.svg"),
		(45 | 48, _) => include_str!("../../../../assets/icons/weather/ic-weather-50d.svg"),
		(51..=67, true) => include_str!("../../../../assets/icons/weather/ic-weather-10d.svg"),
		(51..=67, false) => include_str!("../../../../assets/icons/weather/ic-weather-10n.svg"),
		(71..=77 | 85 | 86, _) => include_str!("../../../../assets/icons/weather/ic-weather-13d.svg"),
		(80..=82, _) => include_str!("../../../../assets/icons/weather/ic-weather-09d.svg"),
		(95..=99, _) => include_str!("../../../../assets/icons/weather/ic-weather-11d.svg"),
		_ => include_str!("../../../../assets/icons/weather/ic-weather-03d.svg"),
	}
}
