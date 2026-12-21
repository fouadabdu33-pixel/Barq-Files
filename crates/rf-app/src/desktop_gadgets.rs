//! Built-in Native Barq Desktop Gadgets (100% self-contained in Rust + GPUI — zero external apps!).
//!
//! 14 sleek, draggable, instantly-resizable dark-glass desktop widgets with:
//! - Smart Auto-Side & Neat Vertical Column Stacking (automatically detects whether desktop icons
//!   occupy the right or left half of the screen and stacks gadgets neatly on the opposite side!).
//! - Automatic Persistence (`%APPDATA%\rustyfiles\barq_gadgets.json`): remembers open gadgets,
//!   exact (x, y) positions, sizes, and theme across restarts and Windows reboots!
//! - 4 Glass Themes: Cyber Dark (Cyan), Royal Gold (Nibras), Neon Violet, and Emerald Glass.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

use chrono::{Datelike, NaiveDate};
use gpui_kit::assets::IconName as L;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::*;
use rf_core::format;
use rf_win::icon_flow::{self, SystemMetrics};
use serde::{Deserialize, Serialize};

use crate::theme;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum GadgetKind {
    CpuRam,
    ClockPower,
    AnalogClock,
    Battery,
    Volume,
    Drives,
    Network,
    Weather,
    Calendar,
    Stopwatch,
    QuickNotes,
    Uptime,
    QuickLaunch,
    PowerControl,
    HudBar,
}

impl GadgetKind {
    pub const ALL: &'static [Self] = &[
        Self::CpuRam,
        Self::ClockPower,
        Self::AnalogClock,
        Self::Battery,
        Self::Volume,
        Self::Drives,
        Self::Network,
        Self::Weather,
        Self::Calendar,
        Self::Stopwatch,
        Self::QuickNotes,
        Self::Uptime,
        Self::QuickLaunch,
        Self::PowerControl,
        Self::HudBar,
    ];

    pub fn title_ar(self) -> &'static str {
        match self {
            Self::CpuRam => "عداد المعالج والذاكرة",
            Self::ClockPower => "الساعة الرقمية والطاقة",
            Self::AnalogClock => "الساعة الفاخرة والتاريخ",
            Self::Battery => "عداد البطارية الذكي",
            Self::Volume => "متحكم الصوت التفاعلي",
            Self::Drives => "مراقب مساحة الأقراص",
            Self::Network => "مراقب سرعة الإنترنت",
            Self::Weather => "الطقس المحلي المباشر",
            Self::Calendar => "التقويم الشهري الذكي",
            Self::Stopwatch => "مؤقت التركيز والعمل",
            Self::QuickNotes => "قائمة المهام السريعة",
            Self::Uptime => "وقت التشغيل ومواصفات الجهاز",
            Self::QuickLaunch => "اختصارات النظام السريعة",
            Self::PowerControl => "التحكم بالطاقة والإطفاء المجدول",
            Self::HudBar => "شريط المعلومات الشامل",
        }
    }

    pub fn desc_ar(self) -> &'static str {
        match self {
            Self::CpuRam => "يعرض ضغط المعالج واستخدام الذاكرة لحظياً مع رسم بياني",
            Self::ClockPower => "يعرض الوقت والتاريخ مع أزرار فورية لقفل الشاشة أو السكون",
            Self::AnalogClock => "تصميم أنيق يعرض الوقت واليوم والتاريخ باللغة العربية",
            Self::Battery => "يعرض نسبة شحن البطارية وهل الجهاز متصل بالشاحن أم لا",
            Self::Volume => "يتيح رفع وخفض صوت الجهاز أو كتمه بضغطة مباشرة",
            Self::Drives => "يعرض المساحة المستخدمة والمتبقية في كل قرص على جهازك",
            Self::Network => "يعرض سرعة التحميل والرفع الحالية للإنترنت بالثانية",
            Self::Weather => "يعرض درجة الحرارة وحالة الجو والرطوبة لمدينتك تلقائياً",
            Self::Calendar => "يعرض أيام الشهر الحالي بالعربية ويميّز تاريخ اليوم",
            Self::Stopwatch => "ساعة إيقاف لحساب الوقت مع مؤقت تركيز 25 دقيقة",
            Self::QuickNotes => "قائمة بسيطة لمهامك اليومية يمكنك تأشير المنجز منها",
            Self::Uptime => "يعرض مدة تشغيل الجهاز منذ آخر إقلاع ومواصفات الذاكرة",
            Self::QuickLaunch => "أزرار سريعة لفتح الحاسبة والمفكرة ومدير المهام والإعدادات",
            Self::PowerControl => "إطفاء وإعادة تشغيل وسبات وسكون وإطفاء تلقائي بوقت محدد",
            Self::HudBar => "شريط أفقي رفيع يجمع الوقت والمعالج والذاكرة والبطارية والصوت",
        }
    }

    pub fn icon(self) -> L {
        match self {
            Self::CpuRam => L::Gauge,
            Self::ClockPower => L::Clock,
            Self::AnalogClock => L::Clock,
            Self::Battery => L::Zap,
            Self::Volume => L::Volume2,
            Self::Drives => L::HardDrive,
            Self::Network => L::Network,
            Self::Weather => L::Sparkles,
            Self::Calendar => L::Calendar,
            Self::Stopwatch => L::Clock,
            Self::QuickNotes => L::FileText,
            Self::Uptime => L::Monitor,
            Self::QuickLaunch => L::AppWindow,
            Self::PowerControl => L::Power,
            Self::HudBar => L::LayoutGrid,
        }
    }

    fn base_size(self) -> (f32, f32) {
        match self {
            Self::CpuRam => (248.0, 172.0),
            Self::ClockPower => (248.0, 152.0),
            Self::AnalogClock => (248.0, 140.0),
            Self::Battery => (248.0, 118.0),
            Self::Volume => (248.0, 124.0),
            Self::Drives => (248.0, 198.0),
            Self::Network => (248.0, 148.0),
            Self::Weather => (248.0, 142.0),
            Self::Calendar => (248.0, 224.0),
            Self::Stopwatch => (248.0, 148.0),
            Self::QuickNotes => (248.0, 182.0),
            Self::Uptime => (248.0, 134.0),
            Self::QuickLaunch => (248.0, 144.0),
            Self::PowerControl => (264.0, 186.0),
            Self::HudBar => (460.0, 58.0),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[repr(u8)]
pub enum GadgetTheme {
    CyberDark = 0,
    RoyalGold = 1,
    NeonViolet = 2,
    Emerald = 3,
    RubyCrimson = 4,
    OceanBlue = 5,
    ArcticFrost = 6,
    SunsetCoral = 7,
}

impl GadgetTheme {
    pub const ALL: &'static [Self] = &[
        Self::CyberDark,
        Self::RoyalGold,
        Self::NeonViolet,
        Self::Emerald,
        Self::RubyCrimson,
        Self::OceanBlue,
        Self::ArcticFrost,
        Self::SunsetCoral,
    ];

    pub fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::RoyalGold,
            2 => Self::NeonViolet,
            3 => Self::Emerald,
            4 => Self::RubyCrimson,
            5 => Self::OceanBlue,
            6 => Self::ArcticFrost,
            7 => Self::SunsetCoral,
            _ => Self::CyberDark,
        }
    }

    pub fn label_ar(self) -> &'static str {
        match self {
            Self::CyberDark => "ليلي سماوي",
            Self::RoyalGold => "ذهبي ملكي",
            Self::NeonViolet => "بنفسجي مشرق",
            Self::Emerald => "زمردي هادئ",
            Self::RubyCrimson => "ياقوتي قرمزي",
            Self::OceanBlue => "أزرق محيطي",
            Self::ArcticFrost => "زجاجي ثلجي",
            Self::SunsetCoral => "غروب نحاسي",
        }
    }

    fn palette(self) -> (Rgba, Rgba, Hsla) {
        // (bg, border, primary accent)
        match self {
            Self::CyberDark => (gpui_kit::rgba(0x0B1221E8), gpui_kit::rgba(0x38BDF85A), gpui_kit::rgb(0x38BDF8).into()),
            Self::RoyalGold => (gpui_kit::rgba(0x14110CEB), gpui_kit::rgba(0xF59E0B66), gpui_kit::rgb(0xFBBF24).into()),
            Self::NeonViolet => (gpui_kit::rgba(0x130D24EB), gpui_kit::rgba(0xA78BFA66), gpui_kit::rgb(0xC084FC).into()),
            Self::Emerald => (gpui_kit::rgba(0x081B15EB), gpui_kit::rgba(0x34D39966), gpui_kit::rgb(0x34D399).into()),
            Self::RubyCrimson => (gpui_kit::rgba(0x1C0A12EB), gpui_kit::rgba(0xF43F5E66), gpui_kit::rgb(0xFB7185).into()),
            Self::OceanBlue => (gpui_kit::rgba(0x07152BEB), gpui_kit::rgba(0x60A5FA66), gpui_kit::rgb(0x60A5FA).into()),
            Self::ArcticFrost => (gpui_kit::rgba(0x16202EE0), gpui_kit::rgba(0xE2E8F066), gpui_kit::rgb(0xE2E8F0).into()),
            Self::SunsetCoral => (gpui_kit::rgba(0x1E110CEB), gpui_kit::rgba(0xFB923C66), gpui_kit::rgb(0xFB923C).into()),
        }
    }
}

