//! Barq Download (برق داونلود) — Native Rust IDM-style multi-segment download manager
//! with real Pause/Resume, configurable parallel segments (4 / 8 / 16 / 32),
//! IDM-style per-category save folders, standalone floating download popup window,
//! and a zero-CPU loopback HTTP bridge (127.0.0.1:16899) for Chrome/Edge/Brave/Firefox.

use std::collections::HashSet;
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

use gpui_kit::assets::IconName as L;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};

use crate::theme::{self, Palette};

pub const BRIDGE_PORT: u16 = 16899;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BarqDownloadConfig {
    /// Number of parallel connections/segments per file (4, 8, 16, 32).
    pub segments: u8,
    /// Automatically open the standalone IDM-style floating download window on new downloads.
    pub show_popup: bool,
    pub dir_archives: String,
    pub dir_videos: String,
    pub dir_programs: String,
    pub dir_music: String,
    pub dir_documents: String,
    pub dir_general: String,
}

impl Default for BarqDownloadConfig {
    fn default() -> Self {
        let base = dirs::download_dir()
            .unwrap_or_else(|| PathBuf::from(r"C:\Downloads"))
            .join("Barq Downloads");
        Self {
            segments: 16,
            show_popup: true,
            dir_archives: base.join("المضغوطات").to_string_lossy().into_owned(),
            dir_videos: base.join("الفيديوهات").to_string_lossy().into_owned(),
            dir_programs: base.join("البرامج").to_string_lossy().into_owned(),
            dir_music: base.join("الموسيقى").to_string_lossy().into_owned(),
            dir_documents: base.join("المستندات").to_string_lossy().into_owned(),
            dir_general: base.join("ملفات عامة").to_string_lossy().into_owned(),
        }
    }
}

fn config_path() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("rustyfiles")
        .join("barq_download_config.json")
}

static CONFIG: LazyLock<Mutex<BarqDownloadConfig>> = LazyLock::new(|| {
    let p = config_path();
    let cfg = std::fs::read_to_string(&p)
        .ok()
        .and_then(|s| serde_json::from_str::<BarqDownloadConfig>(&s).ok())
        .unwrap_or_default();
    Mutex::new(cfg)
});

pub fn config() -> BarqDownloadConfig {
    CONFIG.lock().clone()
}

