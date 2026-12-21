//! Desktop Icon Flow engine (inspired by IconFlowPro / Desktop Icon Toy).
//!
//! Uses documented Windows Shell COM (`IShellWindows -> IServiceProvider -> IShellBrowser ->
//! IShellView -> IFolderView / IFolderView2`) to read and arrange real Windows desktop icons into
//! 41 geometric & artistic shapes, animate transitions smoothly, adjust icon size/visibility, and
//! save/restore backup snapshots and named profiles.

use std::collections::{HashMap, HashSet};
use std::f64::consts::PI;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::{CloseHandle, FILETIME, HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::NetworkManagement::IpHelper::{FreeMibTable, GetIfTable2, MIB_IF_TABLE2};
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
    CoUninitialize, IServiceProvider,
};
use windows::Win32::System::Diagnostics::Debug::{ReadProcessMemory, WriteProcessMemory};
use windows::Win32::System::Memory::{
    MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE, VirtualAllocEx, VirtualFreeEx,
};
use windows::Win32::System::SystemInformation::{GetTickCount64, GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::{
    GetSystemTimes, OpenProcess, PROCESS_VM_OPERATION, PROCESS_VM_READ, PROCESS_VM_WRITE,
};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON};
use windows::Win32::UI::Shell::Common::{ITEMIDLIST, STRRET, STRRET_CSTR, STRRET_OFFSET, STRRET_WSTR};
use windows::Win32::UI::Shell::{
    FVM_ICON, FWF_AUTOARRANGE, FWF_NOICONS, FWF_SNAPTOGRID, IEnumIDList,
    IFolderView, IFolderView2, IShellBrowser, IShellFolder, IShellWindows, SHGDN_NORMAL,
    SID_STopLevelBrowser, SVGIO_ALLVIEW, SVSI_POSITIONITEM, SWC_DESKTOP, SWFO_NEEDDISPATCH,
    ShellWindows,
};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, FindWindowW, GWL_EXSTYLE, GetClassNameW, GetCursorPos, GetWindowLongPtrW,
    GetWindowRect, GetWindowThreadProcessId, SPI_GETWORKAREA, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SWP_NOZORDER, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SendMessageW,
    SetWindowLongPtrW, SetWindowPos, SystemParametersInfoW, WS_EX_APPWINDOW, WS_EX_TOOLWINDOW,
    WindowFromPoint,
};
use windows::core::{Interface, w};

// -------------------------------------------------------------------------------------------------
// Geometry & Models
// -------------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FlowPoint {
    pub x: f64,
    pub y: f64,
}

