//! Barq Download (برق داونلود) — Built-in accelerated file & video download engine
//! supporting aria2c (multi-connection), yt-dlp (YouTube/social/HLS videos), native Rust HTTP fallback,
//! smart IDM-style auto-categorization, and a zero-CPU loopback HTTP bridge (127.0.0.1:16899)
//! for the Barq Download Chrome/Edge/Brave/Firefox browser extension.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};

pub const BRIDGE_PORT: u16 = 16899;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Quality {
    Best,
    #[serde(rename = "1080")]
    P1080,
    #[serde(rename = "720")]
    P720,
    Audio,
}

impl Default for Quality {
    fn default() -> Self {
        Self::Best
    }
}

impl Quality {
    pub fn label_ar(self) -> &'static str {
        match self {
            Self::Best => "أفضل جودة",
            Self::P1080 => "1080p HD",
            Self::P720 => "720p",
            Self::Audio => "صوت MP3",
        }
    }

    pub fn label_en(self) -> &'static str {
        match self {
            Self::Best => "Best",
            Self::P1080 => "1080p",
            Self::P720 => "720p",
            Self::Audio => "Audio",
        }
    }

    fn ytdlp_format(self) -> &'static str {
        match self {
            Self::Best => "bv*+ba/b",
            Self::P1080 => "bv*[height<=1080]+ba/b[height<=1080]/b",
            Self::P720 => "bv*[height<=720]+ba/b[height<=720]/b",
            Self::Audio => "ba/b",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TaskKind {
    File,
    Video,
    Audio,
}

impl TaskKind {
    pub fn badge_ar(self) -> &'static str {
        match self {
            Self::File => "ملف",
            Self::Video => "فيديو",
            Self::Audio => "صوت",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TaskStatus {
    Preparing,
    Running,
    Done,
    Error,
    Cancelled,
}

#[derive(Clone, Debug)]
pub struct DownloadTask {
    pub id: u64,
    pub url: String,
    pub name: String,
    pub kind: TaskKind,
    pub quality: Quality,
    pub status: TaskStatus,
    pub progress: f32, // 0.0..=1.0
    pub done_bytes: u64,
    pub total_bytes: u64,
    pub speed_text: String,
    pub eta_text: String,
    pub status_note: String,
    pub save_dir: PathBuf,
    pub cancel: Arc<AtomicBool>,
}

#[derive(Clone, Debug, Deserialize, Default)]
pub struct IncomingRequest {
    pub url: String,
    #[serde(default)]
    pub filename: Option<String>,
    #[serde(default)]
    pub referer: Option<String>,
    #[serde(default, rename = "userAgent")]
    pub user_agent: Option<String>,
    #[serde(default)]
    pub cookie: Option<String>,
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub quality: Option<Quality>,
}

static NEXT_ID: AtomicU64 = AtomicU64::new(1);
static TASKS: LazyLock<Mutex<Vec<DownloadTask>>> = LazyLock::new(|| Mutex::new(Vec::new()));
static BRIDGE_STARTED: AtomicBool = AtomicBool::new(false);
static BRIDGE_ONLINE: AtomicBool = AtomicBool::new(false);

pub fn bridge_online() -> bool {
    BRIDGE_ONLINE.load(Ordering::Relaxed)
}

pub fn tasks_snapshot() -> Vec<DownloadTask> {
    TASKS.lock().clone()
}

pub fn clear_finished() {
    TASKS.lock().retain(|t| matches!(t.status, TaskStatus::Preparing | TaskStatus::Running));
}

pub fn cancel_task(id: u64) {
    let mut g = TASKS.lock();
    if let Some(t) = g.iter_mut().find(|t| t.id == id) {
        t.cancel.store(true, Ordering::Relaxed);
        if matches!(t.status, TaskStatus::Preparing | TaskStatus::Running) {
            t.status = TaskStatus::Cancelled;
            t.status_note = "تم الإلغاء".to_string();
        }
    }
}

pub fn tools_dir() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("rustyfiles")
        .join("tools")
}

pub fn ytdlp_path() -> PathBuf {
    let local = tools_dir().join("yt-dlp.exe");
    if local.exists() {
        return local;
    }
    PathBuf::from("yt-dlp.exe")
}

pub fn ytdlp_available() -> bool {
    let local = tools_dir().join("yt-dlp.exe");
    if local.exists() {
        return true;
    }
    std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).any(|d| d.join("yt-dlp.exe").exists()))
        .unwrap_or(false)
}