pub fn update_config(f: impl FnOnce(&mut BarqDownloadConfig)) {
    let mut g = CONFIG.lock();
    f(&mut g);
    let snap = g.clone();
    drop(g);
    let p = config_path();
    if let Some(parent) = p.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(txt) = serde_json::to_string_pretty(&snap) {
        let _ = std::fs::write(p, txt);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Category {
    Archives,
    Videos,
    Programs,
    Music,
    Documents,
    General,
}

impl Category {
    pub fn label_ar(self) -> &'static str {
        match self {
            Self::Archives => "المضغوطات",
            Self::Videos => "الفيديوهات",
            Self::Programs => "البرامج",
            Self::Music => "الموسيقى",
            Self::Documents => "المستندات",
            Self::General => "ملفات عامة",
        }
    }

    pub fn from_filename(name: &str) -> Self {
        let ext = Path::new(name)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        match ext.as_str() {
            "zip" | "rar" | "7z" | "tar" | "gz" | "xz" | "iso" | "bz2" => Self::Archives,
            "mp4" | "mkv" | "webm" | "avi" | "mov" | "flv" | "wmv" | "ts" | "m4v" => Self::Videos,
            "exe" | "msi" | "msix" | "appx" | "apk" | "dmg" | "deb" => Self::Programs,
            "mp3" | "wav" | "flac" | "aac" | "ogg" | "m4a" | "opus" => Self::Music,
            "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "txt" | "csv" => Self::Documents,
            _ => Self::General,
        }
    }

    pub fn dir_from_config(self, cfg: &BarqDownloadConfig) -> PathBuf {
        let s = match self {
            Self::Archives => &cfg.dir_archives,
            Self::Videos => &cfg.dir_videos,
            Self::Programs => &cfg.dir_programs,
            Self::Music => &cfg.dir_music,
            Self::Documents => &cfg.dir_documents,
            Self::General => &cfg.dir_general,
        };
        PathBuf::from(s)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TaskStatus {
    Preparing,
    Running,
    Paused,
    Done,
    Error,
    Cancelled,
}

#[derive(Clone, Debug)]
pub struct SegmentState {
    pub start: u64,
    pub end: u64, // inclusive
    pub current: u64,
}

impl SegmentState {
    pub fn fraction(&self) -> f32 {
        let len = self.end.saturating_sub(self.start).saturating_add(1);
        if len == 0 {
            return 1.0;
        }
        let done = self.current.saturating_sub(self.start).min(len);
        (done as f32 / len as f32).clamp(0.0, 1.0)
    }

    pub fn finished(&self) -> bool {
        self.current > self.end
    }
}

#[derive(Clone, Debug)]
pub struct DownloadTask {
    pub id: u64,
    pub url: String,
    pub referer: Option<String>,
    pub user_agent: Option<String>,
    pub cookie: Option<String>,
    pub name: String,
    pub category: Category,
    pub status: TaskStatus,
    pub resumable: bool,
    pub segment_count: u8,
    pub segments: Vec<SegmentState>,
    pub progress: f32,
    pub done_bytes: u64,
    pub total_bytes: u64,
    pub speed_text: String,
    pub eta_text: String,
    pub status_note: String,
    pub save_dir: PathBuf,
    pub dest_path: PathBuf,
    pub part_path: PathBuf,
    pub stop_flag: Arc<AtomicBool>,
    pub pause_flag: Arc<AtomicBool>,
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
}

static NEXT_ID: AtomicU64 = AtomicU64::new(1);
static TASKS: LazyLock<Mutex<Vec<DownloadTask>>> = LazyLock::new(|| Mutex::new(Vec::new()));
static BRIDGE_STARTED: AtomicBool = AtomicBool::new(false);
static BRIDGE_ONLINE: AtomicBool = AtomicBool::new(false);
static POPUP_WINDOWS: LazyLock<Mutex<HashSet<WindowId>>> = LazyLock::new(|| Mutex::new(HashSet::new()));
static POPUP_TX: LazyLock<Mutex<Option<futures::channel::mpsc::UnboundedSender<u64>>>> = LazyLock::new(|| Mutex::new(None));

pub fn bridge_online() -> bool {
    BRIDGE_ONLINE.load(Ordering::Relaxed)
}

pub fn is_popup_window(id: WindowId) -> bool {
    POPUP_WINDOWS.lock().contains(&id)
}

pub fn tasks_snapshot() -> Vec<DownloadTask> {
    TASKS.lock().clone()
}

pub fn task_by_id(id: u64) -> Option<DownloadTask> {
    TASKS.lock().iter().find(|t| t.id == id).cloned()
}

pub fn clear_finished() {
    TASKS.lock().retain(|t| matches!(t.status, TaskStatus::Preparing | TaskStatus::Running | TaskStatus::Paused));
}

pub fn pause_task(id: u64) {
    let mut g = TASKS.lock();
    if let Some(t) = g.iter_mut().find(|t| t.id == id) {
        if matches!(t.status, TaskStatus::Preparing | TaskStatus::Running) {
            t.pause_flag.store(true, Ordering::Relaxed);
            t.status = TaskStatus::Paused;
            t.speed_text.clear();
            t.eta_text.clear();
            t.status_note = "متوقف مؤقتاً — اضغط استئناف للمتابعة".into();
        }
    }
}

pub fn resume_task(id: u64) {
    let mut g = TASKS.lock();
    let Some(t) = g.iter_mut().find(|t| t.id == id) else { return };
    if !matches!(t.status, TaskStatus::Paused | TaskStatus::Error) {
        return;
    }
    t.pause_flag.store(false, Ordering::Relaxed);
    t.stop_flag.store(false, Ordering::Relaxed);
    t.status = TaskStatus::Running;
    t.status_note = "جاري استئناف التحميل...".into();
    drop(g);

    let _ = std::thread::Builder::new()
        .name(format!("barq-dl-resume-{id}"))
        .spawn(move || run_download_worker(id));
}

pub fn cancel_task(id: u64) {
    let mut g = TASKS.lock();
    if let Some(t) = g.iter_mut().find(|t| t.id == id) {
        t.stop_flag.store(true, Ordering::Relaxed);
        t.pause_flag.store(false, Ordering::Relaxed);
        if matches!(t.status, TaskStatus::Preparing | TaskStatus::Running | TaskStatus::Paused) {
            t.status = TaskStatus::Cancelled;
            t.speed_text.clear();
            t.eta_text.clear();
            t.status_note = "تم إلغاء التحميل".into();
            let part = t.part_path.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(250));
                let _ = std::fs::remove_file(part);
            });
        }
    }
}

/// Ready-to-load browser extension directory.
pub fn extension_dir() -> Option<PathBuf> {
    if let Some(local) = dirs::data_local_dir() {
        let installed = local.join("rustyfiles").join("barq-download-extension");
        if installed.join("manifest.json").exists() {
            return Some(installed);
        }
    }
    let repo = PathBuf::from(r"E:\rustyfiles-main\rustyfiles-main\browser-extension\barq-download");
    if repo.join("manifest.json").exists() {
        return Some(repo);
    }
    None
}

/// Percent-decodes URL filenames (e.g. `Setup%20Lite.zip` -> `Setup Lite.zip`).
fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(val) = u8::from_str_radix(hex, 16) {
                    out.push(val);
                    i += 3;
                    continue;
                }
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn sanitize_filename(s: &str) -> String {
    let decoded = percent_decode(s);
    let mut out: String = decoded
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    if out.trim().is_empty() {
        out = "barq_download.bin".to_string();
    }
    out
}

