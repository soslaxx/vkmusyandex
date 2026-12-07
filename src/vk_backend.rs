//! VK Music playback backend for rooted Yandex Stations.
//!
//! The firmware's GStreamer pipeline decodes VK's HTTPS audio URL directly to
//! the same ALSA output used by Alice. Control remains inside this Rust process;
//! no Soloist or Spotify account is involved.

use crate::{
    airplay::Gate,
    vk_music::{self, Track, VkMusic},
};
use serde::{Deserialize, Serialize};
use std::{
    fs::OpenOptions,
    io::{self, Read, Seek, SeekFrom, Write},
    os::unix::{fs::OpenOptionsExt, process::CommandExt},
    path::{Path, PathBuf},
    process::Stdio,
    sync::Arc,
    time::Duration,
};
use tokio::{
    process::{Child, Command},
    sync::{mpsc, oneshot, watch},
    time::Instant,
};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    pub connected: bool,
    pub active: bool,
    pub status: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub uri: String,
    pub position_ms: u32,
    pub duration_ms: u32,
    pub volume: Option<u16>,
    pub volume_revision: u64,
    #[serde(skip)]
    position_at: Option<Instant>,
    pub error: String,
}
impl State {
    pub fn position(&self) -> u32 {
        let elapsed = if self.status == "playing" {
            self.position_at.map_or(0, |at| {
                at.elapsed().as_millis().min(u128::from(u32::MAX)) as u32
            })
        } else {
            0
        };
        self.position_ms
            .saturating_add(elapsed)
            .min(self.duration_ms.max(self.position_ms))
    }
    pub fn playing(&self) -> bool {
        self.active && self.status == "playing"
    }
}

enum Request {
    Play(String),
    Wave,
    Pause,
    Resume,
    Next,
    Previous,
    Toggle,
    Like,
    Release(Option<oneshot::Sender<()>>),
    Stop,
}
pub struct Handle {
    tx: mpsc::UnboundedSender<Request>,
    state: watch::Receiver<State>,
}
impl Handle {
    fn send(&self, req: Request) -> io::Result<()> {
        self.tx
            .send(req)
            .map_err(|_| io::Error::other("VK Music worker is stopped"))
    }
    pub fn state(&self) -> watch::Receiver<State> {
        self.state.clone()
    }
    pub fn play(&self) -> io::Result<()> {
        self.send(Request::Resume)
    }
    pub fn pause(&self) -> io::Result<()> {
        self.send(Request::Pause)
    }
    pub fn next(&self) -> io::Result<()> {
        self.send(Request::Next)
    }
    pub fn prev(&self) -> io::Result<()> {
        self.send(Request::Previous)
    }
    pub fn activate(&self) -> io::Result<()> {
        Ok(())
    }
    pub fn play_pause(&self) -> io::Result<()> {
        self.send(Request::Toggle)
    }
    pub fn like(&self) -> io::Result<()> {
        self.send(Request::Like)
    }
    pub fn disconnect(&self, _pause: bool) -> io::Result<()> {
        self.send(Request::Release(None))
    }
    pub async fn release_and_wait(&self) -> io::Result<()> {
        let (reply, result) = oneshot::channel();
        self.send(Request::Release(Some(reply)))?;
        tokio::time::timeout(Duration::from_secs(5), result)
            .await
            .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "VK audio release timed out"))?
            .map_err(|_| {
                io::Error::new(
                    io::ErrorKind::BrokenPipe,
                    "VK worker stopped before audio release",
                )
            })
    }
    pub fn shutdown(&self) -> io::Result<()> {
        self.send(Request::Stop)
    }
    pub fn set_volume(&self, _volume: u16) -> io::Result<()> {
        Ok(())
    }
    pub fn load_uri(&self, query: String) -> io::Result<()> {
        if query == "vk:wave" {
            self.send(Request::Wave)
        } else {
            self.send(Request::Play(query))
        }
    }
}