// -------------------------------------------------------------------------------------------------
// Persistence (`%APPDATA%\rustyfiles\barq_gadgets.json`)
// -------------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
struct SavedGadgetItem {
    kind: GadgetKind,
    x: i32,
    y: i32,
    scale_pct: u8,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PersistedGadgets {
    theme: GadgetTheme,
    global_scale_pct: u8,
    items: Vec<SavedGadgetItem>,
}

fn persist_path() -> Option<PathBuf> {
    let dir = PathBuf::from(std::env::var_os("APPDATA")?).join("rustyfiles");
    let _ = std::fs::create_dir_all(&dir);
    Some(dir.join("barq_gadgets.json"))
}

fn save_state_now() {
    let Some(path) = persist_path() else { return };
    let map = OPEN_GADGETS.lock().unwrap_or_else(|e| e.into_inner());
    let mut items = Vec::with_capacity(map.len());
    for (&kind, entry) in map.iter() {
        let (x, y) = icon_flow::get_window_origin(entry.hwnd).unwrap_or((entry.x, entry.y));
        items.push(SavedGadgetItem { kind, x, y, scale_pct: entry.scale_pct });
    }
    let state = PersistedGadgets {
        theme: current_theme(),
        global_scale_pct: global_scale_pct(),
        items,
    };
    if let Ok(json) = serde_json::to_string_pretty(&state) {
        let _ = std::fs::write(path, json);
    }
}

/// Restores all gadgets that were open before restart/reboot at their exact saved positions & sizes.
pub fn restore_saved(cx: &mut App) {
    let Some(path) = persist_path() else { return };
    let Ok(txt) = std::fs::read_to_string(path) else { return };
    let Ok(saved) = serde_json::from_str::<PersistedGadgets>(&txt) else { return };
    CURRENT_THEME.store(saved.theme as u8, Ordering::Relaxed);
    GLOBAL_SCALE_PCT.store(saved.global_scale_pct.clamp(75, 160), Ordering::Relaxed);
    for item in saved.items {
        open_at(item.kind, Some((item.x, item.y)), item.scale_pct.clamp(75, 160), false, cx);
    }
}

// -------------------------------------------------------------------------------------------------
// Global Registry & Smart Auto-Side Stacking
// -------------------------------------------------------------------------------------------------

struct OpenEntry {
    handle: AnyWindowHandle,
    hwnd: isize,
    x: i32,
    y: i32,
    scale_pct: u8,
    order: u64,
}

static GLOBAL_SCALE_PCT: AtomicU8 = AtomicU8::new(75);
static CURRENT_THEME: AtomicU8 = AtomicU8::new(0);
static NEXT_ORDER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
static OPEN_GADGETS: LazyLock<Mutex<HashMap<GadgetKind, OpenEntry>>> = LazyLock::new(Default::default);

pub fn global_scale_pct() -> u8 {
    GLOBAL_SCALE_PCT.load(Ordering::Relaxed)
}

pub fn current_theme() -> GadgetTheme {
    GadgetTheme::from_u8(CURRENT_THEME.load(Ordering::Relaxed))
}

pub fn set_theme(t: GadgetTheme, cx: &mut App) {
    CURRENT_THEME.store(t as u8, Ordering::Relaxed);
    let handles: Vec<AnyWindowHandle> = OPEN_GADGETS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .values()
        .map(|e| e.handle)
        .collect();
    for h in handles {
        let _ = h.update(cx, |_, win, _| win.refresh());
    }
    save_state_now();
}

pub fn set_global_scale_pct(pct: u8, cx: &mut App) {
    let clamped = pct.clamp(60, 150);
    GLOBAL_SCALE_PCT.store(clamped, Ordering::Relaxed);
    let handles: Vec<AnyWindowHandle> = OPEN_GADGETS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .values()
        .map(|e| e.handle)
        .collect();
    for handle in handles {
        let _ = handle.update(cx, |root, win, cx| {
            if let Ok(view) = root.downcast::<GadgetView>() {
                view.update(cx, |v, cx| v.apply_scale(clamped, win, cx));
            }
        });
    }
    save_state_now();
}

pub fn is_open(kind: GadgetKind) -> bool {
    OPEN_GADGETS.lock().unwrap_or_else(|e| e.into_inner()).contains_key(&kind)
}

/// Returns true if `id` belongs to an active Barq Desktop Gadget window so closing the
/// main file-manager window never tears down the user's pinned desktop gadgets.
pub fn is_gadget_window(id: WindowId) -> bool {
    OPEN_GADGETS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .values()
        .any(|entry| entry.handle.window_id() == id)
}

pub fn toggle(kind: GadgetKind, cx: &mut App) {
    if is_open(kind) {
        close(kind, cx);
    } else {
        open(kind, cx);
    }
}

pub fn open_all(cx: &mut App) {
    for &k in &[GadgetKind::CpuRam, GadgetKind::ClockPower, GadgetKind::Battery, GadgetKind::Volume] {
        if !is_open(k) {
            open(k, cx);
        }
    }
}

pub fn close_all(cx: &mut App) {
    let handles: Vec<AnyWindowHandle> = {
        let mut map = OPEN_GADGETS.lock().unwrap_or_else(|e| e.into_inner());
        map.drain().map(|(_, e)| e.handle).collect()
    };
    for h in handles {
        let _ = h.update(cx, |_, win, _| win.remove_window());
    }
    save_state_now();
}

pub fn close(kind: GadgetKind, cx: &mut App) {
    let entry = OPEN_GADGETS.lock().unwrap_or_else(|e| e.into_inner()).remove(&kind);
    if let Some(e) = entry {
        let _ = e.handle.update(cx, |_, win, _| win.remove_window());
    }
    save_state_now();
}

/// Computes the next neat, non-overlapping stacked slot on the FREE side of the desktop
/// (left side if desktop icons are mostly on the right; right side if icons are mostly on the left!).
fn compute_neat_slots(kinds: &[(GadgetKind, u8)], screen_w: f32, screen_h: f32, place_left: bool) -> HashMap<GadgetKind, (f32, f32)> {
    const MARGIN_X: f32 = 20.0;
    const TOP_Y: f32 = 24.0;
    const GAP_Y: f32 = 12.0;
    const GAP_X: f32 = 14.0;
    let max_y = (screen_h - 92.0).max(320.0);

    let mut out = HashMap::new();
    let mut col = 0usize;
    let mut cur_y = TOP_Y;
    let mut col_w = 248.0_f32;

    for &(kind, scale_pct) in kinds {
        let sc = scale_pct as f32 / 100.0;
        let (bw, bh) = kind.base_size();
        let (w, h) = ((bw * sc).round(), (bh * sc).round());

        if kind == GadgetKind::HudBar {
            let hx = ((screen_w - w) / 2.0).max(MARGIN_X);
            out.insert(kind, (hx, 18.0));
            continue;
        }

        if cur_y + h > max_y && cur_y > TOP_Y {
            col += 1;
            cur_y = TOP_Y;
        }
        col_w = col_w.max(w);
        let x = if place_left {
            MARGIN_X + col as f32 * (col_w + GAP_X)
        } else {
            (screen_w - MARGIN_X - w - col as f32 * (col_w + GAP_X)).max(MARGIN_X)
        };
        out.insert(kind, (x, cur_y));
        cur_y += h + GAP_Y;
    }
    out
}

/// Re-aligns ALL currently open gadgets into neat vertical columns on the free side of the desktop.
pub fn auto_arrange_all(cx: &mut App) {
    let (screen_w, screen_h) = cx
        .primary_display()
        .map(|d| (f32::from(d.bounds().size.width), f32::from(d.bounds().size.height)))
        .unwrap_or((1920.0, 1080.0));
    let place_left = icon_flow::preferred_gadget_side_is_left();
    let dpr = cx
        .primary_display()
        .map(|_| 1.0_f32)
        .unwrap_or(1.0);
    let _ = dpr;

    let mut ordered: Vec<(GadgetKind, u8, u64, isize, AnyWindowHandle)> = {
        let map = OPEN_GADGETS.lock().unwrap_or_else(|e| e.into_inner());
        map.iter()
            .map(|(&k, e)| (k, e.scale_pct, e.order, e.hwnd, e.handle))
            .collect()
    };
    ordered.sort_by_key(|x| x.2);
    let list: Vec<(GadgetKind, u8)> = ordered.iter().map(|x| (x.0, x.1)).collect();
    let slots = compute_neat_slots(&list, screen_w, screen_h, place_left);

    for (kind, _, _, hwnd, handle) in ordered {
        if let Some(&(lx, ly)) = slots.get(&kind) {
            let scale = handle
                .update(cx, |_, win, _| win.scale_factor())
                .unwrap_or(1.0);
            let px_x = (lx * scale).round() as i32;
            let px_y = (ly * scale).round() as i32;
            icon_flow::set_window_origin(hwnd, px_x, px_y);
            if let Some(e) = OPEN_GADGETS.lock().unwrap_or_else(|e| e.into_inner()).get_mut(&kind) {
                e.x = px_x;
                e.y = px_y;
            }
        }
    }
    save_state_now();
}

pub fn open(kind: GadgetKind, cx: &mut App) {
    if is_open(kind) {
        return;
    }
    let scale_pct = global_scale_pct();
    open_at(kind, None, scale_pct, true, cx);
}

fn open_at(kind: GadgetKind, saved_phys_pos: Option<(i32, i32)>, scale_pct: u8, persist: bool, cx: &mut App) {
    if is_open(kind) {
        return;
    }
    let sc = scale_pct as f32 / 100.0;
    let (bw, bh) = kind.base_size();
    let (w, h) = ((bw * sc).round(), (bh * sc).round());

    let (screen_w, screen_h, origin_x, origin_y) = cx
        .primary_display()
        .map(|d| {
            let b = d.bounds();
            (f32::from(b.size.width), f32::from(b.size.height), f32::from(b.origin.x), f32::from(b.origin.y))
        })
        .unwrap_or((1920.0, 1080.0, 0.0, 0.0));

    let logical_pos = if saved_phys_pos.is_some() {
        // Temporary logical origin; we immediately place at exact saved physical (x, y) once HWND exists.
        (origin_x + 20.0, origin_y + 24.0)
    } else {
        let place_left = icon_flow::preferred_gadget_side_is_left();
        let mut existing: Vec<(GadgetKind, u8, u64)> = OPEN_GADGETS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .map(|(&k, e)| (k, e.scale_pct, e.order))
            .collect();
        existing.sort_by_key(|x| x.2);
        let mut list: Vec<(GadgetKind, u8)> = existing.into_iter().map(|x| (x.0, x.1)).collect();
        list.push((kind, scale_pct));
        let slots = compute_neat_slots(&list, screen_w, screen_h, place_left);
        let (sx, sy) = slots.get(&kind).copied().unwrap_or((20.0, 24.0));
        (origin_x + sx, origin_y + sy)
    };

    let bounds = Bounds::new(point(px(logical_pos.0), px(logical_pos.1)), size(px(w), px(h)));
    let opts = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: None,
        window_background: WindowBackgroundAppearance::Transparent,
        focus: false,
        show: true,
        kind: WindowKind::Normal,
        is_movable: true,
        is_resizable: false,
        ..Default::default()
    };
    let res = crate::look::window::open_root_window_now(opts, cx, move |window, cx| {
        window.set_window_title(kind.title_ar());
        let hwnd = crate::look::window::hwnd_of(window);
        icon_flow::make_gadget_window_tool(hwnd);
        if let Some((px_x, px_y)) = saved_phys_pos {
            icon_flow::set_window_origin(hwnd, px_x, px_y);
        }
        let (final_x, final_y) = icon_flow::get_window_origin(hwnd).unwrap_or((logical_pos.0 as i32, logical_pos.1 as i32));
        let handle = window.window_handle();
        let order = NEXT_ORDER.fetch_add(1, Ordering::Relaxed);
        OPEN_GADGETS.lock().unwrap_or_else(|e| e.into_inner()).insert(
            kind,
            OpenEntry { handle, hwnd, x: final_x, y: final_y, scale_pct, order },
        );
        cx.new(|cx| GadgetView::new(kind, hwnd, scale_pct, cx))
    });
    if let Err(e) = res {
        log::error!("barq gadget open ({kind:?}): {e:#}");
    } else if persist {
        save_state_now();
    }
}