fn guess_name_from_url(url: &str) -> String {
    let clean = url.split('?').next().unwrap_or(url).trim_end_matches('/');
    if let Some(last) = clean.rsplit('/').next() {
        if !last.is_empty() && last.len() <= 180 && !last.contains(':') {
            return sanitize_filename(last);
        }
    }
    "barq_download.bin".to_string()
}

fn unique_dest_path(dir: &Path, name: &str) -> PathBuf {
    let dest = dir.join(name);
    if !dest.exists() {
        return dest;
    }
    let stem = dest.file_stem().and_then(|s| s.to_str()).unwrap_or("file").to_string();
    let ext = dest.extension().and_then(|s| s.to_str()).unwrap_or("").to_string();
    for n in 1..1000u32 {
        let cand = if ext.is_empty() {
            dir.join(format!("{stem} ({n})"))
        } else {
            dir.join(format!("{stem} ({n}).{ext}"))
        };
        if !cand.exists() {
            return cand;
        }
    }
    dest
}

pub fn enqueue(req: IncomingRequest) -> u64 {
    let cfg = config();
    let url = req.url.trim().to_string();
    let name = req
        .filename
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .map(sanitize_filename)
        .unwrap_or_else(|| guess_name_from_url(&url));
    let category = Category::from_filename(&name);
    let save_dir = category.dir_from_config(&cfg);
    let _ = std::fs::create_dir_all(&save_dir);
    let dest_path = unique_dest_path(&save_dir, &name);
    let final_name = dest_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(&name)
        .to_string();
    let part_path = save_dir.join(format!("{final_name}.barqpart"));

    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    let task = DownloadTask {
        id,
        url,
        referer: req.referer,
        user_agent: req.user_agent,
        cookie: req.cookie,
        name: final_name,
        category,
        status: TaskStatus::Preparing,
        resumable: false,
        segment_count: cfg.segments.clamp(1, 32),
        segments: Vec::new(),
        progress: 0.0,
        done_bytes: 0,
        total_bytes: 0,
        speed_text: String::new(),
        eta_text: String::new(),
        status_note: "جاري الاتصال بالخادم وفحص إمكانية التقسيم...".into(),
        save_dir,
        dest_path,
        part_path,
        stop_flag: Arc::new(AtomicBool::new(false)),
        pause_flag: Arc::new(AtomicBool::new(false)),
    };
    TASKS.lock().insert(0, task);

    // Pop open standalone IDM-style floating window if enabled
    if cfg.show_popup {
        if let Some(tx) = POPUP_TX.lock().as_ref() {
            let _ = tx.unbounded_send(id);
        }
    }

    let _ = std::thread::Builder::new()
        .name(format!("barq-dl-{id}"))
        .spawn(move || run_download_worker(id));
    id
}

fn update_task(id: u64, f: impl FnOnce(&mut DownloadTask)) {
    let mut g = TASKS.lock();
    if let Some(t) = g.iter_mut().find(|t| t.id == id) {
        f(t);
    }
}

fn apply_headers(
    mut req: ureq::RequestBuilder<ureq::typestate::WithoutBody>,
    referer: Option<&str>,
    user_agent: Option<&str>,
    cookie: Option<&str>,
) -> ureq::RequestBuilder<ureq::typestate::WithoutBody> {
    if let Some(ua) = user_agent.filter(|s| !s.trim().is_empty()) {
        req = req.header("User-Agent", ua.trim());
    } else {
        req = req.header("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64) BarqDownload/2.0");
    }
    if let Some(rf) = referer.filter(|s| !s.trim().is_empty()) {
        req = req.header("Referer", rf.trim());
    }
    if let Some(ck) = cookie.filter(|s| !s.trim().is_empty()) {
        req = req.header("Cookie", ck.trim());
    }
    req
}

/// Probes the URL with Range: bytes=0-0 to determine total size & resumability cleanly.
fn probe_url(url: &str, referer: Option<&str>, ua: Option<&str>, cookie: Option<&str>) -> (u64, bool) {
    let req = apply_headers(ureq::get(url), referer, ua, cookie).header("Range", "bytes=0-0");
    if let Ok(resp) = req.call() {
        let status = resp.status().as_u16();
        if status == 206 {
            if let Some(cr) = resp.headers().get("content-range").and_then(|v| v.to_str().ok()) {
                if let Some(total_str) = cr.rsplit('/').next() {
                    if let Ok(total) = total_str.trim().parse::<u64>() {
                        return (total, true);
                    }
                }
            }
        }
        let total = resp
            .headers()
            .get("content-length")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(0);
        let accept_ranges = resp
            .headers()
            .get("accept-ranges")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.eq_ignore_ascii_case("bytes"));
        return (total, accept_ranges && total > 0);
    }
    (0, false)
}