pub fn spawn(
    state_dir: PathBuf,
    name: String,
    gate: Arc<Gate>,
) -> (Handle, tokio::task::JoinHandle<()>, watch::Receiver<State>) {
    let (tx, rx) = mpsc::unbounded_channel();
    let (events, state) = watch::channel(State::default());
    let handle = Handle {
        tx,
        state: state.clone(),
    };
    let task = tokio::spawn(async move {
        let result = worker(&state_dir, &name, rx, &events, &gate).await;
        gate.close_spotify();
        let final_state = State {
            error: result
                .err()
                .map(|e| format!("VK Music: {e}"))
                .unwrap_or_default(),
            ..Default::default()
        };
        events.send_replace(final_state);
    });
    (handle, task, state)
}

fn set_error(events: &watch::Sender<State>, error: impl Into<String>) {
    events.send_modify(|s| {
        s.error = error.into();
        s.status = "error".into();
        s.active = false;
        s.position_at = None;
    });
}

async fn stop_child(child: &mut Option<Child>) {
    if let Some(mut current) = child.take() {
        if let Some(pid) = current.id() {
            unsafe {
                libc::kill(pid as i32, libc::SIGTERM);
            }
        }
        if tokio::time::timeout(Duration::from_secs(3), current.wait())
            .await
            .is_err()
        {
            let _ = current.kill().await;
            let _ = current.wait().await;
        }
    }
    let _ = std::fs::remove_file(TEMP_AUDIO);
}

const TEMP_AUDIO: &str = "/tmp/vkstation-track.ts";
const MAX_TRACK_BYTES: usize = 24 * 1024 * 1024;

async fn download_hls(url: &str, path: &Path) -> io::Result<()> {
    let client = reqwest::Client::builder()
        .user_agent(vk_music::USER_AGENT)
        .timeout(Duration::from_secs(12))
        .build()
        .map_err(io::Error::other)?;
    let base = reqwest::Url::parse(url).map_err(io::Error::other)?;
    let response = client
        .get(base.clone())
        .send()
        .await
        .map_err(|e| io::Error::other(e.without_url()))?
        .error_for_status()
        .map_err(|e| io::Error::other(e.without_url()))?;
    let playlist = response
        .text()
        .await
        .map_err(|e| io::Error::other(e.without_url()))?;
    if !playlist.starts_with("#EXTM3U")
        || playlist.contains("#EXT-X-KEY:")
        || playlist.contains("#EXT-X-STREAM-INF:")
    {
        return Err(io::Error::other("Unsupported VK audio playlist"));
    }
    let mut file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)?;
    let mut total = 0usize;
    let mut segments = 0usize;
    for line in playlist
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.starts_with('#'))
    {
        segments += 1;
        if segments > 1000 {
            return Err(io::Error::other("VK playlist too long"));
        }
        let segment = base.join(line).map_err(io::Error::other)?;
        if segment.scheme() != "https" {
            return Err(io::Error::other("Invalid VK segment URL"));
        }
        let mut response = client
            .get(segment)
            .send()
            .await
            .map_err(|e| io::Error::other(e.without_url()))?
            .error_for_status()
            .map_err(|e| io::Error::other(e.without_url()))?;
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|e| io::Error::other(e.without_url()))?
        {
            total = total
                .checked_add(chunk.len())
                .ok_or_else(|| io::Error::other("VK audio too large"))?;
            if total > MAX_TRACK_BYTES {
                return Err(io::Error::other("VK audio exceeds temporary storage limit"));
            }
            file.write_all(&chunk)?;
        }
    }
    if segments == 0 || total == 0 {
        return Err(io::Error::other("VK playlist has no audio segments"));
    }
    Ok(())
}

pub async fn check_download(state_dir: &Path, query: &str) -> io::Result<u64> {
    let vk = VkMusic::from_state_dir(state_dir)?;
    let tracks = vk.search(query, 1).await.map_err(io::Error::other)?;
    let track = tracks
        .first()
        .ok_or_else(|| io::Error::other("VK search returned no tracks"))?;
    let path = std::env::temp_dir().join(format!("vkstation-check-{}.ts", uuid::Uuid::new_v4()));
    let result = tokio::time::timeout(Duration::from_secs(30), download_hls(&track.url, &path))
        .await
        .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "VK audio download timed out"))
        .and_then(|result| result)
        .and_then(|()| std::fs::metadata(&path).map(|m| m.len()));
    let _ = std::fs::remove_file(path);
    result
}