pub fn aria2_available() -> bool {
    let local = tools_dir().join("aria2c.exe");
    if local.exists() {
        return true;
    }
    std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).any(|d| d.join("aria2c.exe").exists()))
        .unwrap_or(false)
}

/// Ready-to-load browser extension directory (prefers installed copy beside the app, falls back to repo).
pub fn extension_dir() -> Option<PathBuf> {
    if let Some(local) = dirs::data_local_dir() {
        let installed = local.join("rustyfiles").join("barq-download-extension");
        if installed.join("manifest.json").exists() {
            return Some(installed);
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let beside = dir.join("barq-download-extension");
            if beside.join("manifest.json").exists() {
                return Some(beside);
            }
        }
    }
    let repo = PathBuf::from(r"E:\rustyfiles-main\rustyfiles-main\browser-extension\barq-download");
    if repo.join("manifest.json").exists() {
        return Some(repo);
    }
    None
}

/// Detects whether a URL is a video/streaming site that should be handled by yt-dlp.
pub fn is_video_url(url: &str) -> bool {
    let low = url.to_ascii_lowercase();
    const VIDEO_HOSTS: &[&str] = &[
        "youtube.com/",
        "youtu.be/",
        "tiktok.com/",
        "instagram.com/",
        "facebook.com/",
        "fb.watch/",
        "twitter.com/",
        "x.com/",
        "vimeo.com/",
        "dailymotion.com/",
        "twitch.tv/",
        "soundcloud.com/",
        "reddit.com/",
        "bilibili.com/",
    ];
    if VIDEO_HOSTS.iter().any(|h| low.contains(h)) {
        return true;
    }
    let path_part = low.split('?').next().unwrap_or(&low);
    path_part.ends_with(".m3u8") || path_part.ends_with(".mpd")
}

/// Auto-categorize downloaded files just like IDM (الفيديوهات، البرامج، المضغوطات، المستندات، الموسيقى، الصور).
fn category_subfolder(name: &str, kind: TaskKind) -> PathBuf {
    let base = dirs::download_dir()
        .unwrap_or_else(|| PathBuf::from(r"C:\Downloads"))
        .join("Barq Downloads");
    match kind {
        TaskKind::Video => return base.join("الفيديوهات"),
        TaskKind::Audio => return base.join("الموسيقى"),
        TaskKind::File => {}
    }
    let ext = Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let sub = match ext.as_str() {
        "mp4" | "mkv" | "webm" | "avi" | "mov" | "flv" | "wmv" | "ts" => "الفيديوهات",
        "mp3" | "wav" | "flac" | "aac" | "ogg" | "m4a" | "opus" => "الموسيقى",
        "exe" | "msi" | "msix" | "appx" | "apk" | "dmg" => "البرامج",
        "zip" | "rar" | "7z" | "tar" | "gz" | "xz" | "iso" => "المضغوطات",
        "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "txt" | "csv" => "المستندات",
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "svg" | "bmp" | "ico" => "الصور",
        _ => "ملفات عامة",
    };
    base.join(sub)
}

fn guess_name_from_url(url: &str, fallback_video: bool) -> String {
    let clean = url.split('?').next().unwrap_or(url).trim_end_matches('/');
    if let Some(last) = clean.rsplit('/').next() {
        if !last.is_empty() && last.len() <= 120 && !last.contains(':') {
            return sanitize_filename(last);
        }
    }
    if fallback_video {
        "فيديو من الإنترنت".to_string()
    } else {
        "download.bin".to_string()
    }
}