impl FlowPoint {
    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }

    pub fn length(self) -> f64 {
        (self.x * self.x + self.y * self.y).sqrt()
    }

    pub fn distance_to(self, other: Self) -> f64 {
        let dx = self.x - other.x;
        let dy = self.y - other.y;
        (dx * dx + dy * dy).sqrt()
    }

    pub fn rotate(self, degrees: f64) -> Self {
        if degrees == 0.0 {
            return self;
        }
        let r = degrees * PI / 180.0;
        let (s, c) = r.sin_cos();
        Self::new(self.x * c - self.y * s, self.x * s + self.y * c)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FlowRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl FlowRect {
    pub fn from_bounds(left: f64, top: f64, right: f64, bottom: f64) -> Self {
        Self {
            x: left,
            y: top,
            width: (right - left).max(0.0),
            height: (bottom - top).max(0.0),
        }
    }

    pub fn left(self) -> f64 {
        self.x
    }
    pub fn top(self) -> f64 {
        self.y
    }
    pub fn right(self) -> f64 {
        self.x + self.width
    }
    pub fn bottom(self) -> f64 {
        self.y + self.height
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShapeCategory {
    Basic,
    Advanced,
    Alignment,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShapeAspect {
    Fit,
    Fill,
}

#[derive(Debug, Clone, Copy)]
pub struct ShapeDef {
    pub id: &'static str,
    pub name_ar: &'static str,
    pub name_en: &'static str,
    pub category: ShapeCategory,
    pub aspect: ShapeAspect,
    pub glyph: &'static str,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DesktopIcon {
    pub key: String,
    pub name: String,
    pub x: i32,
    pub y: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IconPlacement {
    pub key: String,
    pub name: String,
    pub x: i32,
    pub y: i32,
}

#[derive(Debug, Clone)]
pub struct DesktopSnapshot {
    pub icons: Vec<DesktopIcon>,
    pub work_area: FlowRect,
    pub cell_w: f64,
    pub cell_h: f64,
    pub icon_size: i32,
    pub icons_visible: bool,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct LayoutParams {
    pub width_pct: f64,
    pub height_pct: f64,
    pub rotation_deg: f64,
    pub offset_x_pct: f64,
    pub offset_y_pct: f64,
    pub margin: f64,
    pub extra_spacing: f64,
    pub relax_overlaps: bool,
    pub flip_x: bool,
    pub flip_y: bool,
}

impl Default for LayoutParams {
    fn default() -> Self {
        Self {
            width_pct: 78.0,
            height_pct: 78.0,
            rotation_deg: 0.0,
            offset_x_pct: 0.0,
            offset_y_pct: 0.0,
            margin: 36.0,
            extra_spacing: 0.0,
            relax_overlaps: true,
            flip_x: false,
            flip_y: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[repr(u8)]
pub enum DanceStyle {
    Wiggle = 0,
    Hop = 1,
    Orbit = 2,
    Jiggle = 3,
}

impl DanceStyle {
    pub const ALL: &'static [Self] = &[Self::Wiggle, Self::Hop, Self::Orbit, Self::Jiggle];

    pub fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Hop,
            2 => Self::Orbit,
            3 => Self::Jiggle,
            _ => Self::Wiggle,
        }
    }

    pub fn label_ar(self) -> &'static str {
        match self {
            Self::Wiggle => "تمايل خفيف",
            Self::Hop => "قفز لطيف",
            Self::Orbit => "دوران مرح",
            Self::Jiggle => "اهتزاز سريع",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AnimEffect {
    Bounce,
    Orbit,
    Wave,
    Float,
    Pulse,
    Sequential,
    Clock,
    Shake,
    Random,
}

impl AnimEffect {
    pub const ALL: &'static [Self] = &[
        Self::Bounce,
        Self::Orbit,
        Self::Wave,
        Self::Float,
        Self::Pulse,
        Self::Sequential,
        Self::Clock,
        Self::Shake,
        Self::Random,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::Bounce => "bounce",
            Self::Orbit => "orbit",
            Self::Wave => "wave",
            Self::Float => "float",
            Self::Pulse => "pulse",
            Self::Sequential => "sequential",
            Self::Clock => "clock",
            Self::Shake => "shake",
            Self::Random => "random",
        }
    }

    pub fn label_ar(self) -> &'static str {
        match self {
            Self::Bounce => "ارتداد",
            Self::Orbit => "مدار",
            Self::Wave => "موجة",
            Self::Float => "طفو",
            Self::Pulse => "نبض",
            Self::Sequential => "متتابع",
            Self::Clock => "عقارب الساعة",
            Self::Shake => "اهتزاز",
            Self::Random => "عشوائي",
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct AnimConfig {
    pub effect: AnimEffect,
    pub duration_ms: u64,
    pub speed: f64,
    pub intensity: f64,
    pub clockwise: bool,
    pub stagger: bool,
    pub loop_mode: bool,
}

impl Default for AnimConfig {
    fn default() -> Self {
        Self {
            effect: AnimEffect::Bounce,
            duration_ms: 900,
            speed: 1.2,
            intensity: 28.0,
            clockwise: true,
            stagger: false,
            loop_mode: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedProfile {
    pub name: String,
    pub shape_id: String,
    pub saved_at: String,
    pub placements: Vec<IconPlacement>,
}

// -------------------------------------------------------------------------------------------------
// Built-in 41 Shape Library
// -------------------------------------------------------------------------------------------------

const B: ShapeCategory = ShapeCategory::Basic;
const A: ShapeCategory = ShapeCategory::Advanced;
const AL: ShapeCategory = ShapeCategory::Alignment;
const FIT: ShapeAspect = ShapeAspect::Fit;
const FILL: ShapeAspect = ShapeAspect::Fill;

pub const SHAPES: &[ShapeDef] = &[
    // Basic (24 — including 4 Heart styles!)
    ShapeDef { id: "heart", name_ar: "قلب كلاسيكي", name_en: "Classic Heart", category: B, aspect: FIT, glyph: "♥" },
    ShapeDef { id: "heart-double", name_ar: "قلب مزدوج", name_en: "Double Heart", category: B, aspect: FIT, glyph: "♡" },
    ShapeDef { id: "heart-twin", name_ar: "قلبين متجاورين", name_en: "Twin Hearts", category: B, aspect: FILL, glyph: "♥♥" },
    ShapeDef { id: "heart-filled", name_ar: "قلب ممتلئ", name_en: "Filled Heart", category: B, aspect: FIT, glyph: "❤" },
    ShapeDef { id: "circle", name_ar: "دائرة", name_en: "Circle", category: B, aspect: FIT, glyph: "●" },
    ShapeDef { id: "ellipse", name_ar: "بيضاوي", name_en: "Ellipse", category: B, aspect: FIT, glyph: "⬭" },
    ShapeDef { id: "h-ellipse", name_ar: "بيضاوي أفقي", name_en: "Horizontal Ellipse", category: B, aspect: FIT, glyph: "⬭" },
    ShapeDef { id: "v-ellipse", name_ar: "بيضاوي رأسي", name_en: "Vertical Ellipse", category: B, aspect: FIT, glyph: "⬯" },
    ShapeDef { id: "star5", name_ar: "نجمة خماسية", name_en: "Five-Point Star", category: B, aspect: FIT, glyph: "★" },
    ShapeDef { id: "star4", name_ar: "نجمة رباعية", name_en: "Four-Point Star", category: B, aspect: FIT, glyph: "✦" },
    ShapeDef { id: "star6", name_ar: "نجمة سداسية", name_en: "Six-Point Star", category: B, aspect: FIT, glyph: "✶" },
    ShapeDef { id: "spiral", name_ar: "حلزون", name_en: "Spiral", category: B, aspect: FIT, glyph: "◎" },
    ShapeDef { id: "double-spiral", name_ar: "حلزون مزدوج", name_en: "Double Spiral", category: B, aspect: FIT, glyph: "§" },
    ShapeDef { id: "square", name_ar: "مربع", name_en: "Square", category: B, aspect: FIT, glyph: "■" },
    ShapeDef { id: "rectangle", name_ar: "مستطيل", name_en: "Rectangle", category: B, aspect: FILL, glyph: "▭" },
    ShapeDef { id: "rounded-rectangle", name_ar: "مستطيل دائري", name_en: "Rounded Rect", category: B, aspect: FILL, glyph: "▢" },
    ShapeDef { id: "triangle", name_ar: "مثلث", name_en: "Triangle", category: B, aspect: FIT, glyph: "▲" },
    ShapeDef { id: "diamond", name_ar: "معيّن", name_en: "Diamond", category: B, aspect: FIT, glyph: "◆" },
    ShapeDef { id: "pentagon", name_ar: "خماسي", name_en: "Pentagon", category: B, aspect: FIT, glyph: "⬠" },
    ShapeDef { id: "hexagon", name_ar: "سداسي", name_en: "Hexagon", category: B, aspect: FIT, glyph: "⬡" },
    ShapeDef { id: "octagon", name_ar: "ثماني", name_en: "Octagon", category: B, aspect: FIT, glyph: "⬢" },
    ShapeDef { id: "polygon", name_ar: "مضلّع", name_en: "Polygon", category: B, aspect: FIT, glyph: "⬢" },
    ShapeDef { id: "clock", name_ar: "ساعة", name_en: "Clock", category: B, aspect: FIT, glyph: "◔" },
    ShapeDef { id: "grid", name_ar: "شبكة منظمة", name_en: "Classic Grid", category: B, aspect: FILL, glyph: "⊞" },
    // Advanced (25)
    ShapeDef { id: "lightning", name_ar: "شعار برق", name_en: "Barq Lightning", category: A, aspect: FIT, glyph: "⚡" },
    ShapeDef { id: "crown", name_ar: "تاج ملكي", name_en: "Crown", category: A, aspect: FIT, glyph: "♛" },
    ShapeDef { id: "moon-stars", name_ar: "هلال ونجمة", name_en: "Crescent & Star", category: A, aspect: FIT, glyph: "☪" },
    ShapeDef { id: "rose", name_ar: "وردة رباعية", name_en: "Rose Curve", category: A, aspect: FIT, glyph: "❀" },
    ShapeDef { id: "clover", name_ar: "برسيم رباعي", name_en: "Four-Leaf Clover", category: A, aspect: FIT, glyph: "☘" },
    ShapeDef { id: "diamond-double", name_ar: "معيّن مزدوج", name_en: "Double Diamond", category: A, aspect: FIT, glyph: "◈" },
    ShapeDef { id: "hourglass", name_ar: "ساعة رملية", name_en: "Hourglass", category: A, aspect: FIT, glyph: "⧗" },
    ShapeDef { id: "arrow", name_ar: "سهم", name_en: "Arrow", category: A, aspect: FIT, glyph: "➤" },
    ShapeDef { id: "frame", name_ar: "إطار مزدوج", name_en: "Double Frame", category: A, aspect: FILL, glyph: "▣" },
    ShapeDef { id: "cross", name_ar: "تقاطع (+)", name_en: "Plus Cross", category: A, aspect: FIT, glyph: "✚" },
    ShapeDef { id: "shield", name_ar: "درع", name_en: "Shield", category: A, aspect: FIT, glyph: "⛨" },
    ShapeDef { id: "infinity", name_ar: "لانهاية", name_en: "Infinity", category: A, aspect: FIT, glyph: "∞" },
    ShapeDef { id: "flower", name_ar: "زهرة", name_en: "Flower", category: A, aspect: FIT, glyph: "✿" },
    ShapeDef { id: "butterfly", name_ar: "فراشة", name_en: "Butterfly", category: A, aspect: FIT, glyph: "❖" },
    ShapeDef { id: "wave", name_ar: "موجة", name_en: "Wave", category: A, aspect: FILL, glyph: "〰" },
    ShapeDef { id: "concentric", name_ar: "دوائر متحدة", name_en: "Concentric", category: A, aspect: FIT, glyph: "◎" },
    ShapeDef { id: "galaxy", name_ar: "مجرة", name_en: "Galaxy", category: A, aspect: FIT, glyph: "✺" },
    ShapeDef { id: "sun", name_ar: "شمس", name_en: "Sun", category: A, aspect: FIT, glyph: "☀" },
    ShapeDef { id: "crescent", name_ar: "هلال", name_en: "Crescent", category: A, aspect: FIT, glyph: "☾" },
    ShapeDef { id: "snowflake", name_ar: "ندفة ثلج", name_en: "Snowflake", category: A, aspect: FIT, glyph: "❄" },
    ShapeDef { id: "tree", name_ar: "شجرة", name_en: "Tree", category: A, aspect: FIT, glyph: "▲" },
    ShapeDef { id: "orbit", name_ar: "مدار دائري", name_en: "Orbit", category: A, aspect: FIT, glyph: "⚛" },
    ShapeDef { id: "dna", name_ar: "الحمض النووي", name_en: "DNA", category: A, aspect: FIT, glyph: "⧖" },
    ShapeDef { id: "mandala", name_ar: "ماندالا", name_en: "Mandala", category: A, aspect: FIT, glyph: "❂" },
    ShapeDef { id: "random", name_ar: "تكوين فني", name_en: "Random Art", category: A, aspect: FILL, glyph: "◈" },
    // Alignment (6)
    ShapeDef { id: "align-horizontal", name_ar: "أفقي وسط", name_en: "Horizontal", category: AL, aspect: FILL, glyph: "━" },
    ShapeDef { id: "align-vertical", name_ar: "رأسي وسط", name_en: "Vertical", category: AL, aspect: FILL, glyph: "┃" },
    ShapeDef { id: "align-left", name_ar: "محاذاة يسار", name_en: "Left", category: AL, aspect: FILL, glyph: "┣" },
    ShapeDef { id: "align-right", name_ar: "محاذاة يمين", name_en: "Right", category: AL, aspect: FILL, glyph: "┫" },
    ShapeDef { id: "align-top", name_ar: "محاذاة أعلى", name_en: "Top", category: AL, aspect: FILL, glyph: "┳" },
    ShapeDef { id: "align-bottom", name_ar: "محاذاة أسفل", name_en: "Bottom", category: AL, aspect: FILL, glyph: "┻" },
];

pub fn find_shape(id: &str) -> &'static ShapeDef {
    SHAPES.iter().find(|s| s.id == id).unwrap_or(&SHAPES[0])
}

fn is_alignment(id: &str) -> bool {
    matches!(
        id,
        "align-horizontal" | "align-vertical" | "align-left" | "align-right" | "align-top" | "align-bottom"
    )
}

fn is_path_sensitive(id: &str) -> bool {
    matches!(
        id,
        "heart"
            | "heart-double"
            | "heart-twin"
            | "heart-filled"
            | "lightning"
            | "crown"
            | "moon-stars"
            | "hourglass"
            | "arrow"
            | "cross"
            | "shield"
            | "triangle"
            | "diamond"
            | "diamond-double"
            | "pentagon"
            | "hexagon"
            | "octagon"
            | "star4"
            | "star5"
            | "star6"
            | "polygon"
            | "clock"
            | "crescent"
            | "tree"
    )
}

// -------------------------------------------------------------------------------------------------
// Geometry helpers
// -------------------------------------------------------------------------------------------------

fn regular_polygon(sides: usize, rot_deg: f64, radius: f64) -> Vec<FlowPoint> {
    (0..sides)
        .map(|i| {
            let a = (rot_deg + i as f64 * 360.0 / sides as f64) * PI / 180.0;
            FlowPoint::new(a.cos() * radius, a.sin() * radius)
        })
        .collect()
}

fn star_poly(points: usize, inner_ratio: f64) -> Vec<FlowPoint> {
    (0..points * 2)
        .map(|i| {
            let a = (-90.0 + i as f64 * 180.0 / points as f64) * PI / 180.0;
            let r = if i % 2 == 0 { 1.0 } else { inner_ratio };
            FlowPoint::new(a.cos() * r, a.sin() * r)
        })
        .collect()
}

fn rounded_rect(half_w: f64, half_h: f64, radius: f64, corner_segs: usize) -> Vec<FlowPoint> {
    let r = radius.min(half_w.min(half_h));
    let mut pts = Vec::new();
    let mut arc = |cx: f64, cy: f64, start_deg: f64, end_deg: f64| {
        for i in 0..=corner_segs {
            let a = (start_deg + (end_deg - start_deg) * i as f64 / corner_segs as f64) * PI / 180.0;
            pts.push(FlowPoint::new(cx + a.cos() * r, cy + a.sin() * r));
        }
    };
    arc(half_w - r, -(half_h - r), -90.0, 0.0);
    arc(half_w - r, half_h - r, 0.0, 90.0);
    arc(-(half_w - r), half_h - r, 90.0, 180.0);
    arc(-(half_w - r), -(half_h - r), 180.0, 270.0);
    pts
}

fn polyline_length(pts: &[FlowPoint], closed: bool) -> f64 {
    if pts.len() < 2 {
        return 0.0;
    }
    let mut len = 0.0;
    for w in pts.windows(2) {
        len += w[0].distance_to(w[1]);
    }
    if closed {
        len += pts[0].distance_to(*pts.last().unwrap());
    }
    len
}

pub fn resample(pts: &[FlowPoint], n: usize, closed: bool) -> Vec<FlowPoint> {
    if n == 0 || pts.is_empty() {
        return Vec::new();
    }
    if pts.len() == 1 {
        return vec![pts[0]; n];
    }
    let mut segs: Vec<(FlowPoint, FlowPoint)> = pts.windows(2).map(|w| (w[0], w[1])).collect();
    if closed {
        segs.push((*pts.last().unwrap(), pts[0]));
    }
    let total: f64 = segs.iter().map(|(a, b)| a.distance_to(*b)).sum();
    if total <= 1e-9 {
        return vec![pts[0]; n];
    }
    let step = if closed {
        total / n as f64
    } else if n == 1 {
        0.0
    } else {
        total / (n - 1) as f64
    };
    let mut out = Vec::with_capacity(n);
    for k in 0..n {
        if !closed && k == 0 {
            out.push(pts[0]);
            continue;
        }
        if !closed && k == n - 1 {
            out.push(*pts.last().unwrap());
            continue;
        }
        let target = if !closed && n == 1 {
            total / 2.0
        } else {
            (k as f64 * step).min(total - 1e-9)
        };
        let mut acc = 0.0;
        for &(a, b) in &segs {
            let d = a.distance_to(b);
            if d <= 1e-12 {
                continue;
            }
            if acc + d >= target - 1e-9 {
                let t = ((target - acc) / d).clamp(0.0, 1.0);
                out.push(FlowPoint::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t));
                break;
            }
            acc += d;
        }
    }
    while out.len() < n {
        out.push(*pts.last().unwrap());
    }
    out
}

fn bounds(pts: &[FlowPoint]) -> (f64, f64, f64, f64) {
    if pts.is_empty() {
        return (0.0, 0.0, 0.0, 0.0);
    }
    let (mut min_x, mut min_y, mut max_x, mut max_y) =
        (f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
    for p in pts {
        min_x = min_x.min(p.x);
        min_y = min_y.min(p.y);
        max_x = max_x.max(p.x);
        max_y = max_y.max(p.y);
    }
    (min_x, min_y, max_x, max_y)
}

// -------------------------------------------------------------------------------------------------
// Shape Generators
// -------------------------------------------------------------------------------------------------

pub fn generate_shape(shape_id: &str, count: usize) -> Vec<FlowPoint> {
    if count == 0 {
        return Vec::new();
    }
    if count == 1 {
        return vec![FlowPoint::new(0.0, 0.0)];
    }
    match shape_id {
        "circle" | "clock" => {
            if count > 30 {
                circle_smart(count)
            } else {
                resample(&regular_circle(32), count, true)
            }
        }
        "polygon" => resample(&regular_polygon(7, -90.0, 1.0), count, true),
        "ellipse" => resample(&ellipse_pts(1.0, 0.64, 180), count, true),
        "h-ellipse" => resample(&ellipse_pts(1.0, 0.42, 180), count, true),
        "v-ellipse" => resample(&ellipse_pts(0.42, 1.0, 180), count, true),
        "rectangle" | "square" => resample(
            &[
                FlowPoint::new(-1.0, -1.0),
                FlowPoint::new(1.0, -1.0),
                FlowPoint::new(1.0, 1.0),
                FlowPoint::new(-1.0, 1.0),
            ],
            count,
            true,
        ),
        "rounded-rectangle" => resample(&rounded_rect(1.0, 0.72, 0.24, 10), count, true),
        "triangle" => resample(&regular_polygon(3, -90.0, 1.0), count, true),
        "diamond" => resample(&regular_polygon(4, -90.0, 1.0), count, true),
        "pentagon" => resample(&regular_polygon(5, -90.0, 1.0), count, true),
        "hexagon" => resample(&regular_polygon(6, -90.0, 1.0), count, true),
        "octagon" => resample(&regular_polygon(8, -90.0, 1.0), count, true),
        "spiral" => resample(&dense_spiral(1.0, 0.06, 2.35, 0.0), count, false),
        "double-spiral" => double_spiral(count),
        "heart" => resample(&dense_heart(), count, true),
        "heart-double" => double_heart(count),
        "heart-twin" => twin_hearts(count),
        "heart-filled" => filled_heart(count),
        "lightning" => resample(&lightning_polygon(), count, true),
        "crown" => resample(&crown_polygon(), count, true),
        "moon-stars" => moon_and_star(count),
        "rose" => resample(&dense_rose(), count, true),
        "clover" => resample(&dense_clover(), count, true),
        "diamond-double" => double_diamond(count),
        "hourglass" => resample(&hourglass_polygon(), count, true),
        "arrow" => resample(&arrow_polygon(), count, true),
        "frame" => double_frame(count),
        "cross" => resample(&cross_polygon(), count, true),
        "shield" => resample(&shield_polygon(), count, true),
        "star4" => resample(&star_poly(4, 0.34), count, true),
        "star5" => resample(&star_poly(5, 0.43), count, true),
        "star6" => resample(&star_poly(6, 0.52), count, true),
        "infinity" => resample(&dense_infinity(), count, true),
        "flower" => resample(&dense_flower(), count, true),
        "butterfly" => resample(&dense_butterfly(), count, true),
        "wave" => resample(&dense_wave(), count, false),
        "concentric" => concentric(count),
        "galaxy" => galaxy(count),
        "sun" => sun(count),
        "crescent" => resample(&dense_crescent(), count, true),
        "snowflake" => snowflake(count),
        "tree" => resample(&tree_polygon(), count, true),
        "orbit" => orbit(count),
        "dna" => dna(count),
        "mandala" => mandala(count),
        "random" => random_artistic(count),
        _ => resample(&regular_circle(32), count, true),
    }
}

fn regular_circle(steps: usize) -> Vec<FlowPoint> {
    (0..steps)
        .map(|i| {
            let a = 2.0 * PI * i as f64 / steps as f64 - PI / 2.0;
            FlowPoint::new(a.cos(), a.sin())
        })
        .collect()
}

fn ellipse_pts(rx: f64, ry: f64, steps: usize) -> Vec<FlowPoint> {
    (0..steps)
        .map(|i| {
            let a = 2.0 * PI * i as f64 / steps as f64;
            FlowPoint::new(a.cos() * rx, a.sin() * ry)
        })
        .collect()
}

fn circle_smart(n: usize) -> Vec<FlowPoint> {
    let rings = ((n as f64 / 26.0).ceil() as usize).max(2);
    let radii: Vec<f64> = (0..rings).map(|k| 1.0 - 0.55 * k as f64 / (rings - 1) as f64).collect();
    let wsum: f64 = radii.iter().sum();
    let mut counts: Vec<usize> = radii.iter().map(|r| ((n as f64 * r / wsum).round() as usize).max(1)).collect();
    let mut assigned: usize = counts.iter().sum();
    let mut idx = 0;
    while assigned > n {
        if counts[idx] > 1 {
            counts[idx] -= 1;
            assigned -= 1;
        }
        idx = (idx + 1) % rings;
    }
    idx = 0;
    while assigned < n {
        counts[idx] += 1;
        assigned += 1;
        idx = (idx + 1) % rings;
    }
    let mut out = Vec::with_capacity(n);
    for (k, &c) in counts.iter().enumerate() {
        for i in 0..c {
            let a = 2.0 * PI * i as f64 / c as f64 - PI / 2.0;
            out.push(FlowPoint::new(a.cos() * radii[k], a.sin() * radii[k]));
        }
    }
    out
}

fn dense_spiral(max_r: f64, min_r: f64, turns: f64, phase: f64) -> Vec<FlowPoint> {
    const SAMPLES: usize = 650;
    (0..SAMPLES)
        .map(|i| {
            let t = i as f64 / (SAMPLES - 1) as f64;
            let angle = phase + t * turns * 2.0 * PI;
            let r = min_r + (max_r - min_r) * t;
            FlowPoint::new(angle.cos() * r, angle.sin() * r)
        })
        .collect()
}

fn double_spiral(n: usize) -> Vec<FlowPoint> {
    let arm_a = n.div_ceil(2);
    let arm_b = n / 2;
    let a = resample(&dense_spiral(1.0, 0.05, 2.15, 0.0), arm_a, false);
    let b = resample(&dense_spiral(1.0, 0.05, 2.15, PI), arm_b, false);
    let mut out = Vec::with_capacity(n);
    for i in 0..arm_a {
        out.push(a[i]);
        if i < arm_b {
            out.push(b[i]);
        }
    }
    out
}

fn dense_heart() -> Vec<FlowPoint> {
    (0..240)
        .map(|i| {
            let t = 2.0 * PI * i as f64 / 240.0;
            let x = 16.0 * t.sin().powi(3);
            let y = 13.0 * t.cos() - 5.0 * (2.0 * t).cos() - 2.0 * (3.0 * t).cos() - (4.0 * t).cos();
            FlowPoint::new(x / 17.0, -y / 17.0)
        })
        .collect()
}

/// Double nested heart (inner heart + outer heart).
fn double_heart(n: usize) -> Vec<FlowPoint> {
    if n < 8 {
        return resample(&dense_heart(), n, true);
    }
    let inner_n = ((n as f64 * 0.36).round() as usize).max(3).min(n - 3);
    let outer_n = n - inner_n;
    let base = dense_heart();
    let outer = resample(&base, outer_n, true);
    let inner_poly: Vec<FlowPoint> = base.iter().map(|p| FlowPoint::new(p.x * 0.54, p.y * 0.54 + 0.04)).collect();
    let inner = resample(&inner_poly, inner_n, true);
    let mut out = Vec::with_capacity(n);
    out.extend(outer);
    out.extend(inner);
    out
}

/// Two hearts side-by-side (twin hearts).
fn twin_hearts(n: usize) -> Vec<FlowPoint> {
    let left_n = n.div_ceil(2);
    let right_n = n - left_n;
    let base = dense_heart();
    let left_poly: Vec<FlowPoint> = base.iter().map(|p| FlowPoint::new(p.x * 0.46 - 0.52, p.y * 0.65)).collect();
    let right_poly: Vec<FlowPoint> = base.iter().map(|p| FlowPoint::new(p.x * 0.46 + 0.52, p.y * 0.65)).collect();
    let mut out = Vec::with_capacity(n);
    out.extend(resample(&left_poly, left_n, true));
    if right_n > 0 {
        out.extend(resample(&right_poly, right_n, true));
    }
    out
}

/// Filled heart: outer heart + mid heart + center core.
fn filled_heart(n: usize) -> Vec<FlowPoint> {
    if n < 12 {
        return double_heart(n);
    }
    let outer_n = ((n as f64 * 0.54).round() as usize).max(5);
    let mid_n = ((n as f64 * 0.32).round() as usize).max(3).min(n - outer_n);
    let core_n = n.saturating_sub(outer_n + mid_n);
    let base = dense_heart();
    let mut out = Vec::with_capacity(n);
    out.extend(resample(&base, outer_n, true));
    let mid_poly: Vec<FlowPoint> = base.iter().map(|p| FlowPoint::new(p.x * 0.64, p.y * 0.64 + 0.03)).collect();
    out.extend(resample(&mid_poly, mid_n, true));
    if core_n == 1 {
        out.push(FlowPoint::new(0.0, 0.05));
    } else if core_n > 1 {
        let core_poly: Vec<FlowPoint> = base.iter().map(|p| FlowPoint::new(p.x * 0.28, p.y * 0.28 + 0.06)).collect();
        out.extend(resample(&core_poly, core_n, true));
    }
    out
}

/// Signature Barq Files lightning bolt!
fn lightning_polygon() -> Vec<FlowPoint> {
    vec![
        FlowPoint::new(0.18, -1.0),
        FlowPoint::new(-0.56, 0.08),
        FlowPoint::new(-0.04, 0.08),
        FlowPoint::new(-0.24, 1.0),
        FlowPoint::new(0.56, -0.10),
        FlowPoint::new(0.04, -0.10),
    ]
}

fn crown_polygon() -> Vec<FlowPoint> {
    vec![
        FlowPoint::new(-0.92, 0.72),
        FlowPoint::new(-0.96, -0.42),
        FlowPoint::new(-0.46, 0.14),
        FlowPoint::new(0.0, -0.78),
        FlowPoint::new(0.46, 0.14),
        FlowPoint::new(0.96, -0.42),
        FlowPoint::new(0.92, 0.72),
    ]
}

fn moon_and_star(n: usize) -> Vec<FlowPoint> {
    let star_n = if n >= 10 { ((n as f64 * 0.28).round() as usize).max(5).min(10) } else { 0 };
    let moon_n = n - star_n;
    let moon_poly: Vec<FlowPoint> = dense_crescent().into_iter().map(|p| FlowPoint::new(p.x * 0.76 - 0.18, p.y * 0.85)).collect();
    let mut out = Vec::with_capacity(n);
    out.extend(resample(&moon_poly, moon_n, true));
    if star_n > 0 {
        let star_p: Vec<FlowPoint> = star_poly(5, 0.44).into_iter().map(|p| FlowPoint::new(p.x * 0.34 + 0.48, p.y * 0.34 - 0.06)).collect();
        out.extend(resample(&star_p, star_n, true));
    }
    out
}

fn dense_rose() -> Vec<FlowPoint> {
    (0..360)
        .map(|i| {
            let t = 2.0 * PI * i as f64 / 360.0;
            let r = (2.0 * t).cos().abs().powf(0.75) * 0.85 + 0.15;
            FlowPoint::new(t.cos() * r, t.sin() * r)
        })
        .collect()
}

fn dense_clover() -> Vec<FlowPoint> {
    (0..360)
        .map(|i| {
            let t = 2.0 * PI * i as f64 / 360.0;
            let r = 0.55 + 0.45 * (4.0 * t).sin();
            FlowPoint::new(t.cos() * r, t.sin() * r)
        })
        .collect()
}

fn double_diamond(n: usize) -> Vec<FlowPoint> {
    if n < 8 {
        return resample(&regular_polygon(4, -90.0, 1.0), n, true);
    }
    let inner_n = ((n as f64 * 0.36).round() as usize).max(4).min(n - 4);
    let outer_n = n - inner_n;
    let mut out = Vec::with_capacity(n);
    out.extend(resample(&regular_polygon(4, -90.0, 1.0), outer_n, true));
    out.extend(resample(&regular_polygon(4, -90.0, 0.52), inner_n, true));
    out
}

fn hourglass_polygon() -> Vec<FlowPoint> {
    vec![
        FlowPoint::new(-0.82, -1.0),
        FlowPoint::new(0.82, -1.0),
        FlowPoint::new(0.14, 0.0),
        FlowPoint::new(0.82, 1.0),
        FlowPoint::new(-0.82, 1.0),
        FlowPoint::new(-0.14, 0.0),
    ]
}

fn arrow_polygon() -> Vec<FlowPoint> {
    vec![
        FlowPoint::new(-1.0, -0.34),
        FlowPoint::new(0.12, -0.34),
        FlowPoint::new(0.12, -0.82),
        FlowPoint::new(1.0, 0.0),
        FlowPoint::new(0.12, 0.82),
        FlowPoint::new(0.12, 0.34),
        FlowPoint::new(-1.0, 0.34),
    ]
}

fn double_frame(n: usize) -> Vec<FlowPoint> {
    let outer_box = [
        FlowPoint::new(-1.0, -1.0),
        FlowPoint::new(1.0, -1.0),
        FlowPoint::new(1.0, 1.0),
        FlowPoint::new(-1.0, 1.0),
    ];
    if n < 12 {
        return resample(&outer_box, n, true);
    }
    let inner_n = ((n as f64 * 0.35).round() as usize).max(4).min(n - 4);
    let outer_n = n - inner_n;
    let inner_box = [
        FlowPoint::new(-0.56, -0.56),
        FlowPoint::new(0.56, -0.56),
        FlowPoint::new(0.56, 0.56),
        FlowPoint::new(-0.56, 0.56),
    ];
    let mut out = Vec::with_capacity(n);
    out.extend(resample(&outer_box, outer_n, true));
    out.extend(resample(&inner_box, inner_n, true));
    out
}

fn cross_polygon() -> Vec<FlowPoint> {
    vec![
        FlowPoint::new(-0.30, -1.0),
        FlowPoint::new(0.30, -1.0),
        FlowPoint::new(0.30, -0.30),
        FlowPoint::new(1.0, -0.30),
        FlowPoint::new(1.0, 0.30),
        FlowPoint::new(0.30, 0.30),
        FlowPoint::new(0.30, 1.0),
        FlowPoint::new(-0.30, 1.0),
        FlowPoint::new(-0.30, 0.30),
        FlowPoint::new(-1.0, 0.30),
        FlowPoint::new(-1.0, -0.30),
        FlowPoint::new(-0.30, -0.30),
    ]
}

fn shield_polygon() -> Vec<FlowPoint> {
    vec![
        FlowPoint::new(0.0, -1.0),
        FlowPoint::new(0.86, -0.72),
        FlowPoint::new(0.82, 0.12),
        FlowPoint::new(0.46, 0.68),
        FlowPoint::new(0.0, 1.0),
        FlowPoint::new(-0.46, 0.68),
        FlowPoint::new(-0.82, 0.12),
        FlowPoint::new(-0.86, -0.72),
    ]
}

fn dense_infinity() -> Vec<FlowPoint> {
    (0..240)
        .map(|i| {
            let t = 2.0 * PI * i as f64 / 240.0;
            let d = 1.0 + t.sin().powi(2);
            FlowPoint::new(2.0 * t.cos() / d, 1.35 * t.sin() * t.cos() / d)
        })
        .collect()
}

fn dense_flower() -> Vec<FlowPoint> {
    (0..300)
        .map(|i| {
            let t = 2.0 * PI * i as f64 / 300.0;
            let r = 0.58 + 0.42 * (6.0 * t).cos();
            FlowPoint::new(t.cos() * r, t.sin() * r)
        })
        .collect()
}

fn dense_butterfly() -> Vec<FlowPoint> {
    const SAMPLES: usize = 960;
    (0..=SAMPLES)
        .map(|i| {
            let t = 24.0 * PI * i as f64 / SAMPLES as f64;
            let e = t.cos().exp() - 2.0 * (4.0 * t).cos() - (t / 12.0).sin().powi(5);
            FlowPoint::new(t.sin() * e, -t.cos() * e)
        })
        .collect()
}

fn dense_wave() -> Vec<FlowPoint> {
    (0..200)
        .map(|i| {
            let u = i as f64 / 199.0;
            FlowPoint::new(-1.0 + 2.0 * u, 0.34 * (u * PI * 2.5).sin())
        })
        .collect()
}

fn concentric(n: usize) -> Vec<FlowPoint> {
    let rings = ((n as f64 / 5.0).sqrt().ceil() as usize).max(1);
    let wsum = (rings * (rings + 1)) as f64 / 2.0;
    let mut counts = vec![0usize; rings];
    let mut assigned = 0usize;
    for k in 0..rings {
        let min_c = if k == 0 && n < 4 { 0 } else { 1 };
        counts[k] = ((n as f64 * (k + 1) as f64 / wsum).round() as usize).max(min_c);
        assigned += counts[k];
    }
    let mut idx = rings - 1;
    while assigned > n {
        if counts[idx] > 1 {
            counts[idx] -= 1;
            assigned -= 1;
        }
        idx = (idx + rings - 1) % rings;
    }
    idx = 0;
    while assigned < n {
        counts[idx] += 1;
        assigned += 1;
        idx = (idx + 1) % rings;
    }
    let mut out = Vec::with_capacity(n);
    for (k, &c) in counts.iter().enumerate() {
        let r = (k + 1) as f64 / rings as f64;
        for i in 0..c {
            let a = 2.0 * PI * i as f64 / c as f64 - PI / 2.0;
            out.push(FlowPoint::new(a.cos() * r, a.sin() * r));
        }
    }
    out
}

fn galaxy(n: usize) -> Vec<FlowPoint> {
    let arms = if n < 14 { 2 } else if n < 36 { 3 } else { 4 };
    let denom = ((n.saturating_sub(1)) / arms).max(1) as f64;
    (0..n)
        .map(|i| {
            let arm = i % arms;
            let t = if n == 1 { 1.0 } else { (i / arms) as f64 / denom };
            let u = 1.0 - t;
            let angle = arm as f64 * 2.0 * PI / arms as f64 + u * 4.2 * PI;
            let r = 0.08 + 0.92 * u;
            FlowPoint::new(angle.cos() * r, angle.sin() * r)
        })
        .collect()
}

fn sun(n: usize) -> Vec<FlowPoint> {
    let arms = 12usize;
    let inner = if n >= 10 { (n as f64 * 0.35).round() as usize } else { 0 };
    let outer = n - inner;
    let mut out = Vec::with_capacity(n);
    for i in 0..inner {
        let a = 2.0 * PI * i as f64 / inner as f64 - PI / 2.0;
        out.push(FlowPoint::new(a.cos() * 0.43, a.sin() * 0.43));
    }
    let ray: Vec<FlowPoint> = (0..arms * 2)
        .map(|i| {
            let a = PI * i as f64 / arms as f64 - PI / 2.0;
            let r = if i % 2 == 0 { 1.0 } else { 0.62 };
            FlowPoint::new(a.cos() * r, a.sin() * r)
        })
        .collect();
    out.extend(resample(&ray, outer, true));
    out
}

fn dense_crescent() -> Vec<FlowPoint> {
    let d = 0.35_f64;
    let r2 = 0.80_f64;
    let x = (1.0 + d * d - r2 * r2) / (2.0 * d);
    let alpha = x.clamp(-1.0, 1.0).acos();
    let steps = 140usize;
    let mut pts = Vec::with_capacity((steps + 1) * 2);
    for i in 0..=steps {
        let a = alpha + (2.0 * PI - 2.0 * alpha) * i as f64 / steps as f64;
        pts.push(FlowPoint::new(a.cos(), a.sin()));
    }
    let beta = ((x - d) / r2).clamp(-1.0, 1.0).acos();
    for i in 0..=steps {
        let phi = -beta - (2.0 * PI - 2.0 * beta) * i as f64 / steps as f64;
        pts.push(FlowPoint::new(d + phi.cos() * r2, phi.sin() * r2));
    }
    pts
}

fn snowflake(n: usize) -> Vec<FlowPoint> {
    let mut segs = Vec::with_capacity(30);
    for arm in 0..6 {
        let base = arm as f64 * PI / 3.0 - PI / 2.0;
        let p = |r: f64, off: f64| FlowPoint::new((base + off).cos() * r, (base + off).sin() * r);
        segs.push((p(0.14, 0.0), p(1.0, 0.0)));
        segs.push((p(0.43, 0.0), p(0.72, 1.0)));
        segs.push((p(0.43, 0.0), p(0.72, -1.0)));
        segs.push((p(0.68, 0.0), p(0.90, 0.95)));
        segs.push((p(0.68, 0.0), p(0.90, -0.95)));
    }
    let lengths: Vec<f64> = segs.iter().map(|(a, b)| a.distance_to(*b).max(0.05)).collect();
    let total: f64 = lengths.iter().sum();
    let m = segs.len();
    let mut counts = vec![0usize; m];
    if n >= m {
        counts.fill(1);
        let extra = n - m;
        let quotas: Vec<f64> = lengths.iter().map(|l| extra as f64 * l / total).collect();
        let mut used = 0usize;
        for i in 0..m {
            let q = quotas[i].floor() as usize;
            counts[i] += q;
            used += q;
        }
        let mut order: Vec<usize> = (0..m).collect();
        order.sort_by(|&a, &b| {
            let fa = quotas[a] - quotas[a].floor();
            let fb = quotas[b] - quotas[b].floor();
            fb.partial_cmp(&fa).unwrap_or(std::cmp::Ordering::Equal)
        });
        let mut k = 0;
        while used < extra {
            counts[order[k % m]] += 1;
            used += 1;
            k += 1;
        }
    } else {
        let mut order: Vec<usize> = (0..m).collect();
        order.sort_by(|&a, &b| lengths[b].partial_cmp(&lengths[a]).unwrap_or(std::cmp::Ordering::Equal));
        for &i in order.iter().take(n) {
            counts[i] = 1;
        }
    }
    let mut out = Vec::with_capacity(n);
    for (i, &c) in counts.iter().enumerate() {
        for k in 0..c {
            let t = (k as f64 + 0.5) / c as f64;
            let (a, b) = segs[i];
            out.push(FlowPoint::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t));
        }
    }
    out
}

fn tree_polygon() -> Vec<FlowPoint> {
    vec![
        FlowPoint::new(-0.12, 1.0),
        FlowPoint::new(-0.12, 0.74),
        FlowPoint::new(-0.55, 0.74),
        FlowPoint::new(-0.27, 0.38),
        FlowPoint::new(-0.74, 0.38),
        FlowPoint::new(-0.40, 0.04),
        FlowPoint::new(-1.0, 0.04),
        FlowPoint::new(0.0, -1.0),
        FlowPoint::new(1.0, 0.04),
        FlowPoint::new(0.40, 0.04),
        FlowPoint::new(0.74, 0.38),
        FlowPoint::new(0.27, 0.38),
        FlowPoint::new(0.55, 0.74),
        FlowPoint::new(0.12, 0.74),
        FlowPoint::new(0.12, 1.0),
    ]
}

fn orbit(n: usize) -> Vec<FlowPoint> {
    const RINGS: usize = 3;
    let mut out = Vec::with_capacity(n);
    for r in 0..RINGS {
        let c = n / RINGS + usize::from(r < n % RINGS);
        let rot = r as f64 * 60.0;
        for i in 0..c {
            let a = 2.0 * PI * i as f64 / c.max(1) as f64 + r as f64 * 0.7;
            out.push(FlowPoint::new(a.cos(), a.sin() * 0.42).rotate(rot));
        }
    }
    out
}

fn dna(n: usize) -> Vec<FlowPoint> {
    let strand = |sign: f64| -> Vec<FlowPoint> {
        (0..160)
            .map(|i| {
                let u = i as f64 / 159.0;
                FlowPoint::new(-1.0 + 2.0 * u, sign * 0.58 * (u * PI * 1.9).sin())
            })
            .collect()
    };
    let mut pieces: Vec<(Vec<FlowPoint>, f64)> = vec![(strand(1.0), 1.0), (strand(-1.0), 1.0)];
    let rungs = 7usize;
    for r in 0..rungs {
        let u = 0.07 + 0.86 * r as f64 / (rungs - 1) as f64;
        let x = -1.0 + 2.0 * u;
        let y = 0.58 * (u * PI * 1.9).sin();
        pieces.push((vec![FlowPoint::new(x, y), FlowPoint::new(x, -y)], 0.45));
    }
    let weights: Vec<f64> = pieces
        .iter()
        .map(|(p, w)| w * (1e-9 + polyline_length(p, false)))
        .collect();
    let wsum: f64 = weights.iter().sum();
    let mut counts: Vec<usize> = weights.iter().map(|w| (n as f64 * w / wsum).floor() as usize).collect();
    let mut assigned: usize = counts.iter().sum();
    let mut order: Vec<usize> = (0..pieces.len()).collect();
    order.sort_by(|&a, &b| {
        let fa = n as f64 * weights[a] / wsum - counts[a] as f64;
        let fb = n as f64 * weights[b] / wsum - counts[b] as f64;
        fb.partial_cmp(&fa).unwrap_or(std::cmp::Ordering::Equal)
    });
    let mut k = 0;
    while assigned < n {
        counts[order[k % pieces.len()]] += 1;
        assigned += 1;
        k += 1;
    }
    let mut out = Vec::with_capacity(n);
    for (i, &c) in counts.iter().enumerate() {
        if c > 0 {
            out.extend(resample(&pieces[i].0, c, false));
        }
    }
    out
}

fn mandala(n: usize) -> Vec<FlowPoint> {
    let inner = if n >= 12 { (n as f64 * 0.3).round() as usize } else { 0 };
    let outer = n - inner;
    let mut out = Vec::with_capacity(n);
    for i in 0..inner {
        let a = 2.0 * PI * i as f64 / inner as f64 - PI / 2.0;
        out.push(FlowPoint::new(a.cos() * 0.27, a.sin() * 0.27));
    }
    let dense: Vec<FlowPoint> = (0..360)
        .map(|i| {
            let t = 2.0 * PI * i as f64 / 360.0;
            let r = 0.62 + 0.32 * (8.0 * t).cos() + 0.06 * (16.0 * t).cos();
            FlowPoint::new(t.cos() * r, t.sin() * r)
        })
        .collect();
    out.extend(resample(&dense, outer, true));
    out
}

fn random_artistic(n: usize) -> Vec<FlowPoint> {
    // Deterministic LCG seeded by n so preview and applied desktop always match identically.
    let mut seed: u64 = 90210 + n as u64;
    let mut next_f64 = || -> f64 {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((seed >> 11) as f64) / ((1u64 << 53) as f64)
    };
    let min_dist = (4.0 / n.max(1) as f64).sqrt() * 0.72;
    let mut pts: Vec<FlowPoint> = Vec::with_capacity(n);
    let mut guard = 0usize;
    while pts.len() < n && guard < n * 500 {
        guard += 1;
        let c = FlowPoint::new(next_f64() * 2.0 - 1.0, next_f64() * 2.0 - 1.0);
        if pts.iter().all(|p| p.distance_to(c) >= min_dist) {
            pts.push(c);
        }
    }
    while pts.len() < n {
        pts.push(FlowPoint::new(next_f64() * 2.0 - 1.0, next_f64() * 2.0 - 1.0));
    }
    pts
}

// -------------------------------------------------------------------------------------------------
// Layout Engine (maps normalized shapes -> real desktop pixel positions)
// -------------------------------------------------------------------------------------------------

pub fn compute_layout(
    icons: &[DesktopIcon],
    shape_id: &str,
    params: LayoutParams,
    work_area: FlowRect,
    cell_w_raw: f64,
    cell_h_raw: f64,
    locked: &HashSet<String>,
) -> Vec<IconPlacement> {
    let unlocked: Vec<&DesktopIcon> = icons.iter().filter(|i| !locked.contains(&i.key)).collect();
    if unlocked.is_empty() {
        return Vec::new();
    }
    let shape = find_shape(shape_id);
    let margin = params.margin.max(0.0);
    let cell_w = cell_w_raw.max(32.0) + params.extra_spacing.max(0.0);
    let cell_h = cell_h_raw.max(32.0) + params.extra_spacing.max(0.0);
    let mut left = work_area.left() + margin;
    let mut top = work_area.top() + margin;
    let mut right = work_area.right() - margin - cell_w;
    let mut bottom = work_area.bottom() - margin - cell_h;
    if right < left {
        let mid = (left + right) / 2.0;
        left = mid;
        right = mid;
    }
    if bottom < top {
        let mid = (top + bottom) / 2.0;
        top = mid;
        bottom = mid;
    }
    let domain = FlowRect::from_bounds(left, top, right, bottom);

    let mut pts: Vec<FlowPoint> = if shape_id == "grid" {
        layout_classic_grid(unlocked.len(), domain, cell_w, cell_h)
    } else if is_alignment(shape_id) {
        layout_alignment(shape_id, unlocked.len(), domain, cell_w, cell_h)
    } else {
        let template = generate_shape(shape_id, unlocked.len());
        let mut mapped = map_template(&template, shape.aspect, params, domain);
        if params.relax_overlaps && unlocked.len() > 1 && !is_path_sensitive(shape_id) {
            relax(&mut mapped, domain, cell_w * 0.75, cell_h * 0.75, 90);
        }
        mapped
    };

    for p in &mut pts {
        p.x = p.x.clamp(domain.left(), domain.right());
        p.y = p.y.clamp(domain.top(), domain.bottom());
    }

    unlocked
        .into_iter()
        .zip(pts)
        .map(|(icon, p)| IconPlacement {
            key: icon.key.clone(),
            name: icon.name.clone(),
            x: p.x.round() as i32,
            y: p.y.round() as i32,
        })
        .collect()
}

fn map_template(
    template: &[FlowPoint],
    aspect: ShapeAspect,
    params: LayoutParams,
    domain: FlowRect,
) -> Vec<FlowPoint> {
    let (min_x, min_y, max_x, max_y) = bounds(template);
    let bbox_cx = (min_x + max_x) / 2.0;
    let bbox_cy = (min_y + max_y) / 2.0;
    let hw = ((max_x - min_x) / 2.0).max(1e-9);
    let hh = ((max_y - min_y) / 2.0).max(1e-9);
    let has_w = max_x - min_x > 1e-7;
    let has_h = max_y - min_y > 1e-7;

    let wp = params.width_pct.clamp(10.0, 100.0) / 100.0;
    let hp = params.height_pct.clamp(10.0, 100.0) / 100.0;
    let shape_w = domain.width * wp;
    let shape_h = domain.height * hp;
    let (sx, sy) = match aspect {
        ShapeAspect::Fill => (if has_w { shape_w / (2.0 * hw) } else { 0.0 }, if has_h { shape_h / (2.0 * hh) } else { 0.0 }),
        ShapeAspect::Fit => {
            let sx_max = if has_w { shape_w / (2.0 * hw) } else { f64::INFINITY };
            let sy_max = if has_h { shape_h / (2.0 * hh) } else { f64::INFINITY };
            let s = sx_max.min(sy_max);
            let s = if s.is_finite() { s } else { 0.0 };
            (s, s)
        }
    };

    let fx = if params.flip_x { -1.0 } else { 1.0 };
    let fy = if params.flip_y { -1.0 } else { 1.0 };
    let offsets: Vec<FlowPoint> = template
        .iter()
        .map(|t| FlowPoint::new((t.x - bbox_cx) * sx * fx, (t.y - bbox_cy) * sy * fy).rotate(params.rotation_deg))
        .collect();
    let max_abs_x = offsets.iter().map(|o| o.x.abs()).fold(0.0_f64, f64::max);
    let max_abs_y = offsets.iter().map(|o| o.y.abs()).fold(0.0_f64, f64::max);
    let half_w = domain.width / 2.0;
    let half_h = domain.height / 2.0;
    let mut factor = 1.0_f64;
    if max_abs_x > half_w && max_abs_x > 1e-9 {
        factor = factor.min(half_w / max_abs_x);
    }
    if max_abs_y > half_h && max_abs_y > 1e-9 {
        factor = factor.min(half_h / max_abs_y);
    }

    let mut cx = domain.x + half_w + domain.width * params.offset_x_pct.clamp(-40.0, 40.0) / 100.0;
    let mut cy = domain.y + half_h + domain.height * params.offset_y_pct.clamp(-40.0, 40.0) / 100.0;
    let fit_hw = max_abs_x * factor;
    let fit_hh = max_abs_y * factor;
    if domain.right() - fit_hw >= domain.left() + fit_hw {
        cx = cx.clamp(domain.left() + fit_hw, domain.right() - fit_hw);
    } else {
        cx = domain.x + half_w;
    }
    if domain.bottom() - fit_hh >= domain.top() + fit_hh {
        cy = cy.clamp(domain.top() + fit_hh, domain.bottom() - fit_hh);
    } else {
        cy = domain.y + half_h;
    }

    offsets
        .into_iter()
        .map(|o| FlowPoint::new(cx + o.x * factor, cy + o.y * factor))
        .collect()
}

fn layout_classic_grid(n: usize, domain: FlowRect, cell_w: f64, cell_h: f64) -> Vec<FlowPoint> {
    let per_col = ((domain.height / cell_h).floor() as usize + 1).max(1);
    (0..n)
        .map(|i| {
            let col = i / per_col;
            let row = i % per_col;
            FlowPoint::new(
                (domain.left() + col as f64 * cell_w).clamp(domain.left(), domain.right()),
                (domain.top() + row as f64 * cell_h).clamp(domain.top(), domain.bottom()),
            )
        })
        .collect()
}

fn layout_alignment(shape_id: &str, n: usize, domain: FlowRect, cell_w: f64, cell_h: f64) -> Vec<FlowPoint> {
    let mut out = Vec::with_capacity(n);
    let horizontal = matches!(shape_id, "align-horizontal" | "align-top" | "align-bottom");
    if horizontal {
        let per_row = ((domain.width / cell_w).floor() as usize + 1).max(1);
        let rows = (n as f64 / per_row as f64).ceil().max(1.0) as usize;
        let base = n / rows;
        let extra = n % rows;
        for r in 0..rows {
            let c = base + usize::from(r < extra);
            let y = match shape_id {
                "align-top" => domain.top() + r as f64 * cell_h,
                "align-bottom" => domain.bottom() - r as f64 * cell_h,
                _ => domain.y + domain.height / 2.0 + (r as f64 - (rows - 1) as f64 / 2.0) * cell_h,
            }
            .clamp(domain.top(), domain.bottom());
            for j in 0..c {
                let x = if c == 1 {
                    domain.x + domain.width / 2.0
                } else {
                    domain.left() + domain.width * j as f64 / (c - 1) as f64
                };
                out.push(FlowPoint::new(x, y));
            }
        }
    } else {
        let per_col = ((domain.height / cell_h).floor() as usize + 1).max(1);
        let cols = (n as f64 / per_col as f64).ceil().max(1.0) as usize;
        let base = n / cols;
        let extra = n % cols;
        for col in 0..cols {
            let c = base + usize::from(col < extra);
            let x = match shape_id {
                "align-left" => domain.left() + col as f64 * cell_w,
                "align-right" => domain.right() - col as f64 * cell_w,
                _ => domain.x + domain.width / 2.0 + (col as f64 - (cols - 1) as f64 / 2.0) * cell_w,
            }
            .clamp(domain.left(), domain.right());
            for j in 0..c {
                let y = if c == 1 {
                    domain.y + domain.height / 2.0
                } else {
                    domain.top() + domain.height * j as f64 / (c - 1) as f64
                };
                out.push(FlowPoint::new(x, y));
            }
        }
    }
    out
}

fn relax(pts: &mut [FlowPoint], domain: FlowRect, min_dx: f64, min_dy: f64, iterations: usize) {
    let n = pts.len();
    let anchors = pts.to_vec();
    let max_drift = min_dx.min(min_dy) * 0.65;
    for _ in 0..iterations {
        let mut moved = false;
        for i in 0..n {
            for j in (i + 1)..n {
                let dx = pts[j].x - pts[i].x;
                let dy = pts[j].y - pts[i].y;
                let ox = min_dx - dx.abs();
                let oy = min_dy - dy.abs();
                if ox <= 0.0 || oy <= 0.0 {
                    continue;
                }
                moved = true;
                if ox < oy {
                    let sign = if dx.abs() < 1e-6 || dx >= 0.0 { 1.0 } else { -1.0 };
                    let push = ox * 0.52 * sign;
                    pts[i].x = (pts[i].x - push).clamp(domain.left(), domain.right());
                    pts[j].x = (pts[j].x + push).clamp(domain.left(), domain.right());
                } else {
                    let sign = if dy.abs() < 1e-6 || dy >= 0.0 { 1.0 } else { -1.0 };
                    let push = oy * 0.52 * sign;
                    pts[i].y = (pts[i].y - push).clamp(domain.top(), domain.bottom());
                    pts[j].y = (pts[j].y + push).clamp(domain.top(), domain.bottom());
                }
            }
        }
        for i in 0..n {
            let cur = pts[i];
            let anc = anchors[i];
            let mut rx = cur.x + (anc.x - cur.x) * 0.08;
            let mut ry = cur.y + (anc.y - cur.y) * 0.08;
            if (rx - cur.x).abs() > 0.01 || (ry - cur.y).abs() > 0.01 {
                moved = true;
            }
            let drift_x = rx - anc.x;
            let drift_y = ry - anc.y;
            let drift = (drift_x * drift_x + drift_y * drift_y).sqrt();
            if drift > max_drift {
                let sc = max_drift / drift;
                rx = anc.x + drift_x * sc;
                ry = anc.y + drift_y * sc;
            }
            pts[i] = FlowPoint::new(
                rx.clamp(domain.left(), domain.right()),
                ry.clamp(domain.top(), domain.bottom()),
            );
        }
        if !moved {
            break;
        }
    }
}

// -------------------------------------------------------------------------------------------------
// Documented Windows Shell COM Session
// -------------------------------------------------------------------------------------------------

struct ComGuard(bool);
impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

fn init_com() -> ComGuard {
    let ok = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok() };
    ComGuard(ok)
}

struct DesktopSession {
    folder_view: IFolderView,
    folder_view2: Option<IFolderView2>,
    folder: IShellFolder,
    pidls: Vec<*mut ITEMIDLIST>,
    by_key: HashMap<String, *mut ITEMIDLIST>,
    icons: Vec<DesktopIcon>,
}

impl Drop for DesktopSession {
    fn drop(&mut self) {
        for p in self.pidls.drain(..) {
            unsafe { CoTaskMemFree(Some(p.cast())) };
        }
    }
}

impl DesktopSession {
    fn open() -> anyhow::Result<Self> {
        unsafe {
            let sw: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_ALL)?;
            let mut loc = VARIANT::from(0i32); // CSIDL_DESKTOP
            let root = VARIANT::default();
            let mut hwnd = 0i32;
            let disp = sw.FindWindowSW(
                &mut loc,
                &root,
                SWC_DESKTOP,
                &mut hwnd,
                SWFO_NEEDDISPATCH,
            )?;
            let sp: IServiceProvider = disp.cast()?;
            let browser: IShellBrowser = sp.QueryService(&SID_STopLevelBrowser)?;
            let shell_view = browser.QueryActiveShellView()?;
            let folder_view: IFolderView = shell_view.cast()?;
            let folder_view2: Option<IFolderView2> = shell_view.cast().ok();
            let folder: IShellFolder = folder_view.GetFolder()?;

            let mut session = Self {
                folder_view,
                folder_view2,
                folder,
                pidls: Vec::new(),
                by_key: HashMap::new(),
                icons: Vec::new(),
            };
            session.enumerate()?;
            Ok(session)
        }
    }

    fn enumerate(&mut self) -> anyhow::Result<()> {
        unsafe {
            let enumerator: IEnumIDList = self.folder_view.Items(SVGIO_ALLVIEW)?;
            let mut seen: HashMap<String, usize> = HashMap::new();
            loop {
                let mut pidl: *mut ITEMIDLIST = std::ptr::null_mut();
                let mut fetched = 0u32;
                let hr = enumerator.Next(std::slice::from_mut(&mut pidl), Some(&mut fetched));
                if hr.is_err() || fetched == 0 || pidl.is_null() {
                    break;
                }
                let name = self.display_name(pidl);
                let occ = seen.entry(name.clone()).or_insert(0);
                let key = if *occ == 0 { name.clone() } else { format!("{name}#{}", *occ) };
                *occ += 1;

                if let Ok(pt) = self.folder_view.GetItemPosition(pidl as *const ITEMIDLIST) {
                    self.pidls.push(pidl);
                    self.by_key.insert(key.clone(), pidl);
                    self.icons.push(DesktopIcon { key, name, x: pt.x, y: pt.y });
                } else {
                    CoTaskMemFree(Some(pidl.cast()));
                }
            }
            Ok(())
        }
    }

    unsafe fn display_name(&self, pidl: *const ITEMIDLIST) -> String {
        let mut sr = STRRET::default();
        if unsafe { self.folder.GetDisplayNameOf(pidl, SHGDN_NORMAL, &mut sr) }.is_err() {
            return String::new();
        }
        unsafe {
            match sr.uType {
                t if t == STRRET_WSTR.0 as u32 => {
                    let ptr = sr.Anonymous.pOleStr;
                    let s = ptr.to_string().unwrap_or_default();
                    CoTaskMemFree(Some(ptr.0.cast()));
                    s
                }
                t if t == STRRET_OFFSET.0 as u32 => {
                    let base = (pidl as *const u8).add(sr.Anonymous.uOffset as usize);
                    std::ffi::CStr::from_ptr(base.cast()).to_string_lossy().into_owned()
                }
                t if t == STRRET_CSTR.0 as u32 => {
                    std::ffi::CStr::from_ptr(sr.Anonymous.cStr.as_ptr().cast())
                        .to_string_lossy()
                        .into_owned()
                }
                _ => String::new(),
            }
        }
    }

    fn prepare_writable(&self) {
        if let Some(fv2) = &self.folder_view2 {
            unsafe {
                if let Ok(flags) = fv2.GetCurrentFolderFlags() {
                    let mask = (FWF_AUTOARRANGE.0 | FWF_SNAPTOGRID.0) as u32;
                    if (flags & mask) != 0 {
                        let _ = fv2.SetCurrentFolderFlags(mask, 0);
                    }
                }
            }
        }
    }

    fn apply(&mut self, placements: &[IconPlacement]) -> anyhow::Result<()> {
        if placements.is_empty() {
            return Ok(());
        }
        self.prepare_writable();
        let valid: Vec<(*const ITEMIDLIST, POINT)> = placements
            .iter()
            .filter_map(|p| {
                let &pidl = self.by_key.get(&p.key)?;
                Some((pidl as *const ITEMIDLIST, POINT { x: p.x, y: p.y }))
            })
            .collect();
        if valid.is_empty() {
            return Ok(());
        }
        for chunk in valid.chunks(128) {
            let pidls: Vec<*const ITEMIDLIST> = chunk.iter().map(|(p, _)| *p).collect();
            let pts: Vec<POINT> = chunk.iter().map(|(_, pt)| *pt).collect();
            unsafe {
                self.folder_view.SelectAndPositionItems(
                    pidls.len() as u32,
                    pidls.as_ptr(),
                    Some(pts.as_ptr()),
                    SVSI_POSITIONITEM.0 as u32,
                )?;
            }
        }
        Ok(())
    }

    fn spacing(&self) -> (f64, f64) {
        let mut pt = POINT::default();
        if unsafe { self.folder_view.GetSpacing(&mut pt) }.is_ok() && pt.x > 0 && pt.y > 0 {
            (pt.x as f64, pt.y as f64)
        } else {
            (95.0, 102.0)
        }
    }

    fn icon_size(&self) -> i32 {
        if let Some(fv2) = &self.folder_view2 {
            let mut mode = FVM_ICON;
            let mut size = 48i32;
            if unsafe { fv2.GetViewModeAndIconSize(&mut mode, &mut size) }.is_ok() && size > 0 {
                return size;
            }
        }
        48
    }

    fn icons_visible(&self) -> bool {
        if let Some(fv2) = &self.folder_view2 {
            if let Ok(flags) = unsafe { fv2.GetCurrentFolderFlags() } {
                return (flags & FWF_NOICONS.0 as u32) == 0;
            }
        }
        true
    }
}

fn primary_work_area() -> FlowRect {
    let mut rc = RECT::default();
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some((&mut rc as *mut RECT).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .is_ok()
    };
    if ok && rc.right > rc.left && rc.bottom > rc.top {
        // Reserve a small bottom margin so icons never sit directly behind Barq Files' floating Dock.
        let bottom = (rc.bottom - 72).max(rc.top + 200);
        FlowRect::from_bounds(rc.left as f64, rc.top as f64, rc.right as f64, bottom as f64)
    } else {
        FlowRect::from_bounds(0.0, 0.0, 1920.0, 1000.0)
    }
}

// -------------------------------------------------------------------------------------------------
// Public Desktop Operations (Blocking — run off UI thread)
// -------------------------------------------------------------------------------------------------

pub fn snapshot_desktop() -> anyhow::Result<DesktopSnapshot> {
    let _com = init_com();
    let session = DesktopSession::open()?;
    let (cell_w, cell_h) = session.spacing();
    Ok(DesktopSnapshot {
        icons: session.icons.clone(),
        work_area: primary_work_area(),
        cell_w,
        cell_h,
        icon_size: session.icon_size(),
        icons_visible: session.icons_visible(),
    })
}

pub fn apply_placements(placements: &[IconPlacement]) -> anyhow::Result<()> {
    let _com = init_com();
    let mut session = DesktopSession::open()?;
    let res = session.apply(placements);
    if res.is_ok() {
        notify_layout_changed();
    }
    res
}

pub fn set_icon_size(size: i32) -> anyhow::Result<()> {
    let _com = init_com();
    let session = DesktopSession::open()?;
    let Some(fv2) = &session.folder_view2 else {
        anyhow::bail!("IFolderView2 unavailable");
    };
    let clamped = size.clamp(16, 256);
    unsafe {
        let mut mode = FVM_ICON;
        let mut cur = 0i32;
        let _ = fv2.GetViewModeAndIconSize(&mut mode, &mut cur);
        if mode.0 <= 0 {
            mode = FVM_ICON;
        }
        fv2.SetViewModeAndIconSize(mode, clamped)?;
    }
    Ok(())
}

pub fn set_icons_visible(visible: bool) -> anyhow::Result<()> {
    let _com = init_com();
    let session = DesktopSession::open()?;
    let Some(fv2) = &session.folder_view2 else {
        anyhow::bail!("IFolderView2 unavailable");
    };
    let mask = FWF_NOICONS.0 as u32;
    let val = if visible { 0 } else { mask };
    unsafe { fv2.SetCurrentFolderFlags(mask, val)? };
    Ok(())
}

// -------------------------------------------------------------------------------------------------
// Animation Engine (with Emergency Stop)
// -------------------------------------------------------------------------------------------------

static ANIM_GEN: AtomicU64 = AtomicU64::new(0);
static ANIM_STOP: AtomicBool = AtomicBool::new(false);
static ANIM_RUNNING: AtomicBool = AtomicBool::new(false);

pub fn is_animating() -> bool {
    ANIM_RUNNING.load(Ordering::Relaxed)
}

pub fn stop_animation() {
    ANIM_GEN.fetch_add(1, Ordering::SeqCst);
    ANIM_STOP.store(true, Ordering::SeqCst);
}

fn smooth(u: f64) -> f64 {
    u * u * (3.0 - 2.0 * u)
}

pub fn evaluate_anim(
    effect: AnimEffect,
    s: FlowPoint,
    t: FlowPoint,
    u: f64,
    index: usize,
    count: usize,
    intensity: f64,
    dir_sign: f64,
    start_center: FlowPoint,
    target_center: FlowPoint,
    rnd: FlowPoint,
    speed: f64,
) -> FlowPoint {
    let e = smooth(u);
    let dx = t.x - s.x;
    let dy = t.y - s.y;
    let base = FlowPoint::new(s.x + dx * e, s.y + dy * e);
    let rem = 1.0 - u;
    match effect {
        AnimEffect::Bounce => {
            let c1 = 1.70158 * (1.0 + intensity / 48.0).min(2.2);
            let x = u - 1.0;
            let back = 1.0 + (c1 + 1.0) * x * x * x + c1 * x * x;
            FlowPoint::new(s.x + dx * back, s.y + dy * back)
        }
        AnimEffect::Pulse => {
            let cycles = 3.0 * speed.max(0.5);
            let r = 1.0 + (u * PI * 2.0 * cycles).sin() * (0.12 * (intensity / 24.0).min(2.5)) * rem;
            FlowPoint::new(t.x + (base.x - t.x) * r, t.y + (base.y - t.y) * r)
        }
        AnimEffect::Shake => {
            let dist = (dx * dx + dy * dy).sqrt();
            let amp = intensity * rem * (dist / 80.0).min(1.0);
            FlowPoint::new(base.x + (u * PI * 22.0).sin() * amp, base.y)
        }
        AnimEffect::Float => {
            let amp = intensity * 0.6 * rem;
            let ph = u * PI * 4.0 + index as f64 * 0.4;
            FlowPoint::new(base.x + ph.sin() * amp * 0.35, base.y + ph.cos() * amp)
        }
        AnimEffect::Orbit => {
            let ang = dir_sign * 360.0 * e;
            let rel = FlowPoint::new(base.x - target_center.x, base.y - target_center.y).rotate(ang);
            FlowPoint::new(target_center.x + rel.x, target_center.y + rel.y)
        }
        AnimEffect::Wave => {
            let amp = intensity * rem * 0.8;
            let ph = u * PI * 2.0 + index as f64 * 0.55;
            FlowPoint::new(base.x + ph.cos() * amp * 0.4, base.y + (u * PI * 4.0 + index as f64 * 0.55).sin() * amp)
        }
        AnimEffect::Random => {
            let env = (PI * u).sin();
            FlowPoint::new(base.x + rnd.x * intensity * env, base.y + rnd.y * intensity * env)
        }
        AnimEffect::Sequential => {
            let start_at = if count <= 1 { 0.0 } else { 0.55 * index as f64 / (count - 1) as f64 };
            let local = ((u - start_at) / (1.0 - start_at).max(0.01)).clamp(0.0, 1.0);
            let le = smooth(local);
            FlowPoint::new(s.x + dx * le, s.y + dy * le)
        }
        AnimEffect::Clock => {
            let rs = FlowPoint::new(s.x - start_center.x, s.y - start_center.y);
            let rt = FlowPoint::new(t.x - target_center.x, t.y - target_center.y);
            let a0 = rs.y.atan2(rs.x);
            let a1 = rt.y.atan2(rt.x);
            let mut delta = a1 - a0;
            while delta > PI {
                delta -= 2.0 * PI;
            }
            while delta <= -PI {
                delta += 2.0 * PI;
            }
            let sweep = if dir_sign > 0.0 {
                if delta < 0.0 { delta + 2.0 * PI } else { delta }
            } else if delta > 0.0 {
                delta - 2.0 * PI
            } else {
                delta
            };
            let ang = a0 + sweep * e;
            let r = rs.length() + (rt.length() - rs.length()) * e;
            FlowPoint::new(target_center.x + ang.cos() * r, target_center.y + ang.sin() * r)
        }
    }
}

/// Spawns a background thread to smoothly animate desktop icons into `targets`.
/// Always lands cleanly on `targets` on completion or emergency stop.
pub fn spawn_animation(targets: Vec<IconPlacement>, cfg: AnimConfig) {
    if targets.is_empty() {
        return;
    }
    let my_gen = ANIM_GEN.fetch_add(1, Ordering::SeqCst) + 1;
    ANIM_STOP.store(false, Ordering::SeqCst);

    std::thread::spawn(move || {
        ANIM_RUNNING.store(true, Ordering::SeqCst);
        let _com = init_com();
        let Ok(mut session) = DesktopSession::open() else {
            ANIM_RUNNING.store(false, Ordering::SeqCst);
            return;
        };

        let start_map: HashMap<String, FlowPoint> =
            session.icons.iter().map(|i| (i.key.clone(), FlowPoint::new(i.x as f64, i.y as f64))).collect();
        let valid: Vec<IconPlacement> = targets.into_iter().filter(|t| start_map.contains_key(&t.key)).collect();
        if valid.is_empty() {
            ANIM_RUNNING.store(false, Ordering::SeqCst);
            return;
        }

        let n = valid.len();
        let mut starts: Vec<FlowPoint> = valid.iter().map(|t| start_map[&t.key]).collect();
        let tpts: Vec<FlowPoint> = valid.iter().map(|t| FlowPoint::new(t.x as f64, t.y as f64)).collect();

        // If icons are already at the target shape, give a gentle radial entrance so the animation is visible.
        if starts.iter().zip(&tpts).all(|(a, b)| a.distance_to(*b) <= 2.0) {
            let wa = primary_work_area();
            for i in 0..n {
                let ang = 2.0 * PI * i as f64 / n as f64;
                starts[i] = FlowPoint::new(
                    (tpts[i].x + ang.cos() * 80.0).clamp(wa.left(), wa.right()),
                    (tpts[i].y + ang.sin() * 80.0).clamp(wa.top(), wa.bottom()),
                );
            }
        }

        let avg = |pts: &[FlowPoint]| {
            let (sx, sy) = pts.iter().fold((0.0, 0.0), |(ax, ay), p| (ax + p.x, ay + p.y));
            FlowPoint::new(sx / pts.len().max(1) as f64, sy / pts.len().max(1) as f64)
        };
        let start_center = avg(&starts);
        let target_center = avg(&tpts);

        let mut seed: u64 = 1234 + (n as u64) * 17;
        let rnds: Vec<FlowPoint> = (0..n)
            .map(|_| {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
                let rx = ((seed >> 11) as f64 / (1u64 << 53) as f64) * 2.0 - 1.0;
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
                let ry = ((seed >> 11) as f64 / (1u64 << 53) as f64) * 2.0 - 1.0;
                FlowPoint::new(rx, ry)
            })
            .collect();

        let fps = if cfg.loop_mode && n >= 40 {
            3
        } else if n >= 40 {
            6
        } else if n >= 20 {
            10
        } else {
            18
        };
        let frame_ms = 1000.0 / fps as f64;
        let move_ms = (cfg.duration_ms.clamp(250, 15_000) as f64 / cfg.speed.clamp(0.25, 4.0)).min(15_000.0);
        let dir_sign = if cfg.clockwise { 1.0 } else { -1.0 };

        let t0 = Instant::now();
        let mut frame_buf: Vec<IconPlacement> = valid.clone();
        loop {
            if ANIM_STOP.load(Ordering::SeqCst) || ANIM_GEN.load(Ordering::SeqCst) != my_gen {
                break;
            }
            let elapsed = t0.elapsed().as_secs_f64() * 1000.0;
            let u = (elapsed / move_ms).clamp(0.0, 1.0);
            if u < 1.0 {
                for i in 0..n {
                    let item_u = if cfg.stagger {
                        ((u - i as f64 / n.max(1) as f64 * 0.55) / 0.55).clamp(0.0, 1.0)
                    } else {
                        u
                    };
                    let p = evaluate_anim(
                        cfg.effect,
                        starts[i],
                        tpts[i],
                        item_u,
                        i,
                        n,
                        cfg.intensity.clamp(0.0, 120.0),
                        dir_sign,
                        start_center,
                        target_center,
                        rnds[i],
                        cfg.speed,
                    );
                    frame_buf[i].x = p.x.round() as i32;
                    frame_buf[i].y = p.y.round() as i32;
                }
            } else if cfg.loop_mode {
                let phase = (elapsed - move_ms) / 1000.0 * cfg.speed.max(0.25);
                let radius = (cfg.intensity * 1.4).clamp(18.0, 52.0);
                for i in 0..n {
                    let ang = phase * 2.0 * PI + i as f64 * 2.0 * PI / n as f64;
                    frame_buf[i].x = (tpts[i].x + ang.cos() * radius * dir_sign).round() as i32;
                    frame_buf[i].y = (tpts[i].y + ang.sin() * radius).round() as i32;
                }
            } else {
                break;
            }
            let _ = session.apply(&frame_buf);
            std::thread::sleep(Duration::from_millis(frame_ms as u64));
        }

        // Always land icons accurately on their final targets.
        let _ = session.apply(&valid);
        notify_layout_changed();
        if ANIM_GEN.load(Ordering::SeqCst) == my_gen {
            ANIM_RUNNING.store(false, Ordering::SeqCst);
        }
    });
}

// -------------------------------------------------------------------------------------------------
// Dance Icon Engine (Desktop Icon Toy style Hover Dance)
// -------------------------------------------------------------------------------------------------

static DANCE_ACTIVE: AtomicBool = AtomicBool::new(false);
static DANCE_GEN: AtomicU64 = AtomicU64::new(0);
static DANCE_STYLE: AtomicU8 = AtomicU8::new(0);
static DANCE_INTENSITY: AtomicU8 = AtomicU8::new(4); // pixels (1..=20), default gentle 4px
static DANCE_SPEED: AtomicU8 = AtomicU8::new(3); // 1=very slow .. 5=ultra fast
static DANCE_RELOAD: AtomicBool = AtomicBool::new(false);

pub fn is_dancing() -> bool {
    DANCE_ACTIVE.load(Ordering::Relaxed)
}

pub fn dance_style() -> DanceStyle {
    DanceStyle::from_u8(DANCE_STYLE.load(Ordering::Relaxed))
}

pub fn set_dance_style(style: DanceStyle) {
    DANCE_STYLE.store(style as u8, Ordering::Relaxed);
}

pub fn dance_intensity() -> u8 {
    DANCE_INTENSITY.load(Ordering::Relaxed)
}

pub fn set_dance_intensity(px: u8) {
    DANCE_INTENSITY.store(px.clamp(1, 20), Ordering::Relaxed);
}

pub fn dance_speed() -> u8 {
    DANCE_SPEED.load(Ordering::Relaxed)
}

pub fn set_dance_speed(level: u8) {
    DANCE_SPEED.store(level.clamp(1, 5), Ordering::Relaxed);
}

/// Signals the running Dance Icon thread to re-read icon home positions (e.g. after applying a shape).
pub fn notify_layout_changed() {
    DANCE_RELOAD.store(true, Ordering::SeqCst);
}

pub fn dance_offset(style: DanceStyle, step: u64, amp: i32, speed_level: u8) -> (i32, i32) {
    let a = amp.clamp(1, 20) as f64;
    let rate = match speed_level.clamp(1, 5) {
        1 => 0.14,
        2 => 0.24,
        3 => 0.36,
        4 => 0.54,
        _ => 0.78,
    };
    let t = (step as f64) * rate;
    match style {
        DanceStyle::Wiggle => {
            // Classic Desktop Icon Toy playful sway + gentle hop
            let dx = (t * 2.1).sin() * a;
            let dy = -((t * 4.2).sin().abs() * a * 0.55);
            (dx.round() as i32, dy.round() as i32)
        }
        DanceStyle::Hop => {
            let dy = -((t * 2.8).sin().abs() * a * 1.15);
            (0, dy.round() as i32)
        }
        DanceStyle::Orbit => {
            let r = a * 0.85;
            ((t * 1.8).cos().mul_add(r, 0.0).round() as i32, (t * 1.8).sin().mul_add(r, 0.0).round() as i32)
        }
        DanceStyle::Jiggle => {
            const PATTERN: [(f64, f64); 6] = [
                (-1.0, -0.3),
                (1.0, 0.2),
                (-0.8, 0.5),
                (0.9, -0.4),
                (-0.5, -0.2),
                (0.5, 0.3),
            ];
            let (px, py) = PATTERN[(step as usize) % PATTERN.len()];
            ((px * a).round() as i32, (py * a).round() as i32)
        }
    }
}

fn is_cursor_over_desktop(pt: POINT) -> bool {
    unsafe {
        let hwnd = WindowFromPoint(pt);
        if hwnd.0.is_null() {
            return false;
        }
        let mut buf = [0u16; 64];
        let len = GetClassNameW(hwnd, &mut buf) as usize;
        if len == 0 {
            return false;
        }
        let cls = String::from_utf16_lossy(&buf[..len]);
        matches!(cls.as_str(), "SysListView32" | "SHELLDLL_DefView" | "Progman" | "WorkerW")
    }
}

fn mouse_buttons_pressed() -> bool {
    unsafe {
        (GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000) != 0
            || (GetAsyncKeyState(VK_RBUTTON.0 as i32) as u16 & 0x8000) != 0
    }
}

pub fn stop_dance() {
    DANCE_GEN.fetch_add(1, Ordering::SeqCst);
    DANCE_ACTIVE.store(false, Ordering::SeqCst);
}

const LVM_GETITEMCOUNT: u32 = 0x1004;
const LVM_GETITEMPOSITION: u32 = 0x1010;
const LVM_SETITEMPOSITION32: u32 = 0x1031;

fn find_desktop_listview() -> Option<HWND> {
    unsafe {
        if let Ok(progman) = FindWindowW(w!("Progman"), None) {
            if let Ok(def) = FindWindowExW(Some(progman), None, w!("SHELLDLL_DefView"), None) {
                if let Ok(lv) = FindWindowExW(Some(def), None, w!("SysListView32"), None) {
                    return Some(lv);
                }
            }
        }
        let mut worker: Option<HWND> = None;
        loop {
            match FindWindowExW(None, worker, w!("WorkerW"), None) {
                Ok(w_hwnd) if !w_hwnd.0.is_null() => {
                    if let Ok(def) = FindWindowExW(Some(w_hwnd), None, w!("SHELLDLL_DefView"), None) {
                        if let Ok(lv) = FindWindowExW(Some(def), None, w!("SysListView32"), None) {
                            return Some(lv);
                        }
                    }
                    worker = Some(w_hwnd);
                }
                _ => break,
            }
        }
        None
    }
}

struct RemotePointBuf {
    proc: windows::Win32::Foundation::HANDLE,
    mem: *mut std::ffi::c_void,
}

impl RemotePointBuf {
    fn new(lv: HWND) -> Option<Self> {
        unsafe {
            let mut pid = 0u32;
            GetWindowThreadProcessId(lv, Some(&mut pid));
            if pid == 0 {
                return None;
            }
            let proc = OpenProcess(
                PROCESS_VM_OPERATION | PROCESS_VM_READ | PROCESS_VM_WRITE,
                false,
                pid,
            )
            .ok()?;
            let mem = VirtualAllocEx(
                proc,
                None,
                std::mem::size_of::<POINT>(),
                MEM_COMMIT | MEM_RESERVE,
                PAGE_READWRITE,
            );
            if mem.is_null() {
                let _ = CloseHandle(proc);
                return None;
            }
            Some(Self { proc, mem })
        }
    }

    fn read_positions(&self, lv: HWND) -> Vec<(usize, POINT)> {
        unsafe {
            let count = SendMessageW(lv, LVM_GETITEMCOUNT, Some(WPARAM(0)), Some(LPARAM(0))).0 as usize;
            let mut out = Vec::with_capacity(count);
            for i in 0..count {
                let ok = SendMessageW(
                    lv,
                    LVM_GETITEMPOSITION,
                    Some(WPARAM(i)),
                    Some(LPARAM(self.mem as isize)),
                )
                .0 != 0;
                if ok {
                    let mut pt = POINT::default();
                    let mut read = 0usize;
                    if ReadProcessMemory(
                        self.proc,
                        self.mem,
                        (&mut pt as *mut POINT).cast(),
                        std::mem::size_of::<POINT>(),
                        Some(&mut read),
                    )
                    .is_ok()
                        && read == std::mem::size_of::<POINT>()
                    {
                        out.push((i, pt));
                    }
                }
            }
            out
        }
    }

    fn set_pos(&self, lv: HWND, index: usize, x: i32, y: i32) {
        unsafe {
            let pt = POINT { x, y };
            let mut written = 0usize;
            if WriteProcessMemory(
                self.proc,
                self.mem,
                (&pt as *const POINT).cast(),
                std::mem::size_of::<POINT>(),
                Some(&mut written),
            )
            .is_ok()
            {
                let _ = SendMessageW(
                    lv,
                    LVM_SETITEMPOSITION32,
                    Some(WPARAM(index)),
                    Some(LPARAM(self.mem as isize)),
                );
            }
        }
    }
}

impl Drop for RemotePointBuf {
    fn drop(&mut self) {
        unsafe {
            if !self.mem.is_null() {
                let _ = VirtualFreeEx(self.proc, self.mem, 0, MEM_RELEASE);
            }
            let _ = CloseHandle(self.proc);
        }
    }
}

/// Starts the ultra-smooth, zero-lag Hover Dance loop directly on the desktop's `SysListView32`
/// (`LVM_SETITEMPOSITION32`), just like Desktop Icon Toy.
pub fn start_dance() {
    let my_gen = DANCE_GEN.fetch_add(1, Ordering::SeqCst) + 1;
    DANCE_ACTIVE.store(true, Ordering::SeqCst);
    DANCE_RELOAD.store(false, Ordering::SeqCst);

    std::thread::spawn(move || {
        // Clear auto-arrange / snap-to-grid once via COM so free-form dance offsets are honored.
        {
            let _com = init_com();
            if let Ok(session) = DesktopSession::open() {
                session.prepare_writable();
            }
        }

        let Some(lv) = find_desktop_listview() else {
            if DANCE_GEN.load(Ordering::SeqCst) == my_gen {
                DANCE_ACTIVE.store(false, Ordering::SeqCst);
            }
            return;
        };
        let Some(remote) = RemotePointBuf::new(lv) else {
            if DANCE_GEN.load(Ordering::SeqCst) == my_gen {
                DANCE_ACTIVE.store(false, Ordering::SeqCst);
            }
            return;
        };

        let mut homes = remote.read_positions(lv);
        let mut active: Option<(usize, POINT)> = None;
        let mut step: u64 = 0;

        let restore_active = |active: &mut Option<(usize, POINT)>| {
            if let Some((idx, home)) = active.take() {
                remote.set_pos(lv, idx, home.x, home.y);
            }
        };

        while DANCE_ACTIVE.load(Ordering::SeqCst) && DANCE_GEN.load(Ordering::SeqCst) == my_gen {
            if is_animating() {
                active = None;
                std::thread::sleep(Duration::from_millis(120));
                continue;
            }

            if DANCE_RELOAD.swap(false, Ordering::SeqCst) {
                active = None;
                homes = remote.read_positions(lv);
            }

            // Never interfere with dragging, clicking, or right-click menus.
            if mouse_buttons_pressed() {
                restore_active(&mut active);
                std::thread::sleep(Duration::from_millis(80));
                continue;
            }

            let mut screen_pt = POINT::default();
            let got = unsafe { GetCursorPos(&mut screen_pt).is_ok() };
            if !got || !is_cursor_over_desktop(screen_pt) {
                restore_active(&mut active);
                std::thread::sleep(Duration::from_millis(90));
                continue;
            }

            // Convert screen cursor to exact SysListView32 client coordinates (DPI-accurate!).
            let mut client_pt = screen_pt;
            unsafe {
                let _ = ScreenToClient(lv, &mut client_pt);
            }

            let mut best: Option<(usize, POINT, f64)> = None;
            for &(idx, home) in &homes {
                let cx = (home.x + 36) as f64;
                let cy = (home.y + 32) as f64;
                let dist = ((client_pt.x as f64 - cx).powi(2) + (client_pt.y as f64 - cy).powi(2)).sqrt();
                if dist <= 52.0 && best.map_or(true, |(_, _, bd)| dist < bd) {
                    best = Some((idx, home, dist));
                }
            }

            match best {
                Some((idx, home, _)) => {
                    if active.map(|(a, _)| a) != Some(idx) {
                        restore_active(&mut active);
                        active = Some((idx, home));
                        step = 0;
                    }
                    let style = dance_style();
                    let amp = dance_intensity() as i32;
                    let spd = dance_speed();
                    let (dx, dy) = dance_offset(style, step, amp, spd);
                    step = step.wrapping_add(1);
                    remote.set_pos(lv, idx, home.x + dx, home.y + dy);
                    let delay = match spd {
                        1 => 56,
                        2 => 44,
                        3 => 34,
                        4 => 26,
                        _ => 20,
                    };
                    std::thread::sleep(Duration::from_millis(delay));
                }
                None => {
                    restore_active(&mut active);
                    std::thread::sleep(Duration::from_millis(55));
                }
            }
        }

        restore_active(&mut active);
        if DANCE_GEN.load(Ordering::SeqCst) == my_gen {
            DANCE_ACTIVE.store(false, Ordering::SeqCst);
        }
    });
}

// -------------------------------------------------------------------------------------------------
// Built-in Barq Desktop Gadgets Telemetry & Window Helpers (100% Native — Zero External Apps!)
// -------------------------------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct DriveMetric {
    pub label: String,
    pub used_gb: f64,
    pub total_gb: f64,
    pub used_pct: u8,
}

#[derive(Debug, Clone)]
pub struct SystemMetrics {
    pub cpu_pct: u8,
    pub ram_pct: u8,
    pub ram_used_gb: f64,
    pub ram_total_gb: f64,
    pub battery_present: bool,
    pub battery_pct: u8,
    pub battery_charging: bool,
    pub volume_pct: u8,
    pub volume_muted: bool,
    pub net_down_bps: u64,
    pub net_up_bps: u64,
    pub drives: Vec<DriveMetric>,
}

static LAST_CPU: std::sync::LazyLock<std::sync::Mutex<Option<(u64, u64)>>> =
    std::sync::LazyLock::new(Default::default);
static LAST_NET: std::sync::LazyLock<std::sync::Mutex<Option<(Instant, u64, u64)>>> =
    std::sync::LazyLock::new(Default::default);

fn read_network_bps() -> (u64, u64) {
    let mut table_ptr: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
    if unsafe { GetIfTable2(&mut table_ptr) }.is_err() || table_ptr.is_null() {
        return (0, 0);
    }
    let (mut rx_total, mut tx_total) = (0u64, 0u64);
    unsafe {
        let count = (*table_ptr).NumEntries as usize;
        let rows = std::slice::from_raw_parts((*table_ptr).Table.as_ptr(), count);
        for row in rows {
            // Skip loopback (type 24) and down interfaces
            if row.Type == 24 || row.OperStatus != IfOperStatusUp {
                continue;
            }
            // Only count physical/active interfaces with real traffic
            if row.InterfaceAndOperStatusFlags._bitfield & 0x01 == 0 {
                continue;
            }
            rx_total = rx_total.saturating_add(row.InOctets);
            tx_total = tx_total.saturating_add(row.OutOctets);
        }
        FreeMibTable(table_ptr.cast());
    }
    let now = Instant::now();
    let mut prev = LAST_NET.lock().unwrap_or_else(|e| e.into_inner());
    let res = if let Some((t0, prx, ptx)) = *prev {
        let dt = now.duration_since(t0).as_secs_f64();
        if dt >= 0.25 {
            let down = (rx_total.saturating_sub(prx) as f64 / dt) as u64;
            let up = (tx_total.saturating_sub(ptx) as f64 / dt) as u64;
            (down, up)
        } else {
            (0, 0)
        }
    } else {
        (0, 0)
    };
    *prev = Some((now, rx_total, tx_total));
    res
}

fn ft_u64(ft: FILETIME) -> u64 {
    ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64)
}

fn read_cpu_pct() -> u8 {
    let mut idle = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    if unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) }.is_err() {
        return 0;
    }
    let idle_v = ft_u64(idle);
    let total_v = ft_u64(kernel).saturating_add(ft_u64(user));
    let mut prev = LAST_CPU.lock().unwrap_or_else(|e| e.into_inner());
    let pct = if let Some((pi, pt)) = *prev {
        let di = idle_v.saturating_sub(pi);
        let dt = total_v.saturating_sub(pt);
        if dt > 0 {
            (((dt.saturating_sub(di)) as f64 / dt as f64) * 100.0).round().clamp(0.0, 100.0) as u8
        } else {
            0
        }
    } else {
        0
    };
    *prev = Some((idle_v, total_v));
    pct
}

fn read_ram() -> (u8, f64, f64) {
    let mut ms = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    if unsafe { GlobalMemoryStatusEx(&mut ms) }.is_ok() && ms.ullTotalPhys > 0 {
        let total = ms.ullTotalPhys as f64 / (1024.0 * 1024.0 * 1024.0);
        let used = (ms.ullTotalPhys.saturating_sub(ms.ullAvailPhys)) as f64 / (1024.0 * 1024.0 * 1024.0);
        (ms.dwMemoryLoad.min(100) as u8, used, total)
    } else {
        (0, 0.0, 0.0)
    }
}

pub fn read_system_metrics() -> SystemMetrics {
    let cpu_pct = read_cpu_pct();
    let (ram_pct, ram_used_gb, ram_total_gb) = read_ram();
    let bat = crate::sysstatus::power::read();
    let aud = crate::sysstatus::audio::read_once();
    let drives: Vec<DriveMetric> = crate::drives::list_drives()
        .into_iter()
        .filter(|d| d.total > 0)
        .take(5)
        .map(|d| {
            let total_gb = d.total as f64 / (1024.0 * 1024.0 * 1024.0);
            let used_bytes = d.total.saturating_sub(d.free);
            let used_gb = used_bytes as f64 / (1024.0 * 1024.0 * 1024.0);
            let used_pct = ((used_bytes as f64 / d.total as f64) * 100.0).round().clamp(0.0, 100.0) as u8;
            let label = format!("{}:", d.letter);
            DriveMetric { label, used_gb, total_gb, used_pct }
        })
        .collect();
    let (net_down_bps, net_up_bps) = read_network_bps();
    SystemMetrics {
        cpu_pct,
        ram_pct,
        ram_used_gb,
        ram_total_gb,
        battery_present: bat.present,
        battery_pct: bat.percent.unwrap_or(100),
        battery_charging: bat.charging,
        volume_pct: crate::sysstatus::audio::percent(aud.volume),
        volume_muted: aud.muted,
        net_down_bps,
        net_up_bps,
        drives,
    }
}

/// Marks a floating Barq Gadget window as a tool window (hidden from Alt+Tab and taskbar).
pub fn make_gadget_window_tool(hwnd_raw: isize) {
    if hwnd_raw == 0 {
        return;
    }
    unsafe {
        let hwnd = HWND(hwnd_raw as *mut std::ffi::c_void);
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let next = (ex | WS_EX_TOOLWINDOW.0 as isize) & !(WS_EX_APPWINDOW.0 as isize);
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, next);
    }
}

/// Returns the current cursor position in physical screen pixels.
pub fn get_cursor_screen_pos() -> (i32, i32) {
    let mut pt = POINT::default();
    if unsafe { GetCursorPos(&mut pt) }.is_ok() {
        (pt.x, pt.y)
    } else {
        (0, 0)
    }
}

/// Returns the current top-left origin of a window in physical screen pixels.
pub fn get_window_origin(hwnd_raw: isize) -> Option<(i32, i32)> {
    if hwnd_raw == 0 {
        return None;
    }
    let mut rc = RECT::default();
    let hwnd = HWND(hwnd_raw as *mut std::ffi::c_void);
    if unsafe { GetWindowRect(hwnd, &mut rc) }.is_ok() {
        Some((rc.left, rc.top))
    } else {
        None
    }
}

/// Moves a floating gadget window smoothly without entering a blocking modal Win32 drag loop.
pub fn set_window_origin(hwnd_raw: isize, x: i32, y: i32) {
    if hwnd_raw == 0 {
        return;
    }
    let hwnd = HWND(hwnd_raw as *mut std::ffi::c_void);
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            None,
            x,
            y,
            0,
            0,
            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

/// Resizes a floating gadget window in physical pixels (keeping its current top-left position).
pub fn set_window_size(hwnd_raw: isize, w: i32, h: i32) {
    if hwnd_raw == 0 {
        return;
    }
    let hwnd = HWND(hwnd_raw as *mut std::ffi::c_void);
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            None,
            0,
            0,
            w.max(120),
            h.max(44),
            SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

pub fn lock_workstation() {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let _ = std::process::Command::new("rundll32.exe")
        .args(["user32.dll,LockWorkStation"])
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
}

pub fn sleep_workstation() {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let _ = std::process::Command::new("rundll32.exe")
        .args(["powrprof.dll,SetSuspendState", "0,1,0"])
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
}

pub fn hibernate_workstation() {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let _ = std::process::Command::new("shutdown.exe")
        .args(["/h"])
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
}

pub fn shutdown_workstation() {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let _ = std::process::Command::new("shutdown.exe")
        .args(["/s", "/t", "0"])
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
}

pub fn restart_workstation() {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let _ = std::process::Command::new("shutdown.exe")
        .args(["/r", "/t", "0"])
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
}

pub fn schedule_shutdown_minutes(minutes: u32) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let secs = (minutes.max(1) as u64 * 60).to_string();
    let _ = std::process::Command::new("shutdown.exe")
        .args(["/a"])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
    let _ = std::process::Command::new("shutdown.exe")
        .args(["/s", "/t", &secs])
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
}

pub fn cancel_scheduled_shutdown() {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let _ = std::process::Command::new("shutdown.exe")
        .args(["/a"])
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
}

/// Windows uptime in seconds (`GetTickCount64 / 1000`).
pub fn system_uptime_secs() -> u64 {
    unsafe { GetTickCount64() / 1000 }
}

/// Inspects real desktop icons and returns `true` when gadgets should stack on the LEFT side
/// (i.e. when more desktop icons occupy the right half of the screen), or `false` for the RIGHT side.
pub fn preferred_gadget_side_is_left() -> bool {
    let Ok(snap) = snapshot_desktop() else { return false };
    if snap.icons.is_empty() {
        return false;
    }
    let mid_x = snap.work_area.left() + snap.work_area.width / 2.0;
    let mut left_count = 0usize;
    let mut right_count = 0usize;
    for icon in &snap.icons {
        if (icon.x as f64) < mid_x {
            left_count += 1;
        } else {
            right_count += 1;
        }
    }
    right_count > left_count
}

/// Launches a built-in Windows utility cleanly (Calculator, Notepad, Task Manager, Settings, PowerShell).
pub fn launch_system_tool(tool: &str) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    match tool {
        "calc" => {
            let _ = std::process::Command::new("calc.exe").spawn();
        }
        "notepad" => {
            let _ = std::process::Command::new("notepad.exe").spawn();
        }
        "taskmgr" => {
            let _ = std::process::Command::new("taskmgr.exe").spawn();
        }
        "powershell" => {
            let _ = std::process::Command::new("cmd.exe")
                .args(["/C", "start", "powershell.exe"])
                .creation_flags(CREATE_NO_WINDOW)
                .spawn();
        }
        "settings" => {
            let _ = std::process::Command::new("cmd.exe")
                .args(["/C", "start", "ms-settings:"])
                .creation_flags(CREATE_NO_WINDOW)
                .spawn();
        }
        _ => {}
    }
}

// -------------------------------------------------------------------------------------------------
// Automatic Backup & Saved Profiles Persistence
// -------------------------------------------------------------------------------------------------

fn storage_dir() -> Option<PathBuf> {
    let base = PathBuf::from(std::env::var_os("APPDATA")?).join("rustyfiles");
    let _ = std::fs::create_dir_all(&base);
    Some(base)
}

pub fn save_backup(icons: &[DesktopIcon]) -> anyhow::Result<()> {
    let Some(dir) = storage_dir() else { anyhow::bail!("no config dir") };
    let placements: Vec<IconPlacement> = icons
        .iter()
        .map(|i| IconPlacement { key: i.key.clone(), name: i.name.clone(), x: i.x, y: i.y })
        .collect();
    let json = serde_json::to_string_pretty(&placements)?;
    std::fs::write(dir.join("icon_flow_backup.json"), json)?;
    Ok(())
}

pub fn load_backup() -> Option<Vec<IconPlacement>> {
    let dir = storage_dir()?;
    let txt = std::fs::read_to_string(dir.join("icon_flow_backup.json")).ok()?;
    serde_json::from_str(&txt).ok()
}

pub fn load_profiles() -> Vec<SavedProfile> {
    let Some(dir) = storage_dir() else { return Vec::new() };
    let Ok(txt) = std::fs::read_to_string(dir.join("icon_flow_profiles.json")) else {
        return Vec::new();
    };
    serde_json::from_str(&txt).unwrap_or_default()
}

pub fn save_profile(profile: SavedProfile) -> anyhow::Result<()> {
    let Some(dir) = storage_dir() else { anyhow::bail!("no config dir") };
    let mut list = load_profiles();
    list.retain(|p| p.name != profile.name);
    list.insert(0, profile);
    list.truncate(20);
    std::fs::write(dir.join("icon_flow_profiles.json"), serde_json::to_string_pretty(&list)?)?;
    Ok(())
}

pub fn delete_profile(name: &str) -> anyhow::Result<()> {
    let Some(dir) = storage_dir() else { return Ok(()) };
    let mut list = load_profiles();
    list.retain(|p| p.name != name);
    std::fs::write(dir.join("icon_flow_profiles.json"), serde_json::to_string_pretty(&list)?)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_builtin_shape_generates_exact_finite_points() {
        for shape in SHAPES {
            for &count in &[1, 6, 25, 49] {
                let pts = generate_shape(shape.id, count);
                assert_eq!(pts.len(), count, "shape {} count {}", shape.id, count);
                assert!(pts.iter().all(|p| p.x.is_finite() && p.y.is_finite()), "shape {}", shape.id);
            }
        }
    }

    #[test]
    fn compute_layout_keeps_every_icon_inside_work_area() {
        let icons: Vec<DesktopIcon> = (0..32)
            .map(|i| DesktopIcon { key: format!("icon_{i}"), name: format!("Icon {i}"), x: 0, y: 0 })
            .collect();
        let wa = FlowRect::from_bounds(0.0, 0.0, 1920.0, 1080.0);
        let locked = HashSet::new();
        for shape in SHAPES {
            let placed = compute_layout(&icons, shape.id, LayoutParams::default(), wa, 95.0, 102.0, &locked);
            assert_eq!(placed.len(), icons.len(), "shape {}", shape.id);
            for p in placed {
                assert!(p.x >= 0 && p.x <= 1920, "x out of bounds for {}: {}", shape.id, p.x);
                assert!(p.y >= 0 && p.y <= 1080, "y out of bounds for {}: {}", shape.id, p.y);
            }
        }
    }

    #[test]
    fn animation_effects_land_on_target_at_end() {
        let s = FlowPoint::new(100.0, 200.0);
        let t = FlowPoint::new(800.0, 500.0);
        for &effect in AnimEffect::ALL {
            let end = evaluate_anim(effect, s, t, 1.0, 3, 10, 30.0, 1.0, s, t, FlowPoint::new(0.5, -0.5), 1.0);
            assert!(end.distance_to(t) < 1e-4, "effect {:?} landed at {:?}", effect, end);
        }
    }
}