// -------------------------------------------------------------------------------------------------
// Weather Background Fetcher (graceful, zero API key)
// -------------------------------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct WeatherInfo {
    city: String,
    temp_c: String,
    feels_c: String,
    humidity: String,
    wind_kmh: String,
    desc: String,
}

fn fetch_weather_once() -> Option<WeatherInfo> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(6)))
        .http_status_as_error(false)
        .build()
        .into();
    let mut resp = agent
        .get("https://wttr.in/?format=j1&lang=ar")
        .header("User-Agent", "BarqFiles/1.0")
        .call()
        .ok()?;
    if resp.status() != 200 {
        return None;
    }
    let body = resp.body_mut().read_to_string().ok()?;
    let v: serde_json::Value = serde_json::from_str(&body).ok()?;
    let cur = v.get("current_condition")?.get(0)?;
    let area = v.get("nearest_area")?.get(0);
    let city = area
        .and_then(|a| a.get("areaName")?.get(0)?.get("value")?.as_str())
        .unwrap_or("موقعك الحالي")
        .to_string();
    let temp_c = cur.get("temp_C")?.as_str()?.to_string();
    let feels_c = cur.get("FeelsLikeC").and_then(|x| x.as_str()).unwrap_or(&temp_c).to_string();
    let humidity = cur.get("humidity").and_then(|x| x.as_str()).unwrap_or("--").to_string();
    let wind_kmh = cur.get("windspeedKmph").and_then(|x| x.as_str()).unwrap_or("--").to_string();
    let desc = cur
        .get("lang_ar")
        .and_then(|a| a.get(0)?.get("value")?.as_str())
        .or_else(|| cur.get("weatherDesc").and_then(|a| a.get(0)?.get("value")?.as_str()))
        .unwrap_or("صحو")
        .to_string();
    Some(WeatherInfo { city, temp_c, feels_c, humidity, wind_kmh, desc })
}

// -------------------------------------------------------------------------------------------------
// Gadget View
// -------------------------------------------------------------------------------------------------

struct DragState {
    start_cursor: (i32, i32),
    start_win: (i32, i32),
}

struct GadgetView {
    kind: GadgetKind,
    hwnd: isize,
    scale_pct: u8,
    drag: Option<DragState>,
    metrics: SystemMetrics,
    cpu_history: Vec<u8>,
    net_history: Vec<u64>,
    timer_running: bool,
    timer_pomodoro: bool,
    timer_secs: u64,
    notes: Vec<(String, bool)>,
    weather: Option<WeatherInfo>,
    shutdown_left_secs: Option<u64>,
}

impl Drop for GadgetView {
    fn drop(&mut self) {
        OPEN_GADGETS.lock().unwrap_or_else(|e| e.into_inner()).remove(&self.kind);
    }
}