fn sanitize_filename(s: &str) -> String {
    let mut out: String = s
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    if out.trim().is_empty() {
        out = "barq_download".to_string();
    }
    out
}

/// Enqueues a new download task (file or video) and runs it on a dedicated background thread.
pub fn enqueue(req: IncomingRequest) -> u64 {
    let url = req.url.trim().to_string();
    let quality = req.quality.unwrap_or_default();
    let is_vid = match req.kind.as_deref() {
        Some("video") => true,
        Some("file") => false,
        _ => is_video_url(&url),
    };
    let kind = if is_vid {
        if quality == Quality::Audio { TaskKind::Audio } else { TaskKind::Video }
    } else {
        TaskKind::File
    };
    let name = req
        .filename
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .map(sanitize_filename)
        .unwrap_or_else(|| guess_name_from_url(&url, is_vid));
    let save_dir = category_subfolder(&name, kind);
    let _ = std::fs::create_dir_all(&save_dir);

    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    let cancel = Arc::new(AtomicBool::new(false));
    let task = DownloadTask {
        id,
        url: url.clone(),
        name: name.clone(),
        kind,
        quality,
        status: TaskStatus::Preparing,
        progress: 0.0,
        done_bytes: 0,
        total_bytes: 0,
        speed_text: String::new(),
        eta_text: String::new(),
        status_note: "جاري التحضير...".to_string(),
        save_dir: save_dir.clone(),
        cancel: cancel.clone(),
    };
    TASKS.lock().insert(0, task);

    let _ = std::thread::Builder::new()
        .name(format!("barq-dl-{id}"))
        .spawn(move || {
            if is_vid {
                run_ytdlp(id, req, quality, save_dir, cancel);
            } else {
                run_file_download(id, req, name, save_dir, cancel);
            }
        });
    id
}

fn update_task(id: u64, f: impl FnOnce(&mut DownloadTask)) {
    let mut g = TASKS.lock();
    if let Some(t) = g.iter_mut().find(|t| t.id == id) {
        f(t);
    }
}

/// Ensures `yt-dlp.exe` is installed in `%APPDATA%\rustyfiles\tools\yt-dlp.exe`.
pub fn ensure_ytdlp_async() {
    if ytdlp_available() {
        return;
    }
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    let cancel = Arc::new(AtomicBool::new(false));
    let dir = tools_dir();
    TASKS.lock().insert(
        0,
        DownloadTask {
            id,
            url: "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp.exe".into(),
            name: "محرك الفيديو yt-dlp.exe".into(),
            kind: TaskKind::File,
            quality: Quality::Best,
            status: TaskStatus::Running,
            progress: 0.0,
            done_bytes: 0,
            total_bytes: 0,
            speed_text: String::new(),
            eta_text: String::new(),
            status_note: "جاري تثبيت محرك الفيديو yt-dlp...".into(),
            save_dir: dir.clone(),
            cancel: cancel.clone(),
        },
    );
    let _ = std::thread::Builder::new().name("barq-install-ytdlp".into()).spawn(move || {
        match download_ytdlp_blocking(id, &cancel) {
            Ok(_) => update_task(id, |t| {
                t.status = TaskStatus::Done;
                t.progress = 1.0;
                t.status_note = "تم تثبيت محرك الفيديو بنجاح!".into();
            }),
            Err(e) => update_task(id, |t| {
                t.status = TaskStatus::Error;
                t.status_note = format!("تعذر تثبيت yt-dlp: {e}");
            }),
        }
    });
}

fn download_ytdlp_blocking(task_id: u64, cancel: &AtomicBool) -> Result<PathBuf, String> {
    let dir = tools_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let dest = dir.join("yt-dlp.exe");
    let tmp = dir.join("yt-dlp.exe.part");
    let url = "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp.exe";
    stream_http_to_file(task_id, url, &tmp, None, None, None, cancel)?;
    std::fs::rename(&tmp, &dest).map_err(|e| e.to_string())?;
    Ok(dest)
}

