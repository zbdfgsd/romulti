use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;

#[derive(Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "PascalCase", default)]
pub struct AccountEntry {
    pub user_id: i64,
    pub user_name: String,
    pub display_name: String,
    pub avatar_url: Option<String>,
    pub nickname: Option<String>,
    pub target: Option<String>,
    pub group_id: i64,
    pub cookie_blob: String,
    pub play_seconds: i64,
    pub place_seconds: HashMap<i64, i64>,
    pub day_seconds: HashMap<String, i64>,
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

#[derive(Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "PascalCase", default)]
pub struct AccountGroup {
    pub id: i64,
    pub name: String,
    pub tag: String,
    pub shared_target: String,
}

#[derive(Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "PascalCase", default)]
pub struct GamePreset {
    pub name: String,
    pub place_id: i64,
}

fn default_theme() -> String {
    "midnight".into()
}
fn default_true() -> bool {
    true
}
fn default_tracking_minutes() -> i64 {
    5
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct LauncherSettings {
    #[serde(default = "default_theme")]
    pub theme_id: String,
    pub custom_client_dir: String,
    pub last_place_input: String,
    pub anti_afk: bool,
    #[serde(default = "default_true")]
    pub sound_enabled: bool,
    pub sound_pack: i64,
    pub bypass_profile: i64,
    pub auto_start_bypass: bool,
    pub tracking_enabled: bool,
    #[serde(default = "default_tracking_minutes")]
    pub tracking_minutes: i64,
    pub discord_webhook: String,
    pub groups: Vec<AccountGroup>,
    pub games: Vec<GamePreset>,
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

impl Default for LauncherSettings {
    fn default() -> Self {
        Self {
            theme_id: default_theme(),
            custom_client_dir: String::new(),
            last_place_input: String::new(),
            anti_afk: false,
            sound_enabled: true,
            sound_pack: 0,
            bypass_profile: 0,
            auto_start_bypass: false,
            tracking_enabled: false,
            tracking_minutes: 5,
            discord_webhook: String::new(),
            groups: Vec::new(),
            games: Vec::new(),
            extra: serde_json::Map::new(),
        }
    }
}

pub fn data_dir() -> PathBuf {
    let base = std::env::var("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|_| std::env::temp_dir());
    base.join("RoMulti")
}

pub fn local_appdata() -> PathBuf {
    std::env::var("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|_| std::env::temp_dir())
}

fn accounts_file() -> PathBuf {
    data_dir().join("accounts.json")
}

fn save_text_atomically(path: &PathBuf, text: &str) -> Result<(), String> {
    let temporary = path.with_extension(format!("{}.tmp", std::process::id()));

    std::fs::write(&temporary, text).map_err(|error| {
        format!(
            "save temporary file {}: {error}",
            temporary.display()
        )
    })?;

    if let Err(error) = std::fs::rename(&temporary, path) {
        let _ = std::fs::remove_file(&temporary);
        return Err(format!(
            "replace {}: {error}",
            path.display()
        ));
    }

    Ok(())
}

fn settings_file() -> PathBuf {
    data_dir().join("settings.json")
}

pub fn load_accounts() -> Vec<AccountEntry> {
    let Ok(text) = std::fs::read_to_string(accounts_file()) else { return Vec::new() };
    match serde_json::from_str(&text) {
        Ok(v) => v,
        Err(_) => {
            // Keep the damaged file around instead of silently overwriting it
            // on the next save, so the user's data can still be recovered.
            let _ = std::fs::write(accounts_file().with_extension("json.corrupt"), &text);
            Vec::new()
        }
    }
}

pub fn save_accounts(accounts: &[AccountEntry]) -> Result<(), String> {
    let _ = std::fs::create_dir_all(data_dir());
    let text = serde_json::to_string_pretty(accounts).map_err(|e| e.to_string())?;
    save_text_atomically(&accounts_file(), &text)
}

pub fn load_settings() -> LauncherSettings {
    let Ok(text) = std::fs::read_to_string(settings_file()) else { return LauncherSettings::default() };
    match serde_json::from_str(&text) {
        Ok(v) => v,
        Err(_) => {
            // Preserve the damaged file so nothing is silently lost.
            let _ = std::fs::write(settings_file().with_extension("json.corrupt"), &text);
            LauncherSettings::default()
        }
    }
}

pub fn save_settings(settings: &LauncherSettings) -> Result<(), String> {
    let _ = std::fs::create_dir_all(data_dir());
    let text = serde_json::to_string_pretty(settings).map_err(|e| e.to_string())?;
    save_text_atomically(&settings_file(), &text)
}

pub fn avatar_path(user_id: i64) -> PathBuf {
    data_dir().join("avatars").join(format!("{user_id}.png"))
}

pub fn today_key() -> String {
    crate::api::now_utc_iso()[..10].to_string()
}