impl GadgetView {
    fn new(kind: GadgetKind, hwnd: isize, scale_pct: u8, cx: &mut Context<Self>) -> Self {
        let initial = icon_flow::read_system_metrics();
        if kind == GadgetKind::Weather {
            cx.spawn(async move |this, cx| {
                let info = cx.background_executor().spawn(async move { fetch_weather_once() }).await;
                let _ = this.update(cx, |v: &mut GadgetView, cx| {
                    v.weather = info;
                    cx.notify();
                });
            })
            .detach();
        }
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let snap = cx
                    .background_executor()
                    .spawn(async move { icon_flow::read_system_metrics() })
                    .await;
                let alive = this.update(cx, |v: &mut GadgetView, cx| {
                    v.cpu_history.push(snap.cpu_pct);
                    if v.cpu_history.len() > 18 {
                        v.cpu_history.remove(0);
                    }
                    v.net_history.push(snap.net_down_bps);
                    if v.net_history.len() > 16 {
                        v.net_history.remove(0);
                    }
                    if v.timer_running {
                        if v.timer_pomodoro {
                            if v.timer_secs > 0 {
                                v.timer_secs -= 1;
                            } else {
                                v.timer_running = false;
                            }
                        } else {
                            v.timer_secs += 1;
                        }
                    }
                    if let Some(left) = v.shutdown_left_secs {
                        if left > 0 {
                            v.shutdown_left_secs = Some(left - 1);
                        } else {
                            v.shutdown_left_secs = None;
                        }
                    }
                    v.metrics = snap;
                    cx.notify();
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();
        Self {
            kind,
            hwnd,
            scale_pct,
            drag: None,
            cpu_history: vec![initial.cpu_pct; 6],
            net_history: vec![0; 12],
            metrics: initial,
            timer_running: false,
            timer_pomodoro: false,
            timer_secs: 0,
            notes: vec![
                ("مراجعة المهام اليومية".into(), false),
                ("تنظيم ملفات المشاريع".into(), false),
                ("النسخ الاحتياطي للملفات المهمة".into(), false),
                ("استراحة قصيرة للعين".into(), false),
            ],
            weather: None,
            shutdown_left_secs: None,
        }
    }

    fn sc(&self) -> f32 {
        self.scale_pct as f32 / 100.0
    }

    fn apply_scale(&mut self, next_pct: u8, window: &mut Window, cx: &mut Context<Self>) {
        let clamped = next_pct.clamp(60, 150);
        self.scale_pct = clamped;
        let sc = clamped as f32 / 100.0;
        let (bw, bh) = self.kind.base_size();
        window.resize(size(px((bw * sc).round()), px((bh * sc).round())));
        if let Some(e) = OPEN_GADGETS.lock().unwrap_or_else(|e| e.into_inner()).get_mut(&self.kind) {
            e.scale_pct = clamped;
        }
        save_state_now();
        window.refresh();
        cx.notify();
    }

    fn start_drag(&mut self) {
        if let Some(win_origin) = icon_flow::get_window_origin(self.hwnd) {
            self.drag = Some(DragState {
                start_cursor: icon_flow::get_cursor_screen_pos(),
                start_win: win_origin,
            });
        }
    }

    fn step_drag(&mut self) {
        if let Some(d) = &self.drag {
            let (cx, cy) = icon_flow::get_cursor_screen_pos();
            let nx = d.start_win.0 + (cx - d.start_cursor.0);
            let ny = d.start_win.1 + (cy - d.start_cursor.1);
            icon_flow::set_window_origin(self.hwnd, nx, ny);
        }
    }

    fn end_drag(&mut self) {
        if self.drag.take().is_some() {
            if let Some((nx, ny)) = icon_flow::get_window_origin(self.hwnd) {
                if let Some(e) = OPEN_GADGETS.lock().unwrap_or_else(|e| e.into_inner()).get_mut(&self.kind) {
                    e.x = nx;
                    e.y = ny;
                }
            }
            save_state_now();
        }
    }

    fn header(&self, title: &'static str, accent: Hsla, cx: &mut Context<Self>) -> Stateful<Div> {
        let kind = self.kind;
        let sc = self.sc();
        let cur_pct = self.scale_pct;
        let mini_btn = |id: (&'static str, usize), lbl: &'static str, hover_bg: Hsla| {
            div()
                .id(id)
                .size(px(19. * sc))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(4.))
                .text_size(px(11. * sc))
                .font_weight(FontWeight::BOLD)
                .text_color(gpui_kit::rgba(0xCBD5E1DD))
                .cursor_pointer()
                .hover(move |s| s.bg(hover_bg).text_color(gpui_kit::rgb(0xFFFFFF)))
                .child(lbl)
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        };

        h_flex()
            .id(("gad-hdr", kind as usize))
            .w_full()
            .flex_shrink_0()
            .gap(px(4. * sc))
            .items_center()
            .child(Icon::new(kind.icon()).size(px(13. * sc)).text_color(accent))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(11.5 * sc))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(gpui_kit::rgba(0xF1F5F9EE))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(title),
            )
            .child(mini_btn(("gad-sm", kind as usize), "−", accent.opacity(0.32)).on_click(cx.listener(
                move |this, _, window, cx| {
                    this.apply_scale(cur_pct.saturating_sub(15), window, cx);
                },
            )))
            .child(mini_btn(("gad-lg", kind as usize), "+", accent.opacity(0.32)).on_click(cx.listener(
                move |this, _, window, cx| {
                    this.apply_scale(cur_pct.saturating_add(15), window, cx);
                },
            )))
            .child(mini_btn(("gad-x", kind as usize), "×", gpui_kit::rgba(0xEF444455).into()).on_click(
                move |_, window, _| {
                    OPEN_GADGETS.lock().unwrap_or_else(|e| e.into_inner()).remove(&kind);
                    save_state_now();
                    window.remove_window();
                },
            ))
    }

