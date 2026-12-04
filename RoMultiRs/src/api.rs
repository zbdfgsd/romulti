use crate::http;
use serde_json::Value;
use std::time::{SystemTime, UNIX_EPOCH};

const AUTH_TICKET_ENDPOINT: &str = "https://auth.roblox.com/v1/authentication-ticket";
const PROFILE_ENDPOINT: &str = "https://users.roblox.com/v1/users/authenticated";
const PLACE_LAUNCHER: &str = "https://assetgame.roblox.com/game/PlaceLauncher.ashx";

#[derive(Debug)]
pub enum RobloxError {
    Expired,
    Limited,
    Msg(String),
}

impl std::fmt::Display for RobloxError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RobloxError::Expired => write!(
                f,
                "Your account session has expired. Remove the account and add it again."
            ),
            RobloxError::Limited => write!(
                f,
                "Roblox temporarily limited this session (403). Wait a couple of minutes or re-login the account."
            ),
            RobloxError::Msg(m) => write!(f, "{m}"),
        }
    }
}

impl From<String> for RobloxError {
    fn from(s: String) -> Self {
        RobloxError::Msg(s)
    }
}

pub struct Profile {
    pub user_id: i64,
    pub name: String,
    pub display_name: String,
}

pub fn get_profile(cookie: &str) -> Result<Profile, RobloxError> {
    let cookie_header = format!(".ROBLOSECURITY={cookie}");
    let resp = http::request(
        "GET",
        PROFILE_ENDPOINT,
        &[("Cookie".to_string(), cookie_header)],
        None,
        10_000,
    )?;
    if resp.status == 401 {
        return Err(RobloxError::Expired);
    }
    if resp.status / 100 != 2 {
        return Err(RobloxError::Msg(format!("Profile: HTTP {}", resp.status)));
    }
    let v: Value = serde_json::from_slice(&resp.body).map_err(|e| format!("profile json: {e}"))?;
    let user_id = v["id"].as_i64().ok_or_else(|| "profile: no id".to_string())?;
    let name = v["name"].as_str().unwrap_or("").to_string();
    let display_name = v["displayName"].as_str().unwrap_or("").to_string();
    Ok(Profile {
        user_id,
        name: name.clone(),
        display_name: if display_name.is_empty() { name } else { display_name },
    })
}

fn post_ticket(cookie: &str, csrf: Option<&str>) -> Result<http::Response, RobloxError> {
    let mut headers = vec![
        ("Cookie".to_string(), format!(".ROBLOSECURITY={cookie}")),
        ("Referer".to_string(), "https://www.roblox.com/".to_string()),
        ("Content-Type".to_string(), "application/json".to_string()),
    ];
    if let Some(token) = csrf {
        headers.push(("X-CSRF-TOKEN".to_string(), token.to_string()));
    }
    http::request("POST", AUTH_TICKET_ENDPOINT, &headers, Some(b"{}"), 12_000).map_err(RobloxError::Msg)
}

pub fn get_auth_ticket(cookie: &str) -> Result<String, RobloxError> {
    let first = post_ticket(cookie, None)?;
    if first.status == 401 {
        return Err(RobloxError::Expired);
    }
    let csrf = first
        .header("x-csrf-token")
        .map(str::to_string)
        .ok_or_else(|| {
            RobloxError::Msg(format!(
                "Roblox didn't return an X-CSRF-TOKEN (code {}). Check your internet.",
                first.status
            ))
        })?;

    let mut final_resp = post_ticket(cookie, Some(&csrf))?;
    if final_resp.status == 401 {
        return Err(RobloxError::Expired);
    }
    if final_resp.status == 403 {
        let rotated = final_resp.header("x-csrf-token").map(str::to_string);
        match rotated {
            Some(token) if token != csrf => {
                final_resp = post_ticket(cookie, Some(&token))?;
                if final_resp.status == 401 {
                    return Err(RobloxError::Expired);
                }
                if final_resp.status == 403 {
                    return Err(RobloxError::Limited);
                }
            }
            _ => return Err(RobloxError::Limited),
        }
    }
    if final_resp.status / 100 != 2 {
        return Err(RobloxError::Msg(format!(
            "Roblox auth-ticket: error {}.",
            final_resp.status
        )));
    }
    final_resp
        .header("rbx-authentication-ticket")
        .map(str::to_string)
        .ok_or_else(|| RobloxError::Msg("Roblox didn't return an auth ticket (empty header).".into()))
}

pub fn get_avatar_url(user_id: i64) -> Option<String> {
    for host in [
        "https://thumbnails.roblox.com/v1/users/avatar-headshot",
        "https://thumbnails.roproxy.com/v1/users/avatar-headshot",
    ] {
        let url = format!("{host}?userIds={user_id}&size=150x150&format=Png&isCircular=false");
        let Ok(resp) = http::request("GET", &url, &[], None, 8_000) else { continue };
        if resp.status / 100 != 2 {
            continue;
        }
        let Ok(v) = serde_json::from_slice::<Value>(&resp.body) else { continue };
        if let Some(img) = v["data"][0]["imageUrl"].as_str() {
            if !img.is_empty() {
                return Some(img.to_string());
            }
        }
    }
    None
}