async fn resume_or_wave(
    vk: &VkMusic,
    playlist: &mut Vec<Track>,
    index: &mut usize,
    name: &str,
    gate: &Gate,
    events: &watch::Sender<State>,
    child: &mut Option<Child>,
) {
    if child.is_some() {
        set_paused(child, events, false);
        return;
    }
    if playlist.is_empty() {
        match vk.my_wave(50).await {
            Ok(tracks) if !tracks.is_empty() => *playlist = tracks,
            Ok(_) => {
                set_error(events, "VK не вернул треки Моей волны");
                return;
            }
            Err(error) => {
                set_error(events, error);
                return;
            }
        }
        *index = 0;
    }
    if let Some(track) = playlist.get(*index).cloned() {
        launch(&track, name, gate, events, child).await;
    }
}

async fn start_track(track: &Track, name: &str, gate: &Gate) -> io::Result<Child> {
    if track.url.is_empty() {
        return Err(io::Error::other("VK track has no playable stream URL"));
    }
    let hls = reqwest::Url::parse(&track.url)
        .ok()
        .is_some_and(|url| url.path().ends_with(".m3u8"));
    if hls {
        let result = tokio::time::timeout(
            Duration::from_secs(30),
            download_hls(&track.url, Path::new(TEMP_AUDIO)),
        )
        .await
        .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "VK audio download timed out"))
        .and_then(|result| result);
        if let Err(e) = result {
            let _ = std::fs::remove_file(TEMP_AUDIO);
            return Err(e);
        }
    } else {
        return Err(io::Error::other("Unsupported non-HLS VK stream"));
    }
    if gate.active.load(std::sync::atomic::Ordering::Acquire) && !gate.holds_youtube() {
        gate.reclaim().map_err(io::Error::other)?;
    }
    let log = OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .open("/tmp/vkstation-player.log")?;
    let err = log.try_clone()?;
    let mut cmd = Command::new("/bin/sh");
    cmd.current_dir("/system/vendor/quasar")
        .arg("/data/opt/vkstation/vk-audio-pipe.sh")
        .arg(TEMP_AUDIO)
        .env(
            "LD_LIBRARY_PATH",
            "/system/vendor/quasar:/system/vendor/quasar/libs",
        )
        .env("VKSTATION_DEVICE_NAME", name)
        .stdin(Stdio::null())
        .stdout(Stdio::from(log))
        .stderr(Stdio::from(err))
        .kill_on_drop(true);
    unsafe {
        cmd.as_std_mut().pre_exec(|| {
            if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM) != 0 {
                return Err(io::Error::last_os_error());
            }
            if libc::getppid() == 1 {
                return Err(io::Error::other("VKStation exited"));
            }
            Ok(())
        });
    }
    cmd.spawn()
}

