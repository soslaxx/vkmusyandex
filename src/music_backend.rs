//! Backend selector retained as a compatibility module while the receiver core
//! moves to its single VK Music provider. There is deliberately no Soloist or
//! Spotify Connect fallback.

use std::{fs, io, path::Path};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backend {
    Vk,
}
impl Backend {
    pub fn parse(value: &str) -> io::Result<Self> {
        if matches!(value.trim(), "vk" | "vkmusic" | "vk-music") {
            Ok(Self::Vk)
        } else {
            Err(io::Error::other(
                "VKStation only supports the VK Music backend",
            ))
        }
    }
    pub fn name(self) -> &'static str {
        "vk"
    }
    pub fn read(state: &Path) -> io::Result<Self> {
        match fs::read_to_string(state.join("music-backend")) {
            Ok(value) => Self::parse(&value),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Self::Vk),
            Err(error) => Err(error),
        }
    }
    pub fn save(self, state: &Path) -> io::Result<()> {
        fs::create_dir_all(state)?;
        let file = state.join("music-backend");
        let temp = file.with_extension("new");
        fs::write(&temp, "vk\n")?;
        fs::rename(temp, file)
    }
}

pub enum Handle {
    Vk(crate::vk_backend::Handle),
    /// Kept temporarily for shared receiver cleanup while the old librespot
    /// event loop is detached from normal VKStation startup.
    Librespot(librespot::connect::Spirc),
}
macro_rules! transport {
    ($name:ident, $vk:ident, $spotify:ident) => {
        pub fn $name(&self) -> io::Result<()> {
            match self {
                Self::Vk(handle) => handle.$vk(),
                Self::Librespot(handle) => handle.$spotify().map_err(io::Error::other),
            }
        }
    };
}
impl Handle {
    transport!(play, play, play);
    transport!(pause, pause, pause);
    transport!(next, next, next);
    transport!(prev, prev, prev);
    transport!(activate, activate, activate);
    pub fn play_pause(&self) -> io::Result<()> {
        match self {
            Self::Vk(h) => h.play_pause(),
            Self::Librespot(h) => h.play_pause().map_err(io::Error::other),
        }
    }
    pub fn like(&self) -> io::Result<()> {
        match self {
            Self::Vk(handle) => handle.like(),
            Self::Librespot(_) => Err(io::Error::other("Like is unavailable")),
        }
    }
    pub fn disconnect(&self, pause: bool) -> io::Result<()> {
        match self {
            Self::Vk(h) => h.disconnect(pause),
            Self::Librespot(h) => h.disconnect(pause).map_err(io::Error::other),
        }
    }
    pub async fn release_and_wait(&self) -> io::Result<()> {
        match self {
            Self::Vk(handle) => handle.release_and_wait().await,
            Self::Librespot(handle) => handle.disconnect(true).map_err(io::Error::other),
        }
    }
    pub fn shutdown(&self) -> io::Result<()> {
        match self {
            Self::Vk(h) => h.shutdown(),
            Self::Librespot(h) => h.shutdown().map_err(io::Error::other),
        }
    }
    pub fn set_volume(&self, volume: u16) -> io::Result<()> {
        match self {
            Self::Vk(h) => h.set_volume(volume),
            Self::Librespot(h) => h.set_volume(volume).map_err(io::Error::other),
        }
    }
    pub fn load_uri(&self, uri: String) -> io::Result<()> {
        match self {
            Self::Vk(h) => h.load_uri(uri),
            Self::Librespot(h) => h
                .load(librespot::connect::LoadRequest::from_context_uri(
                    uri,
                    Default::default(),
                ))
                .map_err(io::Error::other),
        }
    }
}
