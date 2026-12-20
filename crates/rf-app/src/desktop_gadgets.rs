//! Built-in Native Barq Desktop Gadgets (100% self-contained in Rust + GPUI — zero external apps!).
//!
//! 10 professional, modern, dark-glass floating desktop widgets:
//! 1. CPU & RAM Pro Meter (live sparkline)
//! 2. Digital Clock & Quick Power (Lock / Sleep)
//! 3. Smart Battery Gauge
//! 4. Interactive Volume Equalizer (12 clickable bars + Mute)
//! 5. Disk Space Monitor (C:, D:, E:, ...)
//! 6. All-in-One Compact HUD Bar
//! 7. Monthly Arabic Calendar (highlights today)
//! 8. Live Network Speed Monitor (Download / Upload + sparkline)
//! 9. Stopwatch & Pomodoro 25m Focus Timer
//! 10. Quick Notes / Daily Checklist
//!
//! Resizing uses GPUI's `window.resize(...)` + immediate `window.refresh()` so every resize is
//! 100% instantaneous in the exact same frame with zero clipping or flicker!

use std::collections::HashMap;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

use chrono::{Datelike, NaiveDate};
use gpui_kit::assets::IconName as L;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::*;
use rf_core::format;
use rf_win::icon_flow::{self, SystemMetrics};

use crate::theme;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GadgetKind {
    CpuRam,
    ClockPower,
    Battery,
    Volume,
    Drives,
    HudBar,
    Calendar,
    Network,
    Stopwatch,
    QuickNotes,
}

impl GadgetKind {
    pub const ALL: &'static [Self] = &[
        Self::CpuRam,
        Self::ClockPower,
        Self::Battery,
        Self::Volume,
        Self::Drives,
        Self::Network,
        Self::Calendar,
        Self::Stopwatch,
        Self::QuickNotes,
        Self::HudBar,
    ];

    pub fn title_ar(self) -> &'static str {
        match self {
            Self::CpuRam => "عداد المعالج والذاكرة",
            Self::ClockPower => "الساعة الرقمية والطاقة",
            Self::Battery => "عداد البطارية الذكي",
            Self::Volume => "متحكم الصوت التفاعلي",
            Self::Drives => "مراقب مساحة الأقراص",
            Self::HudBar => "شريط الأداء الشامل (HUD)",
            Self::Calendar => "التقويم الشهري الذكي",
            Self::Network => "مراقب سرعة الإنترنت",
            Self::Stopwatch => "مؤقت وبومودورو التركيز",
            Self::QuickNotes => "قائمة المهام السريعة",
        }
    }

    pub fn desc_ar(self) -> &'static str {
        match self {
            Self::CpuRam => "قياس لحظي للمعالج والرام مع رسم بياني حي",
            Self::ClockPower => "ساعة رقمية مع التاريخ وأزرار قفل وسكون فورية",
            Self::Battery => "نسبة الشحن وحالة الشاحن بتصميم زجاجي متوهج",
            Self::Volume => "معادل صوت من 12 شريطاً قابلاً للضغط وكتم فوري",
            Self::Drives => "مراقبة المساحة المستخدمة والمتبقية لكل قرص",
            Self::HudBar => "شريط أفقي مدمج يجمع الساعة والمعالج والبطارية والصوت",
            Self::Calendar => "تقويم شهري أنيق يبرز تاريخ اليوم بوضوح",
            Self::Network => "سرعة التحميل والرفع اللحظية مع رسم بياني",
            Self::Stopwatch => "ساعة إيقاف + مؤقت بومودورو 25 دقيقة للتركيز",
            Self::QuickNotes => "مهام يومية سريعة قابلة للتحديد والإنجاز",
        }
    }

    pub fn icon(self) -> L {
        match self {
            Self::CpuRam => L::Gauge,
            Self::ClockPower => L::Clock,
            Self::Battery => L::Zap,
            Self::Volume => L::Volume2,
            Self::Drives => L::HardDrive,
            Self::HudBar => L::LayoutGrid,
            Self::Calendar => L::Calendar,
            Self::Network => L::Network,
            Self::Stopwatch => L::Clock,
            Self::QuickNotes => L::FileText,
        }
    }

    fn base_size(self) -> (f32, f32) {
        match self {
            Self::CpuRam => (248.0, 172.0),
            Self::ClockPower => (248.0, 152.0),
            Self::Battery => (248.0, 118.0),
            Self::Volume => (248.0, 124.0),
            Self::Drives => (248.0, 198.0),
            Self::HudBar => (460.0, 58.0),
            Self::Calendar => (248.0, 224.0),
            Self::Network => (248.0, 148.0),
            Self::Stopwatch => (248.0, 148.0),
            Self::QuickNotes => (248.0, 182.0),
        }
    }

    fn default_slot(self) -> (f32, f32) {
        // (offset_from_right, offset_from_top)
        match self {
            Self::CpuRam => (20.0, 24.0),
            Self::ClockPower => (20.0, 208.0),
            Self::Battery => (20.0, 372.0),
            Self::Volume => (20.0, 502.0),
            Self::Drives => (20.0, 638.0),
            Self::Network => (284.0, 24.0),
            Self::Calendar => (284.0, 184.0),
            Self::Stopwatch => (284.0, 420.0),
            Self::QuickNotes => (284.0, 580.0),
            Self::HudBar => (0.0, 22.0),
        }
    }
}