fn run_ytdlp(id: u64, req: IncomingRequest, quality: Quality, save_dir: PathBuf, cancel: Arc<AtomicBool>) {
    let exe = if ytdlp_available() {
        ytdlp_path()
    } else {
        update_task(id, |t| {
            t.status = TaskStatus::Running;
            t.status_note = "جاري تثبيت محرك الفيديو yt-dlp لأول مرة...".into();
        });
        match download_ytdlp_blocking(id, &cancel) {
            Ok(p) => p,
            Err(e) => {
                update_task(id, |t| {
                    t.status = TaskStatus::Error;
                    t.status_note = format!("تعذر تثبيت yt-dlp: {e}");
                });
                return;
            }
        }
    };

    if cancel.load(Ordering::Relaxed) {
        return;
    }

    update_task(id, |t| {
        t.status = TaskStatus::Running;
        t.progress = 0.0;
        t.status_note = "جاري تحليل الفيديو وبدء التحميل...".into();
    });

    let out_tmpl = save_dir.join("%(title).120B [%(id)s].%(ext)s");
    let mut cmd = std::process::Command::new(&exe);
    cmd.arg("--newline")
        .arg("--no-playlist")
        .arg("--no-warnings")
        .arg("--progress-template")
        .arg("download:BARQ|%(progress._percent_str)s|%(progress._speed_str)s|%(progress._total_bytes_estimate_str)s|%(progress._eta_str)s")
        .arg("-f")
        .arg(quality.ytdlp_format())
        .arg("-o")
        .arg(&out_tmpl);
    if let Some(ref ua) = req.user_agent {
        if !ua.trim().is_empty() {
            cmd.arg("--user-agent").arg(ua.trim());
        }
    }
    if let Some(ref rf) = req.referer {
        if !rf.trim().is_empty() {
            cmd.arg("--referer").arg(rf.trim());
        }
    }
    cmd.arg(&req.url)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            update_task(id, |t| {
                t.status = TaskStatus::Error;
                t.status_note = format!("تعذر تشغيل yt-dlp: {e}");
            });
            return;
        }
    };

    if let Some(stdout) = child.stdout.take() {
        let reader = BufReader::new(stdout);
        for line in reader.lines().map_while(Result::ok) {
            if cancel.load(Ordering::Relaxed) {
                let _ = child.kill();
                return;
            }
            let trimmed = line.trim();
            if let Some(rest) = trimmed.strip_prefix("BARQ|") {
                let parts: Vec<&str> = rest.split('|').collect();
                if parts.len() >= 4 {
                    let pct = parts[0].trim().trim_end_matches('%').parse::<f32>().unwrap_or(0.0) / 100.0;
                    let spd = parts[1].trim().to_string();
                    let eta = parts[3].trim().to_string();
                    update_task(id, |t| {
                        t.progress = pct.clamp(0.0, 1.0);
                        t.speed_text = if spd == "N/A" { String::new() } else { spd };
                        t.eta_text = if eta == "N/A" { String::new() } else { eta };
                        t.status_note = format!("جاري التحميل... {}%", (t.progress * 100.0).round() as u32);
                    });
                }
            } else if let Some(dest) = trimmed.strip_prefix("[download] Destination:") {
                if let Some(fname) = Path::new(dest.trim()).file_name().and_then(|n| n.to_str()) {
                    let fname = fname.to_string();
                    update_task(id, |t| t.name = fname);
                }
            } else if let Some(merged) = trimmed.strip_prefix("[Merger] Merging formats into \"") {
                let clean = merged.trim_end_matches('"');
                if let Some(fname) = Path::new(clean).file_name().and_then(|n| n.to_str()) {
                    let fname = fname.to_string();
                    update_task(id, |t| {
                        t.name = fname;
                        t.status_note = "جاري دمج الصوت والفيديو...".into();
                    });
                }
            }
        }
    }

    match child.wait() {
        Ok(st) if st.success() => {
            update_task(id, |t| {
                t.status = TaskStatus::Done;
                t.progress = 1.0;
                t.speed_text.clear();
                t.eta_text.clear();
                t.status_note = "اكتمل التحميل بنجاح".into();
            });
        }
        Ok(_) => {
            if !cancel.load(Ordering::Relaxed) {
                let mut err = String::new();
                if let Some(mut se) = child.stderr.take() {
                    let _ = se.read_to_string(&mut err);
                }
                let short = err.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("فشل تحميل الفيديو").to_string();
                update_task(id, |t| {
                    t.status = TaskStatus::Error;
                    t.status_note = short;
                });
            }
        }
        Err(e) => {
            update_task(id, |t| {
                t.status = TaskStatus::Error;
                t.status_note = format!("خطأ: {e}");
            });
        }
    }
}