async fn worker(
    state_dir: &Path,
    name: &str,
    mut commands: mpsc::UnboundedReceiver<Request>,
    events: &watch::Sender<State>,
    gate: &Gate,
) -> io::Result<()> {
    let vk = match VkMusic::from_state_dir(state_dir) {
        Ok(vk) => {
            events.send_modify(|s| s.connected = true);
            vk
        }
        Err(e) => {
            set_error(events, e.to_string());
            return Err(e);
        }
    };
    let mut playlist: Vec<Track> = Vec::new();
    let mut index: usize = 0;
    let mut child: Option<Child> = None;
    let mut tick = tokio::time::interval(Duration::from_millis(250));
    let mut watched_pid = None;
    let mut log_offset = 0u64;
    let mut last_progress = None::<u64>;
    let mut progress_at = Instant::now();
    loop {
        tokio::select! {
            request = commands.recv() => {
                let Some(request) = request else { break; };
                match request {
                    Request::Play(query) => {
                        stop_child(&mut child).await;
                        gate.close_spotify();
                        events.send_modify(|s| { s.active = false; s.status = "idle".into(); s.position_at = None; });
                        playlist.clear();
                        match resolve(&vk, &query).await {
                            Ok(tracks) if !tracks.is_empty() => { playlist = tracks; index = 0; launch(&playlist[index], name, gate, events, &mut child).await; },
                            Ok(_) => set_error(events, "В VK Музыке не найдено доступных треков"),
                            Err(e) => set_error(events, e),
                        }
                    }
                    Request::Wave => {
                        stop_child(&mut child).await;
                        gate.close_spotify();
                        events.send_modify(|s| { s.active = false; s.status = "idle".into(); s.position_at = None; });
                        playlist.clear();
                        match vk.my_wave(50).await {
                            Ok(tracks) if !tracks.is_empty() => { playlist = tracks; index = 0; launch(&playlist[index], name, gate, events, &mut child).await; },
                            Ok(_) => set_error(events, "VK не вернул треки Моей волны"),
                            Err(e) => set_error(events, e),
                        }
                    }
                    Request::Next => {
                        if !playlist.is_empty() {
                            index = (index + 1) % playlist.len();
                            stop_child(&mut child).await;
                            gate.close_spotify();
                            events.send_modify(|s| { s.active = false; s.status = "idle".into(); s.position_at = None; });
                            launch(&playlist[index], name, gate, events, &mut child).await;
                        }
                    }
                    Request::Previous => {
                        if !playlist.is_empty() {
                            index = index.checked_sub(1).unwrap_or(playlist.len() - 1);
                            stop_child(&mut child).await;
                            gate.close_spotify();
                            events.send_modify(|s| { s.active = false; s.status = "idle".into(); s.position_at = None; });
                            launch(&playlist[index], name, gate, events, &mut child).await;
                        }
                    }
                    Request::Pause => {
                        stop_child(&mut child).await;
                        gate.close_spotify();
                        events.send_modify(|s| { s.active = false; s.status = "paused".into(); s.position_at = None; });
                    },
                    Request::Like => {
                        if let Some(track) = playlist.get(index) {
                            match vk.like(track).await {
                                Ok(()) => eprintln!("vk: track added to audio library"),
                                Err(e) => { eprintln!("vk: could not add track: {e}"); events.send_modify(|s| s.error = e); }
                            }
                        } else { events.send_modify(|s| s.error = "Нет текущего трека для лайка".into()); }
                    }
                    Request::Resume => {
                        // Resume the current queue item, or start VK's Wave when no queue exists.
                        resume_or_wave(
                            &vk,
                            &mut playlist,
                            &mut index,
                            name,
                            gate,
                            events,
                            &mut child,
                        )
                        .await;
                    }
                    Request::Toggle => {
                        let pause = events.borrow().status == "playing";
                        if pause {
                            stop_child(&mut child).await;
                            gate.close_spotify();
                            events.send_modify(|s| { s.active = false; s.status = "paused".into(); s.position_at = None; });
                        } else {
                            resume_or_wave(
                                &vk,
                                &mut playlist,
                                &mut index,
                                name,
                                gate,
                                events,
                                &mut child,
                            )
                            .await;
                        }
                    }
                    Request::Release(reply) => {
                        stop_child(&mut child).await;
                        gate.close_spotify();
                        events.send_modify(|s| { s.active = false; s.status = "idle".into(); s.position_ms = 0; s.position_at = None; });
                        if let Some(reply) = reply {
                            let _ = reply.send(());
                        }
                    }
                    Request::Stop => break,
                }
            }
            result = async { match child.as_mut() { Some(c) => c.wait().await, None => std::future::pending().await } }, if child.is_some() => {
                child = None;
                let _ = std::fs::remove_file(TEMP_AUDIO);
                gate.close_spotify();
                let elapsed = events.borrow().position();
                let duration = events.borrow().duration_ms;
                let completed = result.as_ref().is_ok_and(|status| status.success())
                    && duration > 0 && elapsed.saturating_add(3000) >= duration;
                events.send_modify(|s| { s.active = false; s.status = "idle".into(); s.position_at = None; });
                if completed && index + 1 < playlist.len() {
                    index = (index + 1) % playlist.len();
                    launch(&playlist[index], name, gate, events, &mut child).await;
                } else if !completed {
                    set_error(events, "Не удалось воспроизвести поток VK; очередь остановлена");
                }
                if let Err(e) = result { log::warn!("[vk] player exited: {e}"); }
            }
            _ = tick.tick() => {
                events.send_modify(|s| { if s.status == "playing" { s.position_ms = s.position(); s.position_at = Some(Instant::now()); } });
                let pid = child.as_ref().and_then(Child::id);
                if pid != watched_pid {
                    watched_pid = pid;
                    log_offset = std::fs::metadata("/tmp/vkstation-player.log").map_or(0, |m| m.len());
                    last_progress = None;
                    progress_at = Instant::now();
                }
                if pid.is_some() && events.borrow().status == "playing" {
                    if let Ok(mut log) = std::fs::File::open("/tmp/vkstation-player.log") {
                        let end = log.metadata().map_or(log_offset, |m| m.len());
                        if end < log_offset { log_offset = 0; }
                        if end.saturating_sub(log_offset) > 65536 { log_offset = end - 65536; }
                        if log.seek(SeekFrom::Start(log_offset)).is_ok() {
                            let mut bytes = String::new();
                            if log.read_to_string(&mut bytes).is_ok() {
                                log_offset = end;
                                for line in bytes.lines() {
                                    if let Some(value) = line.split("Progress: ").nth(1).and_then(|s| s.split("ms").next()).and_then(|s| s.trim().parse::<u64>().ok()) {
                                        if last_progress != Some(value) { last_progress = Some(value); progress_at = Instant::now(); }
                                    }
                                }
                            }
                        }
                    }
                    if progress_at.elapsed() >= Duration::from_secs(15) {
                        stop_child(&mut child).await;
                        gate.close_spotify();
                        events.send_modify(|s| { s.active = false; s.status = "error".into(); s.position_at = None; s.error = "Плеер VK завис; аудиоустройство освобождено".into(); });
                    }
                } else { progress_at = Instant::now(); }
            }
        }
    }
    stop_child(&mut child).await;
    gate.close_spotify();
    events.send_replace(State::default());
    Ok(())
}