static GLOBAL_SCALE_PCT: AtomicU8 = AtomicU8::new(100);

pub fn global_scale_pct() -> u8 {
    GLOBAL_SCALE_PCT.load(Ordering::Relaxed)
}

pub fn set_global_scale_pct(pct: u8, cx: &mut App) {
    let clamped = pct.clamp(75, 160);
    GLOBAL_SCALE_PCT.store(clamped, Ordering::Relaxed);
    let entries: Vec<AnyWindowHandle> = OPEN_GADGETS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .values()
        .copied()
        .collect();
    for handle in entries {
        let _ = handle.update(cx, |root, win, cx| {
            if let Ok(view) = root.downcast::<GadgetView>() {
                view.update(cx, |v, cx| v.apply_scale(clamped, win, cx));
            }
        });
    }
}

static OPEN_GADGETS: LazyLock<Mutex<HashMap<GadgetKind, AnyWindowHandle>>> =
    LazyLock::new(Default::default);

pub fn is_open(kind: GadgetKind) -> bool {
    OPEN_GADGETS.lock().unwrap_or_else(|e| e.into_inner()).contains_key(&kind)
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
        map.drain().map(|(_, h)| h).collect()
    };
    for h in handles {
        let _ = h.update(cx, |_, win, _| win.remove_window());
    }
}

pub fn close(kind: GadgetKind, cx: &mut App) {
    let handle = OPEN_GADGETS.lock().unwrap_or_else(|e| e.into_inner()).remove(&kind);
    if let Some(h) = handle {
        let _ = h.update(cx, |_, win, _| win.remove_window());
    }
}

pub fn open(kind: GadgetKind, cx: &mut App) {
    if is_open(kind) {
        return;
    }
    let scale_pct = global_scale_pct();
    let sc = scale_pct as f32 / 100.0;
    let (bw, bh) = kind.base_size();
    let (w, h) = ((bw * sc).round(), (bh * sc).round());
    let (off_r, off_y) = kind.default_slot();
    let display = cx.primary_display().map(|d| d.bounds());
    let origin = match display {
        Some(d) => {
            if kind == GadgetKind::HudBar {
                point(d.origin.x + (d.size.width - px(w)) / 2.0, d.origin.y + px(off_y))
            } else {
                point(d.origin.x + d.size.width - px(w) - px(off_r), d.origin.y + px(off_y))
            }
        }
        None => point(px(120.0), px(off_y)),
    };
    let bounds = Bounds::new(origin, size(px(w), px(h)));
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
        let handle = window.window_handle();
        OPEN_GADGETS.lock().unwrap_or_else(|e| e.into_inner()).insert(kind, handle);
        cx.new(|cx| GadgetView::new(kind, hwnd, scale_pct, cx))
    });
    if let Err(e) = res {
        log::error!("barq gadget open ({kind:?}): {e:#}");
    }
}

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
    // Stopwatch / Pomodoro state
    timer_running: bool,
    timer_pomodoro: bool,
    timer_secs: u64,
    // Quick notes checklist
    notes: Vec<(String, bool)>,
}