    fn render_cpu_ram(&self, accent: Hsla, cx: &mut Context<Self>) -> AnyElement {
        let sc = self.sc();
        let violet: Hsla = gpui_kit::rgb(0xA78BFA).into();
        let m = &self.metrics;

        let gauge = |label: &'static str, pct: u8, sub: String, col: Hsla| {
            v_flex()
                .w_full()
                .gap(px(4. * sc))
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .child(div().text_size(px(11. * sc)).text_color(gpui_kit::rgba(0xCBD5E1EE)).child(label))
                        .child(
                            h_flex()
                                .gap(px(6. * sc))
                                .items_center()
                                .child(div().text_size(px(10. * sc)).text_color(gpui_kit::rgba(0x94A3B8DD)).child(sub))
                                .child(div().text_size(px(13. * sc)).font_weight(FontWeight::BOLD).text_color(col).child(format!("{pct}%"))),
                        ),
                )
                .child(
                    div()
                        .w_full()
                        .h(px(7. * sc))
                        .rounded_full()
                        .bg(gpui_kit::rgba(0xFFFFFF1A))
                        .overflow_hidden()
                        .child(div().h_full().rounded_full().bg(col).w(relative((pct as f32 / 100.0).max(0.03)))),
                )
        };

        let spark = h_flex()
            .w_full()
            .h(px(28. * sc))
            .gap(px(3.))
            .items_end()
            .children(self.cpu_history.iter().map(|&v| {
                let h = (28.0 * sc * (v as f32 / 100.0)).max(3.0);
                div().flex_1().h(px(h)).rounded(px(2.)).bg(accent.opacity(0.35 + 0.65 * (v as f32 / 100.0)))
            }));

        v_flex()
            .size_full()
            .p(px(12. * sc))
            .justify_between()
            .child(self.header("المعالج والذاكرة", accent, cx))
            .child(gauge("المعالج", m.cpu_pct, String::new(), accent))
            .child(gauge("الذاكرة", m.ram_pct, format!("{:.1}/{:.0} جيجا", m.ram_used_gb, m.ram_total_gb), violet))
            .child(spark)
            .into_any_element()
    }

    fn render_clock_power(&self, accent: Hsla, cx: &mut Context<Self>) -> AnyElement {
        let sc = self.sc();
        let amber: Hsla = gpui_kit::rgb(0xF59E0B).into();
        let now = chrono::Local::now();
        let ampm = if now.format("%p").to_string() == "AM" { "ص" } else { "م" };
        let time_str = format!("{} {ampm}", now.format("%I:%M:%S"));
        let date_str = now.format("%Y / %m / %d").to_string();

        let pbtn = |id: &'static str, label: &'static str, col: Hsla, on_click: fn()| {
            div()
                .id(id)
                .flex_1()
                .h(px(28. * sc))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(6.))
                .bg(col.opacity(0.18))
                .border_1()
                .border_color(col.opacity(0.45))
                .text_size(px(11. * sc))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(col)
                .cursor_pointer()
                .hover(|s| s.bg(col.opacity(0.32)))
                .child(label)
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(move |_, _, _| on_click())
        };

        v_flex()
            .size_full()
            .p(px(12. * sc))
            .justify_between()
            .child(self.header("الساعة والطاقة", accent, cx))
            .child(
                v_flex()
                    .w_full()
                    .items_center()
                    .gap(px(2. * sc))
                    .child(div().text_size(px(23. * sc)).font_weight(FontWeight::BOLD).text_color(gpui_kit::rgb(0xF8FAFC)).child(time_str))
                    .child(div().text_size(px(11. * sc)).text_color(gpui_kit::rgba(0x94A3B8EE)).child(date_str)),
            )
            .child(
                h_flex()
                    .w_full()
                    .gap(px(8. * sc))
                    .child(pbtn("gad-lock", "قفل الشاشة", accent, icon_flow::lock_workstation))
                    .child(pbtn("gad-sleep", "سكون", amber, icon_flow::sleep_workstation)),
            )
            .into_any_element()
    }

    fn render_analog_clock(&self, accent: Hsla, cx: &mut Context<Self>) -> AnyElement {
        let sc = self.sc();
        let now = chrono::Local::now();
        let days = ["الإثنين", "الثلاثاء", "الأربعاء", "الخميس", "الجمعة", "السبت", "الأحد"];
        let months = [
            "يناير", "فبراير", "مارس", "أبريل", "مايو", "يونيو",
            "يوليو", "أغسطس", "سبتمبر", "أكتوبر", "نوفمبر", "ديسمبر",
        ];
        let day_ar = days[now.weekday().num_days_from_monday() as usize % 7];
        let mon_ar = months[(now.month() as usize).saturating_sub(1).min(11)];
        let hm = now.format("%I:%M").to_string();
        let sec = now.format("%S").to_string();
        let ampm = if now.format("%p").to_string() == "AM" { "صباحاً" } else { "مساءً" };

        v_flex()
            .size_full()
            .p(px(12. * sc))
            .justify_between()
            .child(self.header("الساعة الفاخرة", accent, cx))
            .child(
                h_flex()
                    .w_full()
                    .justify_center()
                    .items_baseline()
                    .gap(px(6. * sc))
                    .child(div().text_size(px(34. * sc)).font_weight(FontWeight::BOLD).text_color(gpui_kit::rgb(0xF8FAFC)).child(hm))
                    .child(
                        v_flex()
                            .items_start()
                            .child(div().text_size(px(13. * sc)).font_weight(FontWeight::BOLD).text_color(accent).child(sec))
                            .child(div().text_size(px(10. * sc)).text_color(gpui_kit::rgba(0xCBD5E1DD)).child(ampm)),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .py(px(4. * sc))
                    .rounded(px(6.))
                    .bg(accent.opacity(0.14))
                    .text_center()
                    .text_size(px(11. * sc))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(accent)
                    .child(format!("{day_ar} · {} {mon_ar} {}", now.day(), now.year())),
            )
            .into_any_element()
    }

    fn render_battery(&self, cx: &mut Context<Self>) -> AnyElement {
        let sc = self.sc();
        let m = &self.metrics;
        let pct = if m.battery_present { m.battery_pct } else { 100 };
        let col: Hsla = if pct >= 50 {
            gpui_kit::rgb(0x30D158).into()
        } else if pct >= 20 {
            gpui_kit::rgb(0xF59E0B).into()
        } else {
            gpui_kit::rgb(0xEF4444).into()
        };
        let status = if !m.battery_present {
            "طاقة كهربائية مباشرة"
        } else if m.battery_charging {
            "متصل بالشاحن ⚡"
        } else {
            "يعمل على البطارية"
        };

        v_flex()
            .size_full()
            .p(px(12. * sc))
            .justify_between()
            .child(self.header("البطارية", col, cx))
            .child(
                h_flex()
                    .w_full()
                    .gap(px(10. * sc))
                    .items_center()
                    .child(
                        div()
                            .flex_1()
                            .h(px(28. * sc))
                            .p(px(3.))
                            .rounded(px(7.))
                            .border_2()
                            .border_color(col.opacity(0.75))
                            .bg(gpui_kit::rgba(0x00000044))
                            .child(div().h_full().rounded(px(4.)).bg(col).w(relative((pct as f32 / 100.0).max(0.05)))),
                    )
                    .child(div().text_size(px(19. * sc)).font_weight(FontWeight::BOLD).text_color(col).child(format!("{pct}%"))),
            )
            .child(div().w_full().text_center().text_size(px(11. * sc)).text_color(gpui_kit::rgba(0xCBD5E1EE)).child(status))
            .into_any_element()
    }

    fn render_volume(&self, accent: Hsla, cx: &mut Context<Self>) -> AnyElement {
        let sc = self.sc();
        let muted = self.metrics.volume_muted;
        let pct = self.metrics.volume_pct;
        let col: Hsla = if muted { gpui_kit::rgb(0xEF4444).into() } else { accent };

        let mut eq = h_flex().w_full().h(px(36. * sc)).gap(px(4.)).items_end();
        for i in 1..=12u8 {
            let target = ((i as f32) / 12.0).clamp(0.0, 1.0);
            let bar_pct = (target * 100.0).round() as u8;
            let lit = !muted && pct >= bar_pct.saturating_sub(4);
            let bh = (10.0 + (i as f32) * 2.1) * sc;
            eq = eq.child(
                div()
                    .id(("gad-vol-b", i as usize))
                    .flex_1()
                    .h(px(bh))
                    .rounded(px(3.))
                    .cursor_pointer()
                    .bg(if lit { col } else { gpui_kit::rgba(0xFFFFFF22).into() })
                    .hover(|s| s.opacity(0.85))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        rf_win::sysstatus::audio::set_muted(false);
                        rf_win::sysstatus::audio::set_volume(target);
                        this.metrics.volume_muted = false;
                        this.metrics.volume_pct = bar_pct;
                        cx.notify();
                    })),
            );
        }

        let mute_btn = div()
            .id("gad-mute")
            .px(px(8. * sc))
            .py(px(3. * sc))
            .rounded(px(5.))
            .bg(col.opacity(0.18))
            .border_1()
            .border_color(col.opacity(0.45))
            .text_size(px(10.5 * sc))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(col)
            .cursor_pointer()
            .child(if muted { "إلغاء الكتم" } else { "كتم" })
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _, _, cx| {
                let next = !this.metrics.volume_muted;
                rf_win::sysstatus::audio::set_muted(next);
                this.metrics.volume_muted = next;
                cx.notify();
            }));

        v_flex()
            .size_full()
            .p(px(12. * sc))
            .justify_between()
            .child(self.header("مستوى الصوت", col, cx))
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .child(div().text_size(px(14. * sc)).font_weight(FontWeight::BOLD).text_color(col).child(if muted { "مكتوم".into() } else { format!("{pct}%") }))
                    .child(mute_btn),
            )
            .child(eq)
            .into_any_element()
    }

    fn render_drives(&self, accent: Hsla, cx: &mut Context<Self>) -> AnyElement {
        let sc = self.sc();
        let mut rows = v_flex().w_full().flex_1().justify_around();
        for d in &self.metrics.drives {
            let col: Hsla = if d.used_pct >= 88 {
                gpui_kit::rgb(0xEF4444).into()
            } else if d.used_pct >= 72 {
                gpui_kit::rgb(0xF59E0B).into()
            } else {
                accent
            };
            rows = rows.child(
                v_flex()
                    .w_full()
                    .gap(px(3. * sc))
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .text_size(px(10.5 * sc))
                            .child(div().font_weight(FontWeight::BOLD).text_color(gpui_kit::rgb(0xF8FAFC)).child(d.label.clone()))
                            .child(div().text_color(gpui_kit::rgba(0x94A3B8EE)).child(format!("{:.0}/{:.0} جيجا ({}%)", d.used_gb, d.total_gb, d.used_pct))),
                    )
                    .child(
                        div()
                            .w_full()
                            .h(px(6. * sc))
                            .rounded_full()
                            .bg(gpui_kit::rgba(0xFFFFFF1A))
                            .overflow_hidden()
                            .child(div().h_full().rounded_full().bg(col).w(relative((d.used_pct as f32 / 100.0).max(0.03)))),
                    ),
            );
        }
        v_flex()
            .size_full()
            .p(px(12. * sc))
            .gap(px(6. * sc))
            .child(self.header("مساحة الأقراص", accent, cx))
            .child(rows)
            .into_any_element()
    }

    fn render_network(&self, cx: &mut Context<Self>) -> AnyElement {
        let sc = self.sc();
        let green: Hsla = gpui_kit::rgb(0x30D158).into();
        let amber: Hsla = gpui_kit::rgb(0xF59E0B).into();
        let m = &self.metrics;
        let down_txt = format!("{}/ث", format::size(m.net_down_bps));
        let up_txt = format!("{}/ث", format::size(m.net_up_bps));
        let max_v = self.net_history.iter().copied().max().unwrap_or(1024).max(1024) as f32;

        let spark = h_flex()
            .w_full()
            .h(px(32. * sc))
            .gap(px(3.))
            .items_end()
            .children(self.net_history.iter().map(|&v| {
                let frac = (v as f32 / max_v).clamp(0.08, 1.0);
                div().flex_1().h(px((32.0 * sc * frac).max(3.0))).rounded(px(2.)).bg(green.opacity(0.35 + 0.65 * frac))
            }));

        v_flex()
            .size_full()
            .p(px(12. * sc))
            .justify_between()
            .child(self.header("سرعة الإنترنت", green, cx))
            .child(
                h_flex()
                    .w_full()
                    .gap(px(8. * sc))
                    .child(
                        v_flex()
                            .flex_1()
                            .p(px(6. * sc))
                            .rounded(px(6.))
                            .bg(green.opacity(0.12))
                            .border_1()
                            .border_color(green.opacity(0.35))
                            .items_center()
                            .child(div().text_size(px(10. * sc)).text_color(gpui_kit::rgba(0xCBD5E1DD)).child("↓ تحميل"))
                            .child(div().text_size(px(12. * sc)).font_weight(FontWeight::BOLD).text_color(green).child(down_txt)),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .p(px(6. * sc))
                            .rounded(px(6.))
                            .bg(amber.opacity(0.12))
                            .border_1()
                            .border_color(amber.opacity(0.35))
                            .items_center()
                            .child(div().text_size(px(10. * sc)).text_color(gpui_kit::rgba(0xCBD5E1DD)).child("↑ رفع"))
                            .child(div().text_size(px(12. * sc)).font_weight(FontWeight::BOLD).text_color(amber).child(up_txt)),
                    ),
            )
            .child(spark)
            .into_any_element()
    }

    fn render_weather(&self, accent: Hsla, cx: &mut Context<Self>) -> AnyElement {
        let sc = self.sc();
        let body = match &self.weather {
            Some(w) => v_flex()
                .w_full()
                .flex_1()
                .justify_around()
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .child(div().text_size(px(28. * sc)).font_weight(FontWeight::BOLD).text_color(gpui_kit::rgb(0xF8FAFC)).child(format!("{}°C", w.temp_c)))
                        .child(
                            v_flex()
                                .items_end()
                                .child(div().text_size(px(11.5 * sc)).font_weight(FontWeight::SEMIBOLD).text_color(accent).child(w.city.clone()))
                                .child(div().text_size(px(10.5 * sc)).text_color(gpui_kit::rgba(0xCBD5E1EE)).child(w.desc.clone())),
                        ),
                )
                .child(
                    h_flex()
                        .w_full()
                        .justify_between()
                        .px(px(6. * sc))
                        .py(px(4. * sc))
                        .rounded(px(6.))
                        .bg(gpui_kit::rgba(0xFFFFFF10))
                        .text_size(px(10. * sc))
                        .text_color(gpui_kit::rgba(0xCBD5E1DD))
                        .child(format!("الإحساس: {}°", w.feels_c))
                        .child(format!("الرطوبة: {}%", w.humidity))
                        .child(format!("الرياح: {} كم/س", w.wind_kmh)),
                ),
            None => v_flex()
                .w_full()
                .flex_1()
                .items_center()
                .justify_center()
                .child(div().text_size(px(11. * sc)).text_color(gpui_kit::rgba(0x94A3B8DD)).child("جارٍ جلب حالة الطقس…")),
        };
        v_flex()
            .size_full()
            .p(px(12. * sc))
            .gap(px(6. * sc))
            .child(self.header("الطقس المحلي", accent, cx))
            .child(body)
            .into_any_element()
    }

    fn render_calendar(&self, accent: Hsla, cx: &mut Context<Self>) -> AnyElement {
        let sc = self.sc();
        let today = chrono::Local::now().date_naive();
        let month_names = [
            "يناير", "فبراير", "مارس", "أبريل", "مايو", "يونيو",
            "يوليو", "أغسطس", "سبتمبر", "أكتوبر", "نوفمبر", "ديسمبر",
        ];
        let m_idx = (today.month() as usize).saturating_sub(1).min(11);
        let month_lbl = format!("{} {}", month_names[m_idx], today.year());

        let first = NaiveDate::from_ymd_opt(today.year(), today.month(), 1).unwrap_or(today);
        let next_m = if today.month() == 12 {
            NaiveDate::from_ymd_opt(today.year() + 1, 1, 1).unwrap_or(today)
        } else {
            NaiveDate::from_ymd_opt(today.year(), today.month() + 1, 1).unwrap_or(today)
        };
        let days_in_month = (next_m - first).num_days().max(28) as u32;
        let start_wd = first.weekday().num_days_from_sunday() as usize;

        let day_hdr = ["أح", "اث", "ثل", "أر", "خم", "جم", "سب"];
        let mut hdr_row = h_flex().w_full().justify_between();
        for d in day_hdr {
            hdr_row = hdr_row.child(div().flex_1().text_center().text_size(px(9.5 * sc)).font_weight(FontWeight::SEMIBOLD).text_color(accent.opacity(0.9)).child(d));
        }

        let mut cells: Vec<Option<u32>> = vec![None; start_wd];
        for d in 1..=days_in_month {
            cells.push(Some(d));
        }
        while cells.len() % 7 != 0 {
            cells.push(None);
        }

        let mut grid = v_flex().w_full().flex_1().justify_around();
        for week in cells.chunks(7) {
            let mut row = h_flex().w_full().justify_between();
            for &cell in week {
                let is_today = cell == Some(today.day());
                row = row.child(
                    div()
                        .flex_1()
                        .h(px(20. * sc))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(5.))
                        .bg(if is_today { accent } else { gpui_kit::rgba(0x00000000).into() })
                        .text_size(px(10. * sc))
                        .font_weight(if is_today { FontWeight::BOLD } else { FontWeight::NORMAL })
                        .text_color(if is_today { gpui_kit::rgb(0x0B1221) } else { gpui_kit::rgba(0xE2E8F0DD) })
                        .child(cell.map(|d| d.to_string()).unwrap_or_default()),
                );
            }
            grid = grid.child(row);
        }

        v_flex()
            .size_full()
            .p(px(12. * sc))
            .gap(px(5. * sc))
            .child(self.header("التقويم", accent, cx))
            .child(div().w_full().text_center().text_size(px(12. * sc)).font_weight(FontWeight::BOLD).text_color(gpui_kit::rgb(0xF8FAFC)).child(month_lbl))
            .child(hdr_row)
            .child(grid)
            .into_any_element()
    }

    fn render_stopwatch(&self, accent: Hsla, cx: &mut Context<Self>) -> AnyElement {
        let sc = self.sc();
        let green: Hsla = gpui_kit::rgb(0x30D158).into();
        let amber: Hsla = gpui_kit::rgb(0xF59E0B).into();
        let mins = self.timer_secs / 60;
        let secs = self.timer_secs % 60;
        let disp = format!("{mins:02}:{secs:02}");
        let mode_lbl = if self.timer_pomodoro { "وضع بومودورو (25 دقيقة)" } else { "ساعة إيقاف" };

        let btn = |id: &'static str, lbl: &'static str, col: Hsla| {
            div()
                .id(id)
                .flex_1()
                .h(px(26. * sc))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(6.))
                .bg(col.opacity(0.18))
                .border_1()
                .border_color(col.opacity(0.45))
                .text_size(px(10.5 * sc))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(col)
                .cursor_pointer()
                .hover(|s| s.bg(col.opacity(0.32)))
                .child(lbl)
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        };

        v_flex()
            .size_full()
            .p(px(12. * sc))
            .justify_between()
            .child(self.header("المؤقت وبومودورو", accent, cx))
            .child(
                v_flex()
                    .w_full()
                    .items_center()
                    .gap(px(2. * sc))
                    .child(div().text_size(px(26. * sc)).font_weight(FontWeight::BOLD).text_color(if self.timer_running { green } else { gpui_kit::rgb(0xF8FAFC).into() }).child(disp))
                    .child(div().text_size(px(10. * sc)).text_color(gpui_kit::rgba(0x94A3B8EE)).child(mode_lbl)),
            )
            .child(
                h_flex()
                    .w_full()
                    .gap(px(6. * sc))
                    .child(btn("gad-sw-go", if self.timer_running { "إيقاف" } else { "ابدأ" }, green).on_click(cx.listener(|this, _, _, cx| {
                        this.timer_running = !this.timer_running;
                        cx.notify();
                    })))
                    .child(btn("gad-sw-pom", "بومودورو", amber).on_click(cx.listener(|this, _, _, cx| {
                        this.timer_pomodoro = true;
                        this.timer_secs = 25 * 60;
                        this.timer_running = true;
                        cx.notify();
                    })))
                    .child(btn("gad-sw-rst", "تصفير", accent).on_click(cx.listener(|this, _, _, cx| {
                        this.timer_running = false;
                        this.timer_pomodoro = false;
                        this.timer_secs = 0;
                        cx.notify();
                    }))),
            )
            .into_any_element()
    }

    fn render_quick_notes(&self, cx: &mut Context<Self>) -> AnyElement {
        let sc = self.sc();
        let amber: Hsla = gpui_kit::rgb(0xFBBF24).into();
        let green: Hsla = gpui_kit::rgb(0x30D158).into();

        let mut list = v_flex().w_full().flex_1().justify_around();
        for (idx, (text, done)) in self.notes.iter().enumerate() {
            let done = *done;
            list = list.child(
                h_flex()
                    .id(("gad-note", idx))
                    .w_full()
                    .px(px(6. * sc))
                    .py(px(4. * sc))
                    .gap(px(6. * sc))
                    .items_center()
                    .rounded(px(5.))
                    .bg(if done { green.opacity(0.12) } else { gpui_kit::rgba(0xFFFFFF0D).into() })
                    .cursor_pointer()
                    .hover(|s| s.bg(gpui_kit::rgba(0xFFFFFF1A)))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(item) = this.notes.get_mut(idx) {
                            item.1 = !item.1;
                            cx.notify();
                        }
                    }))
                    .child(
                        div()
                            .size(px(14. * sc))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(4.))
                            .border_1()
                            .border_color(if done { green } else { amber.opacity(0.6) })
                            .bg(if done { green } else { gpui_kit::rgba(0x00000000).into() })
                            .text_size(px(9. * sc))
                            .text_color(gpui_kit::rgb(0x0B1221))
                            .child(if done { "✓" } else { "" }),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(11. * sc))
                            .text_color(if done { gpui_kit::rgba(0x94A3B899) } else { gpui_kit::rgb(0xF8FAFC) })
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(text.clone()),
                    ),
            );
        }

        v_flex()
            .size_full()
            .p(px(12. * sc))
            .gap(px(6. * sc))
            .child(self.header("المهام السريعة", amber, cx))
            .child(list)
            .into_any_element()
    }

    fn render_uptime(&self, accent: Hsla, cx: &mut Context<Self>) -> AnyElement {
        let sc = self.sc();
        let secs = icon_flow::system_uptime_secs();
        let days = secs / 86400;
        let hrs = (secs % 86400) / 3600;
        let mins = (secs % 3600) / 60;
        let rem_s = secs % 60;
        let up_str = if days > 0 {
            format!("{days}ي · {hrs:02}:{mins:02}:{rem_s:02}")
        } else {
            format!("{hrs:02}:{mins:02}:{rem_s:02}")
        };
        let cores = std::thread::available_parallelism().map_or(0, |n| n.get());
        let host = std::env::var("COMPUTERNAME").unwrap_or_else(|_| "PC".into());

        v_flex()
            .size_full()
            .p(px(12. * sc))
            .justify_between()
            .child(self.header("وقت التشغيل والجهاز", accent, cx))
            .child(
                div()
                    .w_full()
                    .text_center()
                    .text_size(px(21. * sc))
                    .font_weight(FontWeight::BOLD)
                    .text_color(accent)
                    .child(up_str),
            )
            .child(
                h_flex()
                    .w_full()
                    .justify_between()
                    .px(px(8. * sc))
                    .py(px(5. * sc))
                    .rounded(px(6.))
                    .bg(gpui_kit::rgba(0xFFFFFF10))
                    .text_size(px(10. * sc))
                    .text_color(gpui_kit::rgba(0xCBD5E1EE))
                    .child(format!("الجهاز: {host}"))
                    .child(format!("{cores} نواة · {:.0} جيجا", self.metrics.ram_total_gb)),
            )
            .into_any_element()
    }

    fn render_quick_launch(&self, accent: Hsla, cx: &mut Context<Self>) -> AnyElement {
        let sc = self.sc();
        let items: [(&'static str, &'static str, &'static str); 6] = [
            ("gad-ql-calc", "الحاسبة", "calc"),
            ("gad-ql-note", "المفكرة", "notepad"),
            ("gad-ql-task", "مدير المهام", "taskmgr"),
            ("gad-ql-ps", "الطرفية", "powershell"),
            ("gad-ql-set", "إعدادات ويندوز", "settings"),
            ("gad-ql-lock", "قفل الشاشة", "lock"),
        ];

        let mut grid = h_flex().w_full().flex_1().flex_wrap().gap(px(6. * sc)).items_center().justify_between();
        for (id, lbl, cmd) in items {
            grid = grid.child(
                div()
                    .id(id)
                    .w(px(106. * sc))
                    .h(px(28. * sc))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(6.))
                    .bg(accent.opacity(0.14))
                    .border_1()
                    .border_color(accent.opacity(0.35))
                    .text_size(px(10.5 * sc))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(gpui_kit::rgb(0xF8FAFC))
                    .cursor_pointer()
                    .hover(|s| s.bg(accent.opacity(0.30)))
                    .child(lbl)
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(move |_, _, _| {
                        if cmd == "lock" {
                            icon_flow::lock_workstation();
                        } else {
                            icon_flow::launch_system_tool(cmd);
                        }
                    }),
            );
        }

        v_flex()
            .size_full()
            .p(px(12. * sc))
            .gap(px(8. * sc))
            .child(self.header("اختصارات سريعة", accent, cx))
            .child(grid)
            .into_any_element()
    }

    fn render_power_control(&self, accent: Hsla, cx: &mut Context<Self>) -> AnyElement {
        let sc = self.sc();
        let red: Hsla = gpui_kit::rgb(0xEF4444).into();
        let amber: Hsla = gpui_kit::rgb(0xF59E0B).into();
        let violet: Hsla = gpui_kit::rgb(0xA78BFA).into();
        let green: Hsla = gpui_kit::rgb(0x30D158).into();

        let pbtn = |id: &'static str, lbl: &'static str, col: Hsla, on_click: fn()| {
            div()
                .id(id)
                .flex_1()
                .h(px(28. * sc))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(6.))
                .bg(col.opacity(0.18))
                .border_1()
                .border_color(col.opacity(0.45))
                .text_size(px(10.5 * sc))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(col)
                .cursor_pointer()
                .hover(|s| s.bg(col.opacity(0.32)))
                .child(lbl)
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(move |_, _, _| on_click())
        };

        let mut timer_row = h_flex().w_full().gap(px(5. * sc));
        for &(mins, lbl) in &[(15u32, "15 د"), (30, "30 د"), (60, "ساعة"), (120, "ساعتين")] {
            timer_row = timer_row.child(
                div()
                    .id(("gad-pw-t", mins as usize))
                    .flex_1()
                    .h(px(24. * sc))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(5.))
                    .bg(accent.opacity(0.14))
                    .border_1()
                    .border_color(accent.opacity(0.38))
                    .text_size(px(10. * sc))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(gpui_kit::rgb(0xF8FAFC))
                    .cursor_pointer()
                    .hover(|s| s.bg(accent.opacity(0.30)))
                    .child(lbl)
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        icon_flow::schedule_shutdown_minutes(mins);
                        this.shutdown_left_secs = Some(mins as u64 * 60);
                        cx.notify();
                    })),
            );
        }

        let status_row = if let Some(left) = self.shutdown_left_secs {
            let m = left / 60;
            let s = left % 60;
            h_flex()
                .w_full()
                .px(px(6. * sc))
                .py(px(3. * sc))
                .rounded(px(5.))
                .bg(red.opacity(0.16))
                .border_1()
                .border_color(red.opacity(0.45))
                .items_center()
                .justify_between()
                .child(div().text_size(px(10. * sc)).font_weight(FontWeight::BOLD).text_color(red).child(format!("الإطفاء خلال {m:02}:{s:02}")))
                .child(
                    div()
                        .id("gad-pw-cancel")
                        .px(px(6. * sc))
                        .py(px(2. * sc))
                        .rounded(px(4.))
                        .bg(green.opacity(0.22))
                        .text_size(px(10. * sc))
                        .font_weight(FontWeight::BOLD)
                        .text_color(green)
                        .cursor_pointer()
                        .child("إلغاء الإطفاء")
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(|this, _, _, cx| {
                            icon_flow::cancel_scheduled_shutdown();
                            this.shutdown_left_secs = None;
                            cx.notify();
                        })),
                )
        } else {
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .child(div().text_size(px(10. * sc)).text_color(gpui_kit::rgba(0x94A3B8EE)).child("إطفاء تلقائي بعد:"))
                .child(
                    div()
                        .id("gad-pw-cancel-idle")
                        .text_size(px(10. * sc))
                        .text_color(accent)
                        .cursor_pointer()
                        .child("إلغاء أي مؤقت")
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(|_, _, _| icon_flow::cancel_scheduled_shutdown()),
                )
        };

        v_flex()
            .size_full()
            .p(px(12. * sc))
            .justify_between()
            .child(self.header("التحكم بالطاقة والإطفاء", red, cx))
            .child(
                h_flex()
                    .w_full()
                    .gap(px(6. * sc))
                    .child(pbtn("gad-pw-off", "إطفاء الجهاز", red, icon_flow::shutdown_workstation))
                    .child(pbtn("gad-pw-rst", "إعادة التشغيل", amber, icon_flow::restart_workstation)),
            )
            .child(
                h_flex()
                    .w_full()
                    .gap(px(6. * sc))
                    .child(pbtn("gad-pw-hib", "وضع السبات", violet, icon_flow::hibernate_workstation))
                    .child(pbtn("gad-pw-slp", "السكون", accent, icon_flow::sleep_workstation))
                    .child(pbtn("gad-pw-lck", "قفل", green, icon_flow::lock_workstation)),
            )
            .child(status_row)
            .child(timer_row)
            .into_any_element()
    }

    fn render_hud_bar(&self, accent: Hsla, cx: &mut Context<Self>) -> AnyElement {
        let sc = self.sc();
        let green: Hsla = gpui_kit::rgb(0x30D158).into();
        let violet: Hsla = gpui_kit::rgb(0xA78BFA).into();
        let m = &self.metrics;
        let now_dt = chrono::Local::now();
        let ampm = if now_dt.format("%p").to_string() == "AM" { "ص" } else { "م" };
        let now = format!("{} {ampm}", now_dt.format("%I:%M"));
        let kind = self.kind;
        let cur_pct = self.scale_pct;

        let chip = |lbl: &'static str, val: String, col: Hsla| {
            h_flex()
                .gap(px(4. * sc))
                .items_center()
                .child(div().text_size(px(10. * sc)).text_color(gpui_kit::rgba(0x94A3B8DD)).child(lbl))
                .child(div().text_size(px(12. * sc)).font_weight(FontWeight::BOLD).text_color(col).child(val))
        };

        let mini = |id: &'static str, lbl: &'static str, hbg: Hsla| {
            div()
                .id(id)
                .size(px(19. * sc))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(4.))
                .text_size(px(11. * sc))
                .font_weight(FontWeight::BOLD)
                .text_color(gpui_kit::rgba(0xCBD5E1DD))
                .cursor_pointer()
                .hover(move |s| s.bg(hbg).text_color(gpui_kit::rgb(0xFFFFFF)))
                .child(lbl)
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        };

        h_flex()
            .id("gad-hud")
            .size_full()
            .px(px(12. * sc))
            .gap(px(10. * sc))
            .items_center()
            .child(div().text_size(px(12. * sc)).font_weight(FontWeight::BOLD).text_color(gpui_kit::rgb(0xF8FAFC)).child(now))
            .child(chip("المعالج", format!("{}%", m.cpu_pct), accent))
            .child(chip("الذاكرة", format!("{}%", m.ram_pct), violet))
            .child(chip("البطارية", format!("{}%", if m.battery_present { m.battery_pct } else { 100 }), green))
            .child(chip("الصوت", if m.volume_muted { "صامت".into() } else { format!("{}%", m.volume_pct) }, accent))
            .child(div().flex_1())
            .child(mini("gad-hud-sm", "−", accent.opacity(0.32)).on_click(cx.listener(move |this, _, window, cx| {
                this.apply_scale(cur_pct.saturating_sub(15), window, cx);
            })))
            .child(mini("gad-hud-lg", "+", accent.opacity(0.32)).on_click(cx.listener(move |this, _, window, cx| {
                this.apply_scale(cur_pct.saturating_add(15), window, cx);
            })))
            .child(mini("gad-hud-x", "×", gpui_kit::rgba(0xEF444455).into()).on_click(move |_, window, _| {
                OPEN_GADGETS.lock().unwrap_or_else(|e| e.into_inner()).remove(&kind);
                save_state_now();
                window.remove_window();
            }))
            .into_any_element()
    }
}