fn run_download_worker(id: u64) {
    let Some(snap) = task_by_id(id) else { return };
    if snap.stop_flag.load(Ordering::Relaxed) || snap.pause_flag.load(Ordering::Relaxed) {
        return;
    }

    // Initialize segments if this is the first start (not a resume)
    let mut segments = snap.segments.clone();
    let mut total = snap.total_bytes;
    let mut resumable = snap.resumable;

    if segments.is_empty() {
        let (probed_total, probed_resumable) = probe_url(
            &snap.url,
            snap.referer.as_deref(),
            snap.user_agent.as_deref(),
            snap.cookie.as_deref(),
        );
        total = probed_total;
        resumable = probed_resumable;

        if resumable && total >= 512 * 1024 && snap.segment_count > 1 {
            let n = (snap.segment_count as u64).min((total / (256 * 1024)).max(1)).clamp(1, 32);
            let chunk = total / n;
            for i in 0..n {
                let start = i * chunk;
                let end = if i + 1 == n { total - 1 } else { (i + 1) * chunk - 1 };
                segments.push(SegmentState { start, end, current: start });
            }
        } else if total > 0 {
            segments.push(SegmentState { start: 0, end: total - 1, current: 0 });
        }

        // Pre-allocate or open the .barqpart file
        if let Ok(f) = OpenOptions::new().create(true).write(true).open(&snap.part_path) {
            if total > 0 {
                let _ = f.set_len(total);
            }
        }

        update_task(id, |t| {
            t.total_bytes = total;
            t.resumable = resumable;
            t.segments = segments.clone();
            t.status = TaskStatus::Running;
            t.status_note = if segments.len() > 1 {
                format!("تحميل سريع متعدد الأجزاء ({} اتصال)...", segments.len())
            } else {
                "جاري التحميل...".into()
            };
        });
    } else {
        update_task(id, |t| {
            t.status = TaskStatus::Running;
            t.status_note = format!("جاري استئناف التحميل ({} جزء)...", t.segments.len().max(1));
        });
    }

    if !resumable || segments.len() <= 1 {
        run_single_stream(id);
        return;
    }

    // Multi-segment parallel download!
    let shared_file = match OpenOptions::new().create(true).write(true).open(&snap.part_path) {
        Ok(f) => Arc::new(f),
        Err(e) => {
            update_task(id, |t| {
                t.status = TaskStatus::Error;
                t.status_note = format!("تعذر فتح ملف الحفظ: {e}");
            });
            return;
        }
    };

    let seg_states: Vec<Arc<AtomicU64>> = segments.iter().map(|s| Arc::new(AtomicU64::new(s.current))).collect();
    let initial_done: u64 = segments.iter().map(|s| s.current.saturating_sub(s.start)).sum();
    let total_done = Arc::new(AtomicU64::new(initial_done));
    let failed_err: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    let active_workers = Arc::new(AtomicU64::new(0));

    let mut handles = Vec::new();
    for (idx, seg) in segments.iter().enumerate() {
        if seg.finished() {
            continue;
        }
        let seg_start = seg.start;
        let seg_end = seg.end;
        let seg_cur = seg_states[idx].clone();
        let file = shared_file.clone();
        let url = snap.url.clone();
        let referer = snap.referer.clone();
        let ua = snap.user_agent.clone();
        let cookie = snap.cookie.clone();
        let stop = snap.stop_flag.clone();
        let pause = snap.pause_flag.clone();
        let done_ctr = total_done.clone();
        let err_slot = failed_err.clone();
        let workers = active_workers.clone();

        workers.fetch_add(1, Ordering::Relaxed);
        let h = std::thread::spawn(move || {
            let _guard = scopeguard_dec(workers);
            let cur = seg_cur.load(Ordering::Relaxed);
            if cur > seg_end {
                return;
            }
            let range_hdr = format!("bytes={cur}-{seg_end}");
            let req = apply_headers(ureq::get(&url), referer.as_deref(), ua.as_deref(), cookie.as_deref())
                .header("Range", &range_hdr);
            let resp = match req.call() {
                Ok(r) => r,
                Err(e) => {
                    let mut g = err_slot.lock();
                    if g.is_none() {
                        *g = Some(format!("انقطع أحد الاتصالات: {e}"));
                    }
                    return;
                }
            };
            let mut reader = resp.into_body().into_reader();
            let mut buf = [0u8; 65536];
            let mut pos = cur;
            while pos <= seg_end {
                if stop.load(Ordering::Relaxed) || pause.load(Ordering::Relaxed) {
                    return;
                }
                let want = ((seg_end - pos + 1) as usize).min(buf.len());
                match reader.read(&mut buf[..want]) {
                    Ok(0) => break,
                    Ok(n) => {
                        #[cfg(windows)]
                        {
                            use std::os::windows::fs::FileExt;
                            if let Err(e) = file.seek_write(&buf[..n], pos) {
                                let mut g = err_slot.lock();
                                if g.is_none() {
                                    *g = Some(format!("خطأ في الكتابة للقرص: {e}"));
                                }
                                return;
                            }
                        }
                        pos += n as u64;
                        seg_cur.store(pos, Ordering::Relaxed);
                        done_ctr.fetch_add(n as u64, Ordering::Relaxed);
                    }
                    Err(e) => {
                        let mut g = err_slot.lock();
                        if g.is_none() {
                            *g = Some(format!("انقطع الاتصال: {e}"));
                        }
                        return;
                    }
                }
            }
            let _ = seg_start;
        });
        handles.push(h);
    }

    // Live UI progress updater while workers run
    let started = Instant::now();
    while active_workers.load(Ordering::Relaxed) > 0 {
        std::thread::sleep(Duration::from_millis(160));
        let now_done = total_done.load(Ordering::Relaxed);
        let session_bytes = now_done.saturating_sub(initial_done);
        let elapsed = started.elapsed().as_secs_f64().max(0.1);
        let bps = session_bytes as f64 / elapsed;
        let prog = if total > 0 { (now_done as f32 / total as f32).clamp(0.0, 1.0) } else { 0.0 };
        let spd = crate::transfer_view::speed_text(bps);
        let eta = if total > now_done && bps > 1.0 {
            let rem = ((total - now_done) as f64 / bps) as u64;
            if rem >= 3600 {
                format!("{}h {}m", rem / 3600, (rem % 3600) / 60)
            } else if rem >= 60 {
                format!("{}m {}s", rem / 60, rem % 60)
            } else {
                format!("{rem}s")
            }
        } else {
            String::new()
        };
        let active_n = active_workers.load(Ordering::Relaxed);
        update_task(id, |t| {
            for (i, seg) in t.segments.iter_mut().enumerate() {
                if let Some(a) = seg_states.get(i) {
                    seg.current = a.load(Ordering::Relaxed);
                }
            }
            t.done_bytes = now_done;
            t.progress = prog;
            if t.status == TaskStatus::Running {
                t.speed_text = spd;
                t.eta_text = eta;
                t.status_note = format!("جاري التحميل ({active_n} أجزاء نشطة) · {}%", (prog * 100.0).round() as u32);
            }
        });
    }

    for h in handles {
        let _ = h.join();
    }
    let _ = shared_file.sync_data();
    drop(shared_file);

    // Save final segment offsets
    let all_done = seg_states.iter().enumerate().all(|(i, a)| a.load(Ordering::Relaxed) > segments[i].end);
    update_task(id, |t| {
        for (i, seg) in t.segments.iter_mut().enumerate() {
            if let Some(a) = seg_states.get(i) {
                seg.current = a.load(Ordering::Relaxed);
            }
        }
        t.done_bytes = total_done.load(Ordering::Relaxed);
    });

    if snap.stop_flag.load(Ordering::Relaxed) {
        let _ = std::fs::remove_file(&snap.part_path);
        return;
    }
    if snap.pause_flag.load(Ordering::Relaxed) {
        update_task(id, |t| {
            t.status = TaskStatus::Paused;
            t.speed_text.clear();
            t.eta_text.clear();
            t.status_note = "متوقف مؤقتاً — يمكنك الاستئناف من نفس النقطة".into();
        });
        return;
    }
    if let Some(err) = failed_err.lock().take() {
        update_task(id, |t| {
            t.status = TaskStatus::Error;
            t.speed_text.clear();
            t.eta_text.clear();
            t.status_note = format!("{err} (اضغط استئناف للمتابعة)");
        });
        return;
    }
    if all_done {
        let _ = std::fs::rename(&snap.part_path, &snap.dest_path);
        update_task(id, |t| {
            t.status = TaskStatus::Done;
            t.progress = 1.0;
            t.done_bytes = total;
            t.speed_text.clear();
            t.eta_text.clear();
            t.status_note = "اكتمل التحميل بنجاح".into();
        });
    }
}