impl Drop for GadgetView {
    fn drop(&mut self) {
        OPEN_GADGETS.lock().unwrap_or_else(|e| e.into_inner()).remove(&self.kind);
    }
}

impl GadgetView {
    fn new(kind: GadgetKind, hwnd: isize, scale_pct: u8, cx: &mut Context<Self>) -> Self {
        let initial = icon_flow::read_system_metrics();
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
        }
    }

    fn sc(&self) -> f32 {
        self.scale_pct as f32 / 100.0
    }

    /// Instantaneous, zero-lag resize: calls GPUI's `window.resize(...)` directly so the window,
    /// swapchain, and inner layout all update in the EXACT same frame with zero clipping!
    fn apply_scale(&mut self, next_pct: u8, window: &mut Window, cx: &mut Context<Self>) {
        let clamped = next_pct.clamp(75, 160);
        self.scale_pct = clamped;
        let sc = clamped as f32 / 100.0;
        let (bw, bh) = self.kind.base_size();
        let new_w = (bw * sc).round();
        let new_h = (bh * sc).round();
        window.resize(size(px(new_w), px(new_h)));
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
        self.drag = None;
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
            .child(
                mini_btn(("gad-sm", kind as usize), "−", gpui_kit::rgba(0x38BDF844).into())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.apply_scale(cur_pct.saturating_sub(15), window, cx);
                    })),
            )
            .child(
                mini_btn(("gad-lg", kind as usize), "+", gpui_kit::rgba(0x38BDF844).into())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.apply_scale(cur_pct.saturating_add(15), window, cx);
                    })),
            )
            .child(
                mini_btn(("gad-x", kind as usize), "×", gpui_kit::rgba(0xEF444455).into())
                    .on_click(move |_, window, _| {
                        OPEN_GADGETS.lock().unwrap_or_else(|e| e.into_inner()).remove(&kind);
                        window.remove_window();
                    }),
            )
    }

    fn render_cpu_ram(&self, cx: &mut Context<Self>) -> AnyElement {
        let sc = self.sc();
        let cyan: Hsla = gpui_kit::rgb(0x38BDF8).into();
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
                div()
                    .flex_1()
                    .h(px(h))
                    .rounded(px(2.))
                    .bg(cyan.opacity(0.35 + 0.65 * (v as f32 / 100.0)))
            }));

        v_flex()
            .size_full()
            .p(px(12. * sc))
            .justify_between()
            .child(self.header("المعالج والذاكرة", cyan, cx))
            .child(gauge("المعالج CPU", m.cpu_pct, String::new(), cyan))
            .child(gauge("الذاكرة RAM", m.ram_pct, format!("{:.1}/{:.0} GB", m.ram_used_gb, m.ram_total_gb), violet))
            .child(spark)
            .into_any_element()
    }

    fn render_clock_power(&self, cx: &mut Context<Self>) -> AnyElement {
        let sc = self.sc();
        let cyan: Hsla = gpui_kit::rgb(0x38BDF8).into();
        let amber: Hsla = gpui_kit::rgb(0xF59E0B).into();
        let now = chrono::Local::now();
        let time_str = now.format("%I:%M:%S %p").to_string();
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
            .child(self.header("الساعة والطاقة", cyan, cx))
            .child(
                v_flex()
                    .w_full()
                    .items_center()
                    .gap(px(2. * sc))
                    .child(
                        div()
                            .text_size(px(23. * sc))
                            .font_weight(FontWeight::BOLD)
                            .text_color(gpui_kit::rgb(0xF8FAFC))
                            .child(time_str),
                    )
                    .child(
                        div()
                            .text_size(px(11. * sc))
                            .text_color(gpui_kit::rgba(0x94A3B8EE))
                            .child(date_str),
                    ),
            )
            .child(
                h_flex()
                    .w_full()
                    .gap(px(8. * sc))
                    .child(pbtn("gad-lock", "قفل الشاشة", cyan, icon_flow::lock_workstation))
                    .child(pbtn("gad-sleep", "سكون", amber, icon_flow::sleep_workstation)),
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
                            .child(
                                div()
                                    .h_full()
                                    .rounded(px(4.))
                                    .bg(col)
                                    .w(relative((pct as f32 / 100.0).max(0.05))),
                            ),
                    )
                    .child(div().text_size(px(19. * sc)).font_weight(FontWeight::BOLD).text_color(col).child(format!("{pct}%"))),
            )
            .child(
                div()
                    .w_full()
                    .text_center()
                    .text_size(px(11. * sc))
                    .text_color(gpui_kit::rgba(0xCBD5E1EE))
                    .child(status),
            )
            .into_any_element()
    }

    fn render_volume(&self, cx: &mut Context<Self>) -> AnyElement {
        let sc = self.sc();
        let cyan: Hsla = gpui_kit::rgb(0x38BDF8).into();
        let muted = self.metrics.volume_muted;
        let pct = self.metrics.volume_pct;
        let col: Hsla = if muted { gpui_kit::rgb(0xEF4444).into() } else { cyan };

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

    fn render_drives(&self, cx: &mut Context<Self>) -> AnyElement {
        let sc = self.sc();
        let cyan: Hsla = gpui_kit::rgb(0x38BDF8).into();
        let mut rows = v_flex().w_full().flex_1().justify_around();
        for d in &self.metrics.drives {
            let col: Hsla = if d.used_pct >= 88 {
                gpui_kit::rgb(0xEF4444).into()
            } else if d.used_pct >= 72 {
                gpui_kit::rgb(0xF59E0B).into()
            } else {
                cyan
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
                            .child(div().text_color(gpui_kit::rgba(0x94A3B8EE)).child(format!("{:.0}/{:.0} GB ({}%)", d.used_gb, d.total_gb, d.used_pct))),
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
            .child(self.header("مساحة الأقراص", cyan, cx))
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
                div()
                    .flex_1()
                    .h(px((32.0 * sc * frac).max(3.0)))
                    .rounded(px(2.))
                    .bg(green.opacity(0.35 + 0.65 * frac))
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

    fn render_calendar(&self, cx: &mut Context<Self>) -> AnyElement {
        let sc = self.sc();
        let cyan: Hsla = gpui_kit::rgb(0x38BDF8).into();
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
        // Sunday = 0 .. Saturday = 6
        let start_wd = first.weekday().num_days_from_sunday() as usize;

        let day_hdr = ["أح", "اث", "ثل", "أر", "خم", "جم", "سب"];
        let mut hdr_row = h_flex().w_full().justify_between();
        for d in day_hdr {
            hdr_row = hdr_row.child(
                div()
                    .flex_1()
                    .text_center()
                    .text_size(px(9.5 * sc))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(cyan.opacity(0.85))
                    .child(d),
            );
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
                        .bg(if is_today { cyan } else { gpui_kit::rgba(0x00000000).into() })
                        .text_size(px(10. * sc))
                        .font_weight(if is_today { FontWeight::BOLD } else { FontWeight::NORMAL })
                        .text_color(if is_today {
                            gpui_kit::rgb(0x0B1221)
                        } else {
                            gpui_kit::rgba(0xE2E8F0DD)
                        })
                        .child(cell.map(|d| d.to_string()).unwrap_or_default()),
                );
            }
            grid = grid.child(row);
        }

        v_flex()
            .size_full()
            .p(px(12. * sc))
            .gap(px(5. * sc))
            .child(self.header("التقويم", cyan, cx))
            .child(div().w_full().text_center().text_size(px(12. * sc)).font_weight(FontWeight::BOLD).text_color(gpui_kit::rgb(0xF8FAFC)).child(month_lbl))
            .child(hdr_row)
            .child(grid)
            .into_any_element()
    }

    fn render_stopwatch(&self, cx: &mut Context<Self>) -> AnyElement {
        let sc = self.sc();
        let cyan: Hsla = gpui_kit::rgb(0x38BDF8).into();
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
            .child(self.header("المؤقت وبومودورو", cyan, cx))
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
                    .child(
                        btn("gad-sw-go", if self.timer_running { "إيقاف" } else { "ابدأ" }, green)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.timer_running = !this.timer_running;
                                cx.notify();
                            })),
                    )
                    .child(
                        btn("gad-sw-pom", "بومودورو", amber)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.timer_pomodoro = true;
                                this.timer_secs = 25 * 60;
                                this.timer_running = true;
                                cx.notify();
                            })),
                    )
                    .child(
                        btn("gad-sw-rst", "تصفير", cyan)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.timer_running = false;
                                this.timer_pomodoro = false;
                                this.timer_secs = 0;
                                cx.notify();
                            })),
                    ),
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

    fn render_hud_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let sc = self.sc();
        let cyan: Hsla = gpui_kit::rgb(0x38BDF8).into();
        let green: Hsla = gpui_kit::rgb(0x30D158).into();
        let violet: Hsla = gpui_kit::rgb(0xA78BFA).into();
        let m = &self.metrics;
        let now = chrono::Local::now().format("%I:%M %p").to_string();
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
            .child(chip("CPU", format!("{}%", m.cpu_pct), cyan))
            .child(chip("RAM", format!("{}%", m.ram_pct), violet))
            .child(chip("BAT", format!("{}%", if m.battery_present { m.battery_pct } else { 100 }), green))
            .child(chip("VOL", if m.volume_muted { "×".into() } else { format!("{}%", m.volume_pct) }, cyan))
            .child(div().flex_1())
            .child(mini("gad-hud-sm", "−", gpui_kit::rgba(0x38BDF844).into()).on_click(cx.listener(move |this, _, window, cx| {
                this.apply_scale(cur_pct.saturating_sub(15), window, cx);
            })))
            .child(mini("gad-hud-lg", "+", gpui_kit::rgba(0x38BDF844).into()).on_click(cx.listener(move |this, _, window, cx| {
                this.apply_scale(cur_pct.saturating_add(15), window, cx);
            })))
            .child(mini("gad-hud-x", "×", gpui_kit::rgba(0xEF444455).into()).on_click(move |_, window, _| {
                OPEN_GADGETS.lock().unwrap_or_else(|e| e.into_inner()).remove(&kind);
                window.remove_window();
            }))
            .into_any_element()
    }
}

impl Render for GadgetView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = match self.kind {
            GadgetKind::CpuRam => self.render_cpu_ram(cx),
            GadgetKind::ClockPower => self.render_clock_power(cx),
            GadgetKind::Battery => self.render_battery(cx),
            GadgetKind::Volume => self.render_volume(cx),
            GadgetKind::Drives => self.render_drives(cx),
            GadgetKind::HudBar => self.render_hud_bar(cx),
            GadgetKind::Calendar => self.render_calendar(cx),
            GadgetKind::Network => self.render_network(cx),
            GadgetKind::Stopwatch => self.render_stopwatch(cx),
            GadgetKind::QuickNotes => self.render_quick_notes(cx),
        };
        div()
            .id(("gad-root", self.kind as usize))
            .size_full()
            .rounded(theme::RADIUS)
            .bg(gpui_kit::rgba(0x0B1221E8))
            .border_1()
            .border_color(gpui_kit::rgba(0x38BDF855))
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