impl Render for GadgetView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (bg, border, accent) = current_theme().palette();
        let body = match self.kind {
            GadgetKind::CpuRam => self.render_cpu_ram(accent, cx),
            GadgetKind::ClockPower => self.render_clock_power(accent, cx),
            GadgetKind::AnalogClock => self.render_analog_clock(accent, cx),
            GadgetKind::Battery => self.render_battery(cx),
            GadgetKind::Volume => self.render_volume(accent, cx),
            GadgetKind::Drives => self.render_drives(accent, cx),
            GadgetKind::Network => self.render_network(cx),
            GadgetKind::Weather => self.render_weather(accent, cx),
            GadgetKind::Calendar => self.render_calendar(accent, cx),
            GadgetKind::Stopwatch => self.render_stopwatch(accent, cx),
            GadgetKind::QuickNotes => self.render_quick_notes(cx),
            GadgetKind::Uptime => self.render_uptime(accent, cx),
            GadgetKind::QuickLaunch => self.render_quick_launch(accent, cx),
            GadgetKind::PowerControl => self.render_power_control(accent, cx),
            GadgetKind::HudBar => self.render_hud_bar(accent, cx),
        };
        div()
            .id(("gad-root", self.kind as usize))
            .size_full()
            .rounded(theme::RADIUS)
            .bg(bg)
            .border_1()
            .border_color(border)
            .shadow_lg()
            .overflow_hidden()
            .cursor_grab()
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, _| this.start_drag()))
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _, _| {
                if ev.pressed_button == Some(MouseButton::Left) {
                    this.step_drag();
                } else if this.drag.is_some() {
                    this.end_drag();
                }
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, _| this.end_drag()))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|this, _, _, _| this.end_drag()))
            .child(body)
    }
}