fn run_file_download(id: u64, req: IncomingRequest, name: String, save_dir: PathBuf, cancel: Arc<AtomicBool>) {
    // 1. If aria2c is available, use 16-connection accelerated aria2c!
    if aria2_available() {
        let exe = if tools_dir().join("aria2c.exe").exists() {
            tools_dir().join("aria2c.exe")
        } else {
            PathBuf::from("aria2c.exe")
        };
        update_task(id, |t| {
            t.status = TaskStatus::Running;
            t.status_note = "جاري التحميل السريع (16 اتصال — aria2)...".into();
        });
        let mut cmd = std::process::Command::new(&exe);
        cmd.arg("-x")
            .arg("16")
            .arg("-s")
            .arg("16")
            .arg("-k")
            .arg("1M")
            .arg("--auto-file-renaming=true")
            .arg("-d")
            .arg(&save_dir)
            .arg("-o")
            .arg(&name);
        if let Some(ref rf) = req.referer {
            if !rf.trim().is_empty() {
                cmd.arg(format!("--referer={}", rf.trim()));
            }
        }
        if let Some(ref ua) = req.user_agent {
            if !ua.trim().is_empty() {
                cmd.arg(format!("--user-agent={}", ua.trim()));
            }
        }
        if let Some(ref ck) = req.cookie {
            if !ck.trim().is_empty() {
                cmd.arg(format!("--header=Cookie: {}", ck.trim()));
            }
        }
        cmd.arg(&req.url)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null());

        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }

        if let Ok(mut child) = cmd.spawn() {
            if let Some(stdout) = child.stdout.take() {
                let reader = BufReader::new(stdout);
                for line in reader.lines().map_while(Result::ok) {
                    if cancel.load(Ordering::Relaxed) {
                        let _ = child.kill();
                        return;
                    }
                    // Parse aria2 progress lines like: [#1 12MiB/50MiB(24%) CN:16 DL:8.5MiB ETA:4s]
                    if let Some(pct_end) = line.find("%)") {
                        if let Some(pct_start) = line[..pct_end].rfind('(') {
                            if let Ok(pct) = line[pct_start + 1..pct_end].trim().parse::<f32>() {
                                let spd = line
                                    .split("DL:")
                                    .nth(1)
                                    .and_then(|s| s.split_whitespace().next())
                                    .unwrap_or("")
                                    .to_string();
                                let eta = line
                                    .split("ETA:")
                                    .nth(1)
                                    .and_then(|s| s.split(']').next())
                                    .unwrap_or("")
                                    .trim()
                                    .to_string();
                                update_task(id, |t| {
                                    t.progress = (pct / 100.0).clamp(0.0, 1.0);
                                    t.speed_text = spd;
                                    t.eta_text = eta;
                                    t.status_note = format!("تحميل سريع (aria2)... {}%", pct.round() as u32);
                                });
                            }
                        }
                    }
                }
            }
            if let Ok(st) = child.wait() {
                if st.success() {
                    update_task(id, |t| {
                        t.status = TaskStatus::Done;
                        t.progress = 1.0;
                        t.speed_text.clear();
                        t.eta_text.clear();
                        t.status_note = "اكتمل التحميل بنجاح (aria2)".into();
                    });
                    return;
                }
            }
        }
    }

    // 2. Native Rust streaming HTTP downloader (always works out of the box!)
    let mut dest = save_dir.join(&name);
    if dest.exists() {
        let stem = dest.file_stem().and_then(|s| s.to_str()).unwrap_or("file").to_string();
        let ext = dest.extension().and_then(|s| s.to_str()).unwrap_or("").to_string();
        for n in 1..1000u32 {
            let candidate = if ext.is_empty() {
                save_dir.join(format!("{stem} ({n})"))
            } else {
                save_dir.join(format!("{stem} ({n}).{ext}"))
            };
            if !candidate.exists() {
                dest = candidate;
                break;
            }
        }
    }
    let tmp = dest.with_extension(format!(
        "{}.barqpart",
        dest.extension().and_then(|s| s.to_str()).unwrap_or("dl")
    ));

    update_task(id, |t| {
        t.status = TaskStatus::Running;
        t.status_note = "جاري الاتصال والتحميل...".into();
    });

    match stream_http_to_file(
        id,
        &req.url,
        &tmp,
        req.referer.as_deref(),
        req.user_agent.as_deref(),
        req.cookie.as_deref(),
        &cancel,
    ) {
        Ok(_) => {
            if !cancel.load(Ordering::Relaxed) {
                let _ = std::fs::rename(&tmp, &dest);
                update_task(id, |t| {
                    t.status = TaskStatus::Done;
                    t.progress = 1.0;
                    t.speed_text.clear();
                    t.eta_text.clear();
                    t.status_note = "اكتمل التحميل بنجاح".into();
                });
            } else {
                let _ = std::fs::remove_file(&tmp);
            }
        }
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            if !cancel.load(Ordering::Relaxed) {
                update_task(id, |t| {
                    t.status = TaskStatus::Error;
                    t.status_note = e;
                });
            }
        }
    }
}