fn set_paused(child: &mut Option<Child>, events: &watch::Sender<State>, pause: bool) {
    if let Some(pid) = child.as_ref().and_then(Child::id) {
        let signal = if pause { libc::SIGSTOP } else { libc::SIGCONT };
        if unsafe { libc::kill(pid as i32, signal) } == 0 {
            events.send_modify(|s| {
                if pause {
                    s.position_ms = s.position();
                }
                s.position_at = Some(Instant::now());
                s.status = if pause { "paused" } else { "playing" }.into();
            });
        }
    }
}

async fn resolve(vk: &VkMusic, query: &str) -> Result<Vec<Track>, String> {
    if let Some(id) = query.strip_prefix("vk:") {
        let (owner, audio) = id.split_once('_').ok_or("Invalid VK track id")?;
        let owner_id = owner.parse::<i64>().map_err(|_| "Invalid VK owner id")?;
        let audio_id = audio.parse::<u64>().map_err(|_| "Invalid VK audio id")?;
        return vk.by_id(owner_id, audio_id).await.map(|t| vec![t]);
    }
    vk.search(query, 50).await
}

async fn launch(
    track: &Track,
    name: &str,
    gate: &Gate,
    events: &watch::Sender<State>,
    child: &mut Option<Child>,
) {
    match start_track(track, name, gate).await {
        Ok(process) => {
            *child = Some(process);
            gate.spotify_open
                .store(true, std::sync::atomic::Ordering::Release);
            events.send_replace(State {
                connected: true,
                active: true,
                status: "playing".into(),
                title: track.title.clone(),
                artist: track.artist.clone(),
                album: String::new(),
                uri: track.stable_id(),
                position_ms: 0,
                duration_ms: track.duration.saturating_mul(1000),
                volume: None,
                volume_revision: 0,
                position_at: Some(Instant::now()),
                error: String::new(),
            });
            eprintln!("vk: playing {}", track.label());
        }
        Err(e) => set_error(events, format!("Не удалось запустить GStreamer: {e}")),
    }
}
