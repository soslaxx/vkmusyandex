//! VK audio response types and parsing, kept separate from Station and HTTP code.

use serde::{Deserialize, Deserializer, Serialize};

fn null_string<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: Deserializer<'de>,
{
    Ok(Option::<String>::deserialize(deserializer)?.unwrap_or_default())
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Track {
    pub owner_id: i64,
    pub id: u64,
    #[serde(default, deserialize_with = "null_string")]
    pub artist: String,
    #[serde(default, deserialize_with = "null_string")]
    pub title: String,
    pub duration: u32,
    #[serde(default, deserialize_with = "null_string")]
    pub url: String,
    #[serde(default, deserialize_with = "null_string")]
    pub access_key: String,
}
impl Track {
    pub fn label(&self) -> String {
        format!("{} — {}", self.artist, self.title)
    }
    pub fn stable_id(&self) -> String {
        format!("vk:{}_{}", self.owner_id, self.id)
    }
    pub fn link(&self) -> String {
        format!("https://vk.com/audio{}_{}", self.owner_id, self.id)
    }
}

#[derive(Deserialize)]
struct AudioList {
    #[serde(default)]
    items: Vec<Track>,
}

/// VK's legacy audio methods can return `[total_count, track, ...]`; newer
/// responses commonly return `{count, items:[...]}`. Also accept a plain array.
pub fn parse_tracks(value: serde_json::Value) -> Result<Vec<Track>, String> {
    let tracks = if let Some(items) = value.as_array() {
        let first_track = usize::from(items.first().is_some_and(serde_json::Value::is_number));
        items
            .iter()
            .skip(first_track)
            .filter_map(|item| serde_json::from_value::<Track>(item.clone()).ok())
            .collect()
    } else {
        serde_json::from_value::<AudioList>(value)
            .map_err(|error| format!("VK audio list: {error}"))?
            .items
    };
    Ok(tracks
        .into_iter()
        .filter(|track| !track.url.trim().is_empty())
        .collect())
}

pub fn parse_track(value: serde_json::Value) -> Result<Track, String> {
    let track = serde_json::from_value::<Track>(value)
        .map_err(|error| format!("VK track details: {error}"))?;
    if track.url.trim().is_empty() {
        return Err("VK returned no playable audio URL".into());
    }
    Ok(track)
}

/// VK makes the recommendations and shuffles them server-side for VK Mix.
pub fn mix_parameters(count: usize) -> [(&'static str, String); 3] {
    [
        ("count", count.clamp(1, 100).to_string()),
        ("offset", "0".into()),
        ("shuffle", "1".into()),
    ]
}