fn stream_http_to_file(
    task_id: u64,
    url: &str,
    dest: &Path,
    referer: Option<&str>,
    user_agent: Option<&str>,
    cookie: Option<&str>,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let mut builder = ureq::get(url);
    if let Some(ua) = user_agent.filter(|s| !s.trim().is_empty()) {
        builder = builder.header("User-Agent", ua.trim());
    } else {
        builder = builder.header("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64) BarqDownload/1.0");
    }
    if let Some(rf) = referer.filter(|s| !s.trim().is_empty()) {
        builder = builder.header("Referer", rf.trim());
    }
    if let Some(ck) = cookie.filter(|s| !s.trim().is_empty()) {
        builder = builder.header("Cookie", ck.trim());
    }
    let resp = builder.call().map_err(|e| format!("فشل الاتصال: {e}"))?;
    let total = resp
        .headers()
        .get("content-length")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0);

    let mut file = std::fs::File::create(dest).map_err(|e| format!("تعذر إنشاء الملف: {e}"))?;
    let mut reader = resp.into_body().into_reader();
    let mut buf = [0u8; 65536];
    let mut done: u64 = 0;
    let started = Instant::now();
    let mut last_ui = Instant::now();

    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err("تم الإلغاء".into());
        }
        let n = reader.read(&mut buf).map_err(|e| format!("انقطع الاتصال: {e}"))?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n]).map_err(|e| format!("فشل الكتابة للقرص: {e}"))?;
        done += n as u64;

        if last_ui.elapsed() >= Duration::from_millis(160) {
            last_ui = Instant::now();
            let elapsed = started.elapsed().as_secs_f64().max(0.05);
            let bps = done as f64 / elapsed;
            let prog = if total > 0 { (done as f32 / total as f32).clamp(0.0, 1.0) } else { 0.0 };
            let spd = crate::transfer_view::speed_text(bps);
            let eta = if total > done && bps > 1.0 {
                let rem = ((total - done) as f64 / bps) as u64;
                if rem >= 60 { format!("{}m {}s", rem / 60, rem % 60) } else { format!("{rem}s") }
            } else {
                String::new()
            };
            update_task(task_id, |t| {
                t.done_bytes = done;
                t.total_bytes = total;
                t.progress = prog;
                t.speed_text = spd;
                t.eta_text = eta;
                t.status_note = if total > 0 {
                    format!("جاري التحميل... {}%", (prog * 100.0).round() as u32)
                } else {
                    format!("جاري التحميل... {}", rf_core::format::size(done))
                };
            });
        }
    }
    let _ = file.flush();
    update_task(task_id, |t| {
        t.done_bytes = done;
        if t.total_bytes == 0 {
            t.total_bytes = done;
        }
    });
    Ok(())
}