pub fn fetch_image(url: &str) -> Option<Vec<u8>> {
    if let Ok(resp) = http::request("GET", url, &[], None, 10_000) {
        if resp.status / 100 == 2 && resp.body.len() > 100 {
            return Some(resp.body);
        }
    }
    let without_scheme = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .unwrap_or(url);
    let mirror = format!("https://images.weserv.nl/?url={}", escape_data(without_scheme));
    if let Ok(resp) = http::request("GET", &mirror, &[], None, 12_000) {
        if resp.status / 100 == 2 && resp.body.len() > 100 {
            return Some(resp.body);
        }
    }
    None
}

pub struct ParsedTarget {
    pub place_id: Option<i64>,
    pub private_code: Option<String>,
}

pub fn parse_target(input: &str) -> ParsedTarget {
    let low = input.to_lowercase();
    let mut code: Option<String> = None;
    if let Some(i) = low.find("privateserverlinkcode=") {
        let rest = &input[i + "privateserverlinkcode=".len()..];
        let code_text: String = rest
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
            .collect();
        if !code_text.is_empty() {
            code = Some(code_text);
        }
    }
    let mut place: Option<i64> = None;
    for marker in ["roblox.com/games/", "placeid="] {
        if let Some(i) = low.find(marker) {
            let rest = &low[i + marker.len()..];
            let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
            if let Ok(v) = digits.parse::<i64>() {
                if v > 0 {
                    place = Some(v);
                    break;
                }
            }
        }
    }
    if place.is_none() {
        if let Ok(v) = input.trim().parse::<i64>() {
            if v > 0 {
                place = Some(v);
            }
        }
    }
    ParsedTarget { place_id: place, private_code: code }
}

fn escape_data(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 2);
    for b in s.as_bytes() {
        match *b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(*b as char),
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}

pub fn new_browser_tracker_id() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0x9E3779B97F4A7C15);
    let mut x = nanos ^ 0x2545F4914F6CDD1D;
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    (1_000_000_000_000u64 + x % 8_999_999_999_999u64).to_string()
}

pub fn now_millis() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

pub fn now_utc_iso() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    utc_iso_at_secs(secs)
}

pub fn utc_iso_at_secs(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let (h, m, s) = (rem / 3600, (rem % 3600) / 60, rem % 60);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let mo = if mp < 10 { mp + 3 } else { mp - 9 };
    let yr = if mo <= 2 { y + 1 } else { y };
    format!("{yr:04}-{mo:02}-{d:02}T{h:02}:{m:02}:{s:02}Z")
}

pub fn build_play_uri(ticket: &str, target: &ParsedTarget, browser_tracker_id: &str) -> String {
    let place_id = target.place_id.unwrap_or(0);
    let launcher_url = match (&target.private_code, target.place_id) {
        (Some(code), Some(place)) => format!(
            "{PLACE_LAUNCHER}?request=RequestPrivateGame&browserTrackerId={browser_tracker_id}&placeId={place}&linkCode={}",
            escape_data(code)
        ),
        _ => format!(
            "{PLACE_LAUNCHER}?request=RequestGame&browserTrackerId={browser_tracker_id}&placeId={place_id}&isPlayTogetherGame=false"
        ),
    };
    format!(
        "roblox-player:1+launchmode:play+gameinfo:{ticket}+launchtime:{}+placelauncherurl:{}+browsertrackerid:{browser_tracker_id}+robloxLocale:en_us+gameLocale:en_us",
        now_millis(),
        escape_data(&launcher_url)
    )
}

pub fn build_app_uri(ticket: &str, browser_tracker_id: &str) -> String {
    format!(
        "roblox-player:1+launchmode:app+gameinfo:{ticket}+launchtime:{}+browsertrackerid:{browser_tracker_id}+robloxLocale:en_us+gameLocale:en_us",
        now_millis()
    )
}

pub fn extract_cookie(raw: &str) -> String {
    let trimmed = raw.trim().trim_matches('"').trim().to_string();
    let low = trimmed.to_lowercase();
    if let Some(i) = low.find(".roblosecurity=") {
        let rest = &trimmed[i + ".roblosecurity=".len()..];
        let token: String = rest
            .chars()
            .take_while(|c| !c.is_whitespace() && *c != ';')
            .collect();
        return token.trim().to_string();
    }
    trimmed
}

pub fn date_key_label(days_ago: i64) -> (String, String) {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
        - days_ago * 86_400;
    let iso = utc_iso_at_secs(secs);
    let key = iso[..10].to_string();
    let label = format!("{}.{}", &iso[8..10], &iso[5..7]);
    (key, label)
}
