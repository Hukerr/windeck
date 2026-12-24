//! A single, explicitly requested weather lookup. Reuse the monitor's bounded
//! HTTPS transport without enabling it, saving an IP or returning one to JS.
use super::{validate_public_ip_str, winhttp_https_get_no_redirect};
use crate::core::error::{AppError, AppResult};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Source {
    Ipip,
    Ipsb,
}

#[derive(Serialize, Debug)]
pub(crate) struct CityHint {
    country: String,
    region: String,
    city: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    center: Option<[f64; 2]>,
}

fn label(value: &Value) -> String {
    let text = value.as_str().unwrap_or_default().trim();
    if text.chars().count() > 64 || text.chars().any(char::is_control) {
        return String::new();
    }
    text.to_owned()
}

fn parse(source: Source, bytes: &[u8]) -> Option<CityHint> {
    let json: Value = serde_json::from_slice(bytes).ok()?;
    let hint = match source {
        Source::Ipip => {
            let data = &json["data"];
            validate_public_ip_str(data["ip"].as_str()?)?;
            // Keep empty fields in place. The last field can be an ISP, never a city.
            let fields = &data["location"];
            CityHint {
                country: label(&fields[0]),
                region: label(&fields[1]),
                city: label(&fields[2]),
                center: None,
            }
        }
        Source::Ipsb => {
            validate_public_ip_str(json["ip"].as_str()?)?;
            let center = json["latitude"]
                .as_f64()
                .zip(json["longitude"].as_f64())
                .filter(|(lat, lon)| {
                    lat.abs() <= 90. && lon.abs() <= 180. && (*lat != 0. || *lon != 0.)
                })
                .map(|(lat, lon)| [lat, lon].map(|x| (x * 100.).round() / 100.));
            CityHint {
                country: label(&json["country_code"]),
                region: label(&json["region"]),
                city: label(&json["city"]),
                center,
            }
        }
    };
    (!hint.country.is_empty() && (!hint.city.is_empty() || !hint.region.is_empty())).then_some(hint)
}

fn lookup(source: Source) -> AppResult<Option<CityHint>> {
    let (host, path) = match source {
        Source::Ipip => ("myip.ipip.net", "/json"),
        Source::Ipsb => ("api-ipv4.ip.sb", "/geoip"),
    };
    let bytes = winhttp_https_get_no_redirect(host, path, 2800, None)?;
    Ok(parse(source, &bytes))
}

#[tauri::command]
pub(crate) async fn locate_weather_city(source: Source) -> AppResult<Option<CityHint>> {
    tauri::async_runtime::spawn_blocking(move || lookup(source))
        .await
        .map_err(|_| AppError::System("城市定位未完成".into()))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weather_lookup_does_not_expose_ip_or_promote_an_isp_to_city() {
        let bytes = r#"{"data":{"ip":"203.0.113.4","location":["中国","山东省","","","运营商"]}}"#;
        let hint = parse(Source::Ipip, bytes.as_bytes()).unwrap();
        assert_eq!(
            serde_json::to_value(hint).unwrap(),
            serde_json::json!({"country":"中国","region":"山东省","city":""})
        );
        let coords = br#"{"ip":"203.0.113.5","latitude":31.23123,"longitude":121.48891,"country_code":"CN","region":"Shanghai","city":"Shanghai"}"#;
        let hint = parse(Source::Ipsb, coords).unwrap();
        assert_eq!(hint.center, Some([31.23, 121.49]));
        assert_eq!(hint.city, "Shanghai");
        assert!(parse(
            Source::Ipsb,
            br#"{"ip":"127.0.0.1","city":"Rome","country_code":"IT"}"#
        )
        .is_none());
        assert!(parse(Source::Ipip, b"<html>").is_none());
        assert!(parse(
            Source::Ipip,
            br#"{"data":{"ip":"203.0.113.4","location":["CN","","","","ISP"]}}"#
        )
        .is_none());
    }

    #[test]
    #[ignore = "contacts public IP services, never prints the IP or location"]
    fn weather_city_live_probe() {
        for source in [Source::Ipip, Source::Ipsb] {
            let hint = lookup(source).unwrap().unwrap();
            assert!(!hint.country.is_empty());
            assert!(!hint.city.is_empty() || !hint.region.is_empty());
        }
    }
}