/// Starts the loopback-only HTTP bridge on 127.0.0.1:16899 (0% CPU when idle).
pub fn start_bridge() {
    if BRIDGE_STARTED.swap(true, Ordering::AcqRel) {
        return;
    }
    let _ = std::thread::Builder::new().name("barq-dl-bridge".into()).spawn(|| {
        let Ok(listener) = TcpListener::bind(("127.0.0.1", BRIDGE_PORT)) else {
            log::warn!("barq_download: port {BRIDGE_PORT} already in use");
            return;
        };
        BRIDGE_ONLINE.store(true, Ordering::Relaxed);
        log::info!("barq_download: browser extension bridge listening on 127.0.0.1:{BRIDGE_PORT}");
        for stream in listener.incoming().flatten() {
            let _ = std::thread::spawn(move || handle_http(stream));
        }
    });
}

fn handle_http(mut stream: TcpStream) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
    let mut buf = vec![0u8; 32768];
    let n = match stream.read(&mut buf) {
        Ok(n) if n > 0 => n,
        _ => return,
    };
    let raw = String::from_utf8_lossy(&buf[..n]);
    let mut lines = raw.lines();
    let req_line = lines.next().unwrap_or("");
    let mut parts = req_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let path = parts.next().unwrap_or("/");

    if method == "OPTIONS" {
        let _ = write_http(&mut stream, "204 No Content", "");
        return;
    }

    if method == "GET" && path.starts_with("/api/ping") {
        let active = TASKS.lock().iter().filter(|t| matches!(t.status, TaskStatus::Preparing | TaskStatus::Running)).count();
        let body = serde_json::json!({
            "ok": true,
            "app": "Barq Files",
            "version": "1.0",
            "ytdlp": ytdlp_available(),
            "aria2": aria2_available(),
            "active": active,
        })
        .to_string();
        let _ = write_http(&mut stream, "200 OK", &body);
        return;
    }

    if method == "POST" && path.starts_with("/api/download") {
        let body = raw.split("\r\n\r\n").nth(1).or_else(|| raw.split("\n\n").nth(1)).unwrap_or("");
        match serde_json::from_str::<IncomingRequest>(body) {
            Ok(req) if !req.url.trim().is_empty() => {
                let id = enqueue(req);
                let resp = serde_json::json!({ "ok": true, "id": id }).to_string();
                let _ = write_http(&mut stream, "200 OK", &resp);
            }
            _ => {
                let _ = write_http(&mut stream, "400 Bad Request", r#"{"ok":false,"error":"invalid url"}"#);
            }
        }
        return;
    }

    let _ = write_http(&mut stream, "404 Not Found", r#"{"ok":false}"#);
}

fn write_http(stream: &mut TcpStream, status: &str, body: &str) -> std::io::Result<()> {
    let resp = format!(
        "HTTP/1.1 {status}\r\n\
         Content-Type: application/json; charset=utf-8\r\n\
         Access-Control-Allow-Origin: *\r\n\
         Access-Control-Allow-Methods: GET, POST, OPTIONS\r\n\
         Access-Control-Allow-Headers: Content-Type\r\n\
         Content-Length: {}\r\n\
         Connection: close\r\n\r\n\
         {body}",
        body.len()
    );
    stream.write_all(resp.as_bytes())
}