struct DecGuard(Arc<AtomicU64>);
impl Drop for DecGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}
fn scopeguard_dec(a: Arc<AtomicU64>) -> DecGuard {
    DecGuard(a)
}

fn run_single_stream(id: u64) {
    let Some(snap) = task_by_id(id) else { return };
    let start_offset = if snap.resumable && snap.part_path.exists() {
        snap.done_bytes
    } else {
        0
    };
    let mut req = apply_headers(
        ureq::get(&snap.url),
        snap.referer.as_deref(),
        snap.user_agent.as_deref(),
        snap.cookie.as_deref(),
    );
    if start_offset > 0 {
        req = req.header("Range", &format!("bytes={start_offset}-"));
    }
    let resp = match req.call() {
        Ok(r) => r,
        Err(e) => {
            update_task(id, |t| {
                t.status = TaskStatus::Error;
                t.status_note = format!("فشل الاتصال: {e}");
            });
            return;
        }
    };
    let total = if snap.total_bytes > 0 {
        snap.total_bytes
    } else {
        resp.headers()
            .get("content-length")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.parse::<u64>().ok())
            .map(|cl| cl + start_offset)
            .unwrap_or(0)
    };
    let mut file = match OpenOptions::new().create(true).write(true).append(start_offset > 0).truncate(start_offset == 0).open(&snap.part_path) {
        Ok(f) => f,
        Err(e) => {
            update_task(id, |t| {
                t.status = TaskStatus::Error;
                t.status_note = format!("تعذر فتح الملف: {e}");
            });
            return;
        }
    };
    let mut reader = resp.into_body().into_reader();
    let mut buf = [0u8; 65536];
    let mut done = start_offset;
    let started = Instant::now();
    let mut last_ui = Instant::now();

    loop {
        if snap.stop_flag.load(Ordering::Relaxed) {
            drop(file);
            let _ = std::fs::remove_file(&snap.part_path);
            return;
        }
        if snap.pause_flag.load(Ordering::Relaxed) {
            let _ = file.flush();
            update_task(id, |t| {
                t.done_bytes = done;
                t.status = TaskStatus::Paused;
                t.speed_text.clear();
                t.eta_text.clear();
                t.status_note = "متوقف مؤقتاً — اضغط استئناف للمتابعة".into();
            });
            return;
        }
        match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                if let Err(e) = file.write_all(&buf[..n]) {
                    update_task(id, |t| {
                        t.status = TaskStatus::Error;
                        t.status_note = format!("خطأ في الكتابة: {e}");
                    });
                    return;
                }
                done += n as u64;
                if last_ui.elapsed() >= Duration::from_millis(160) {
                    last_ui = Instant::now();
                    let elapsed = started.elapsed().as_secs_f64().max(0.05);
                    let bps = done.saturating_sub(start_offset) as f64 / elapsed;
                    let prog = if total > 0 { (done as f32 / total as f32).clamp(0.0, 1.0) } else { 0.0 };
                    let spd = crate::transfer_view::speed_text(bps);
                    let eta = if total > done && bps > 1.0 {
                        let rem = ((total - done) as f64 / bps) as u64;
                        if rem >= 60 { format!("{}m {}s", rem / 60, rem % 60) } else { format!("{rem}s") }
                    } else {
                        String::new()
                    };
                    update_task(id, |t| {
                        t.done_bytes = done;
                        t.total_bytes = total;
                        t.progress = prog;
                        if let Some(seg) = t.segments.first_mut() {
                            seg.current = done;
                        }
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
            Err(e) => {
                update_task(id, |t| {
                    t.done_bytes = done;
                    t.status = TaskStatus::Error;
                    t.status_note = format!("انقطع الاتصال: {e}");
                });
                return;
            }
        }
    }
    let _ = file.flush();
    drop(file);
    let _ = std::fs::rename(&snap.part_path, &snap.dest_path);
    update_task(id, |t| {
        t.status = TaskStatus::Done;
        t.progress = 1.0;
        t.done_bytes = done;
        if t.total_bytes == 0 {
            t.total_bytes = done;
        }
        t.speed_text.clear();
        t.eta_text.clear();
        t.status_note = "اكتمل التحميل بنجاح".into();
    });
}

// ============================================================================
// Standalone IDM-Style Floating Download Popup Window
// ============================================================================

pub fn start_popup_listener(cx: &mut App) {
    use futures::StreamExt as _;
    let (tx, mut rx) = futures::channel::mpsc::unbounded::<u64>();
    *POPUP_TX.lock() = Some(tx);
    cx.spawn(async move |cx| {
        while let Some(task_id) = rx.next().await {
            let _ = cx.update(|cx| open_popup(task_id, cx));
        }
    })
    .detach();
}

pub fn open_popup(task_id: u64, cx: &mut App) {
    let bounds = WindowBounds::centered(None, size(px(540.), px(325.)), cx);
    let options = WindowOptions {
        window_bounds: Some(bounds),
        window_min_size: Some(size(px(460.), px(290.))),
        window_background: crate::theme::cleartype_material(WindowBackgroundAppearance::MicaBackdrop),
        ..gpui_kit::component::TitleBar::window_options()
    };
    let opened = cx.open_window(options, move |window, cx| {
        window.set_window_title("برق داونلود — Barq Download");
        let wid = window.window_handle().window_id();
        POPUP_WINDOWS.lock().insert(wid);
        cx.new(|cx| DownloadPopupView::new(task_id, wid, cx))
    });
    cx.spawn(async move |_| {
        let _ = opened.await;
    })
    .detach();
}

struct DownloadPopupView {
    task_id: u64,
    wid: WindowId,
    _poll: Task<()>,
}

impl DownloadPopupView {
    fn new(task_id: u64, wid: WindowId, cx: &mut Context<Self>) -> Self {
        let poll = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(200)).await;
                let keep = this.update(cx, |_, cx| {
                    cx.notify();
                    true
                });
                if keep.is_err() {
                    break;
                }
            }
        });
        Self { task_id, wid, _poll: poll }
    }
}

