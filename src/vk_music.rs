//! VK Music API client and private credential storage.
//!
//! The user's VK token is read from receiver-state/vk-token (mode 0600) and is
//! never included in status output or diagnostic reports.

use crate::vk_parser::{mix_parameters, parse_track, parse_tracks};
use reqwest::{Client, Url};
use serde::Deserialize;
use std::{
    fs,
    io::{self, Read, Write},
    os::unix::fs::{OpenOptionsExt, PermissionsExt},
    path::Path,
    time::Duration,
};

const API: &str = "https://api.vk.com/method/";
// Match vkpymusic's API version and baseline parameters. VK returns 1117 for
// this mobile token with newer API versions although v5.131 works for audio.
const API_VERSION: &str = "5.131";
pub const USER_AGENT: &str = "VKAndroidApp/4.13.1-1206 (Android 4.4.3; SDK 19; armeabi; ; ru)";

pub use crate::vk_parser::Track;

#[derive(Deserialize)]
struct Envelope {
    response: Option<serde_json::Value>,
    error: Option<ApiError>,
}
#[derive(Deserialize)]
struct ApiError {
    error_msg: String,
}
pub struct VkMusic {
    http: Client,
    token: String,
}
impl VkMusic {
    pub fn from_state_dir(state_dir: &Path) -> io::Result<Self> {
        let token_path = state_dir.join("vk-token");
        let token = fs::read_to_string(&token_path).map_err(|e| {
            io::Error::new(
                e.kind(),
                format!("VK token is not configured at {}", token_path.display()),
            )
        })?;
        let token = token.trim().to_owned();
        if token.len() < 24 || token.len() > 4096 || token.chars().any(char::is_whitespace) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Invalid VK token file",
            ));
        }
        let mut permissions = fs::metadata(&token_path)?.permissions();
        permissions.set_mode(0o600);
        fs::set_permissions(&token_path, permissions)?;
        let http = Client::builder()
            .user_agent(USER_AGENT)
            .timeout(Duration::from_secs(25))
            .build()
            .map_err(io::Error::other)?;
        Ok(Self { http, token })
    }

    async fn call(
        &self,
        method: &str,
        args: &[(&str, String)],
    ) -> Result<serde_json::Value, String> {
        let mut url = Url::parse(&format!("{API}{method}")).map_err(|e| e.to_string())?;
        {
            let mut query = url.query_pairs_mut();
            query.append_pair("access_token", &self.token);
            query.append_pair("v", API_VERSION);
            query.append_pair("https", "1");
            query.append_pair("lang", "ru");
            query.append_pair("extended", "1");
            for (key, value) in args {
                query.append_pair(key, value);
            }
        }
        let response = self
            .http
            .get(url)
            .send()
            .await
            // reqwest includes the full URL in errors, and the VK token is a query
            // parameter required by this API. Strip the URL before persisting errors.
            .map_err(|e| format!("VK request: {}", e.without_url()))?;
        let envelope: Envelope = response
            .error_for_status()
            .map_err(|e| format!("VK HTTP: {}", e.without_url()))?
            .json()
            .await
            .map_err(|e| format!("VK response: {}", e.without_url()))?;
        if let Some(error) = envelope.error {
            return Err(format!("VK API: {}", error.error_msg));
        }
        envelope
            .response
            .ok_or_else(|| "VK returned an empty response".into())
    }

    pub async fn search(&self, query: &str, count: usize) -> Result<Vec<Track>, String> {
        let value = self
            .call(
                "audio.search",
                &[
                    ("q", query.to_owned()),
                    ("count", count.clamp(1, 100).to_string()),
                ],
            )
            .await?;
        parse_tracks(value).map_err(|e| format!("VK audio search: {e}"))
    }

    pub async fn my_wave(&self, count: usize) -> Result<Vec<Track>, String> {
        let parameters = mix_parameters(count);
        let value = self.call("audio.getRecommendations", &parameters).await?;
        parse_tracks(value).map_err(|e| format!("VK Mix recommendations: {e}"))
    }

    pub async fn like(&self, track: &Track) -> Result<(), String> {
        let mut args = vec![
            ("owner_id", track.owner_id.to_string()),
            ("audio_id", track.id.to_string()),
        ];
        if !track.access_key.is_empty() {
            args.push(("access_key", track.access_key.clone()));
        }
        self.call("audio.add", &args).await.map(|_| ())
    }

    pub async fn by_id(&self, owner_id: i64, audio_id: u64) -> Result<Track, String> {
        let value = self
            .call(
                "audio.getById",
                &[("audios", format!("{owner_id}_{audio_id}"))],
            )
            .await?;
        let item = value
            .as_array()
            .and_then(|items| items.first())
            .cloned()
            .unwrap_or(value);
        parse_track(item)
    }
}

/// Stores a replacement token without ever putting it in argv or terminal echo.
pub fn store_token(state_dir: &Path) -> io::Result<()> {
    use std::io::IsTerminal;
    if io::stdin().is_terminal() {
        return Err(io::Error::other(
            "Pass the token through stdin from a private file: vkstation --vk-token < token.txt",
        ));
    }
    let mut token = String::new();
    io::stdin().take(4097).read_to_string(&mut token)?;
    let token = token.trim();
    if token.len() < 24 || token.len() > 4096 || token.chars().any(char::is_whitespace) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Invalid VK token",
        ));
    }
    fs::create_dir_all(state_dir)?;
    fs::set_permissions(state_dir, fs::Permissions::from_mode(0o700))?;
    let temp = state_dir.join(format!(".vk-token-{}", uuid::Uuid::new_v4()));
    let result = (|| {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temp)?;
        writeln!(file, "{token}")?;
        file.sync_all()?;
        fs::rename(&temp, state_dir.join("vk-token"))
    })();
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
}