impl Drop for DownloadPopupView {
    fn drop(&mut self) {
        POPUP_WINDOWS.lock().remove(&self.wid);
    }
}

impl Render for DownloadPopupView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::for_window(window);
        let Some(t) = task_by_id(self.task_id) else {
            return div().size_full().bg(p.content_bg).into_any_element();
        };
        let id = t.id;
        let running = matches!(t.status, TaskStatus::Preparing | TaskStatus::Running);
        let paused = t.status == TaskStatus::Paused;
        let error = t.status == TaskStatus::Error;
        let done = t.status == TaskStatus::Done;
        let bar_color: Hsla = match t.status {
            TaskStatus::Done => rgb(0x10B981).into(),
            TaskStatus::Paused => rgb(0xF59E0B).into(),
            TaskStatus::Error => p.danger,
            TaskStatus::Cancelled => p.text_tertiary,
            _ => p.accent,
        };
        let pct = (t.progress * 100.0).round() as u32;
        let save_dir = t.save_dir.clone();
        let dest_path = t.dest_path.clone();

        // IDM-style multi-segment visual bar
        let mut seg_strip = h_flex().w_full().h(px(10.)).gap(px(2.)).items_center();
        if t.segments.len() > 1 {
            for seg in &t.segments {
                let f = seg.fraction();
                seg_strip = seg_strip.child(
                    div()
                        .flex_1()
                        .h_full()
                        .rounded(px(2.))
                        .bg(p.pressed)
                        .overflow_hidden()
                        .child(div().h_full().bg(bar_color).w(relative(f))),
                );
            }
        } else {
            seg_strip = seg_strip.child(
                div()
                    .flex_1()
                    .h_full()
                    .rounded_full()
                    .bg(p.pressed)
                    .overflow_hidden()
                    .child(div().h_full().rounded_full().bg(bar_color).w(relative(t.progress.clamp(0.0, 1.0)))),
            );
        }

        let stat_row = |label: &'static str, val: String, accent: Option<Hsla>| {
            h_flex()
                .w_full()
                .justify_between()
                .text_xs()
                .child(div().text_color(accent.unwrap_or(p.text)).font_weight(FontWeight::MEDIUM).child(val))
                .child(div().text_color(p.text_secondary).child(label))
        };

        v_flex()
            .size_full()
            .bg(p.content_bg)
            .text_color(p.text)
            .child(
                gpui_kit::component::TitleBar::new()
                    .h(theme::TITLEBAR_H)
                    .bg(p.titlebar_bg)
                    .border_color(transparent_black())
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .text_xs()
                            .text_color(p.text_secondary)
                            .child(Icon::new(L::ArrowDownToLine).size(px(13.)).text_color(p.accent))
                            .child(format!("برق داونلود — {pct}%")),
                    ),
            )
            .child(
                v_flex()
                    .flex_1()
                    .px_5()
                    .py_3()
                    .gap_3()
                    // Filename + category badge
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .px_2()
                                    .py_0p5()
                                    .rounded(px(5.))
                                    .bg(bar_color.opacity(0.16))
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(bar_color)
                                    .child(t.category.label_ar()),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_right()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .child(t.name.clone()),
                            ),
                    )
                    // IDM-style stats card
                    .child(
                        v_flex()
                            .p_3()
                            .gap_1p5()
                            .rounded(theme::RADIUS)
                            .bg(p.tile_bg)
                            .border_1()
                            .border_color(p.border)
                            .child(stat_row("الحالة:", t.status_note.clone(), Some(bar_color)))
                            .child(stat_row(
                                "حجم الملف:",
                                if t.total_bytes > 0 {
                                    format!("{} / {}", rf_core::format::size(t.done_bytes), rf_core::format::size(t.total_bytes))
                                } else {
                                    rf_core::format::size(t.done_bytes)
                                },
                                None,
                            ))
                            .child(stat_row(
                                "سرعة التحميل:",
                                if t.speed_text.is_empty() { "—".into() } else { t.speed_text.clone() },
                                Some(p.accent),
                            ))
                            .child(stat_row(
                                "الوقت المتبقي:",
                                if t.eta_text.is_empty() { "—".into() } else { t.eta_text.clone() },
                                None,
                            ))
                            .child(stat_row(
                                "إمكانية الاستئناف:",
                                if t.resumable {
                                    format!("نعم ({} أجزاء)", t.segments.len().max(1))
                                } else {
                                    "غير مدعومة من الخادم".into()
                                },
                                None,
                            )),
                    )
                    // Overall + segmented progress
                    .child(
                        v_flex()
                            .gap_1()
                            .child(
                                h_flex()
                                    .justify_between()
                                    .text_xs()
                                    .text_color(p.text_secondary)
                                    .child(format!("{pct}%"))
                                    .child(if t.segments.len() > 1 { "تقدم الأجزاء المتوازية" } else { "التقدم الإجمالي" }),
                            )
                            .child(seg_strip),
                    )
                    // Bottom IDM action buttons
                    .child(
                        h_flex()
                            .pt_1()
                            .gap_2()
                            .items_center()
                            .justify_end()
                            .when(running, |d| {
                                d.child(
                                    h_flex()
                                        .id("pop-pause")
                                        .px_3()
                                        .py_1p5()
                                        .gap_1p5()
                                        .items_center()
                                        .rounded(theme::RADIUS_SM)
                                        .bg(rgb(0xF59E0B).opacity(0.16))
                                        .border_1()
                                        .border_color(rgb(0xF59E0B).opacity(0.4))
                                        .text_xs()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rgb(0xFBBF24))
                                        .cursor_pointer()
                                        .hover(|s| s.bg(rgb(0xF59E0B).opacity(0.28)))
                                        .child(Icon::new(L::Pause).size(px(13.)))
                                        .child("إيقاف مؤقت")
                                        .on_click(cx.listener(move |_, _, _, cx| {
                                            pause_task(id);
                                            cx.notify();
                                        })),
                                )
                            })
                            .when(paused || error, |d| {
                                d.child(
                                    h_flex()
                                        .id("pop-resume")
                                        .px_3()
                                        .py_1p5()
                                        .gap_1p5()
                                        .items_center()
                                        .rounded(theme::RADIUS_SM)
                                        .bg(p.accent.opacity(0.20))
                                        .border_1()
                                        .border_color(p.accent.opacity(0.5))
                                        .text_xs()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(p.accent)
                                        .cursor_pointer()
                                        .hover(|s| s.bg(p.accent.opacity(0.32)))
                                        .child(Icon::new(L::Play).size(px(13.)))
                                        .child("استئناف")
                                        .on_click(cx.listener(move |_, _, _, cx| {
                                            resume_task(id);
                                            cx.notify();
                                        })),
                                )
                            })
                            .when(done, |d| {
                                let open_file = dest_path.clone();
                                d.child(
                                    h_flex()
                                        .id("pop-open-file")
                                        .px_3()
                                        .py_1p5()
                                        .gap_1p5()
                                        .items_center()
                                        .rounded(theme::RADIUS_SM)
                                        .bg(rgb(0x10B981).opacity(0.20))
                                        .border_1()
                                        .border_color(rgb(0x10B981).opacity(0.45))
                                        .text_xs()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rgb(0x34D399))
                                        .cursor_pointer()
                                        .hover(|s| s.bg(rgb(0x10B981).opacity(0.32)))
                                        .child(Icon::new(L::ExternalLink).size(px(13.)))
                                        .child("فتح الملف")
                                        .on_click(move |_, _, _| {
                                            let f = open_file.clone();
                                            std::thread::spawn(move || {
                                                let _ = rf_win::shell::open(&f);
                                            });
                                        }),
                                )
                            })
                            .child(
                                h_flex()
                                    .id("pop-folder")
                                    .px_3()
                                    .py_1p5()
                                    .gap_1p5()
                                    .items_center()
                                    .rounded(theme::RADIUS_SM)
                                    .bg(p.hover)
                                    .border_1()
                                    .border_color(p.border)
                                    .text_xs()
                                    .text_color(p.text)
                                    .cursor_pointer()
                                    .hover(|s| s.bg(p.pressed))
                                    .child(Icon::new(L::FolderOpen).size(px(13.)))
                                    .child("فتح المجلد")
                                    .on_click(move |_, _, _| {
                                        let d = save_dir.clone();
                                        std::thread::spawn(move || {
                                            let _ = rf_win::shell::open(&d);
                                        });
                                    }),
                            )
                            .when(running || paused, |d| {
                                d.child(
                                    h_flex()
                                        .id("pop-cancel")
                                        .px_3()
                                        .py_1p5()
                                        .gap_1p5()
                                        .items_center()
                                        .rounded(theme::RADIUS_SM)
                                        .bg(p.hover)
                                        .border_1()
                                        .border_color(p.border)
                                        .text_xs()
                                        .text_color(p.danger)
                                        .cursor_pointer()
                                        .hover(|s| s.bg(p.pressed))
                                        .child(Icon::new(L::X).size(px(13.)))
                                        .child("إلغاء")
                                        .on_click(cx.listener(move |_, _, window, _| {
                                            cancel_task(id);
                                            window.remove_window();
                                        })),
                                )
                            }),
                    ),
            )
            .into_any_element()
    }
}

// ============================================================================
// Zero-CPU Loopback HTTP Bridge (127.0.0.1:16899)
// ============================================================================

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
            "version": "2.0",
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
