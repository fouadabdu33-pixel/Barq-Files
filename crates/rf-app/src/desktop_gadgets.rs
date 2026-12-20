//! Built-in Native Barq Desktop Gadgets (100% self-contained in Rust + GPUI — zero external apps!).
//!
//! Renders sleek, modern, draggable dark-glass floating desktop widgets for:
//! - CPU & RAM Pro Meter (with live sparkline)
//! - Digital Clock & Quick Power (Lock / Sleep)
//! - Smart Battery Gauge
//! - Interactive Volume Equalizer (click any bar or Mute to control Windows audio live)
//! - Disk Space Monitor (C:, D:, E:, ...)
//! - All-in-One Compact HUD Bar

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

use gpui_kit::assets::IconName as L;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::*;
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
}

impl GadgetKind {
    pub const ALL: &'static [Self] = &[
        Self::CpuRam,
        Self::ClockPower,
        Self::Battery,
        Self::Volume,
        Self::Drives,
        Self::HudBar,
    ];

    pub fn title_ar(self) -> &'static str {
        match self {
            Self::CpuRam => "عداد المعالج والذاكرة (CPU & RAM)",
            Self::ClockPower => "الساعة الرقمية والطاقة",
            Self::Battery => "عداد البطارية الذكي",
            Self::Volume => "متحكم الصوت التفاعلي",
            Self::Drives => "مراقب مساحة الأقراص",
            Self::HudBar => "شريط الأداء الشامل (HUD)",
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
        }
    }

    fn size(self) -> (f32, f32) {
        match self {
            Self::CpuRam => (232.0, 148.0),
            Self::ClockPower => (232.0, 118.0),
            Self::Battery => (232.0, 92.0),
            Self::Volume => (232.0, 108.0),
            Self::Drives => (232.0, 174.0),
            Self::HudBar => (420.0, 56.0),
        }
    }

    fn default_offset_y(self) -> f32 {
        match self {
            Self::CpuRam => 24.0,
            Self::ClockPower => 184.0,
            Self::Battery => 314.0,
            Self::Volume => 418.0,
            Self::Drives => 538.0,
            Self::HudBar => 24.0,
        }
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
    let (w, h) = kind.size();
    let display = cx.primary_display().map(|d| d.bounds());
    let origin = match display {
        Some(d) => {
            if kind == GadgetKind::HudBar {
                point(d.origin.x + (d.size.width - px(w)) / 2.0, d.origin.y + px(22.0))
            } else {
                point(d.origin.x + d.size.width - px(w) - px(20.0), d.origin.y + px(kind.default_offset_y()))
            }
        }
        None => point(px(120.0), px(kind.default_offset_y())),
    };
    let bounds = Bounds::new(origin, size(px(w), px(h)));
    let opts = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: None,
        window_background: WindowBackgroundAppearance::Transparent,
        focus: false,
        show: true,
        kind: WindowKind::PopUp,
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
        cx.new(|cx| GadgetView::new(kind, hwnd, cx))
    });
    if let Err(e) = res {
        log::error!("barq gadget open ({kind:?}): {e:#}");
    }
}

struct GadgetView {
    kind: GadgetKind,
    hwnd: isize,
    metrics: SystemMetrics,
    cpu_history: Vec<u8>,
}

impl GadgetView {
    fn new(kind: GadgetKind, hwnd: isize, cx: &mut Context<Self>) -> Self {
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
            cpu_history: vec![initial.cpu_pct; 6],
            metrics: initial,
        }
    }

    fn header(&self, title: &'static str, accent: Hsla) -> Stateful<Div> {
        let kind = self.kind;
        let hwnd = self.hwnd;
        h_flex()
            .id(("gad-hdr", kind as usize))
            .w_full()
            .gap_1p5()
            .items_center()
            .cursor_grab()
            .on_mouse_down(MouseButton::Left, move |_, _, _| {
                icon_flow::begin_window_drag(hwnd);
            })
            .child(Icon::new(kind.icon()).size(px(12.)).text_color(accent))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(11.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(gpui_kit::rgba(0xE2E8F0EE))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(title),
            )
            .child(
                div()
                    .id(("gad-x", kind as usize))
                    .size(px(18.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(4.))
                    .text_size(px(11.))
                    .text_color(gpui_kit::rgba(0x94A3B8CC))
                    .cursor_pointer()
                    .hover(|s| s.bg(gpui_kit::rgba(0xEF444444)).text_color(gpui_kit::rgb(0xFFFFFF)))
                    .child("×")
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(move |_, _, cx| {
                        close(kind, cx);
                    }),
            )
    }

    fn render_cpu_ram(&self) -> AnyElement {
        let cyan: Hsla = gpui_kit::rgb(0x38BDF8).into();
        let violet: Hsla = gpui_kit::rgb(0xA78BFA).into();
        let m = &self.metrics;

        let gauge = |label: &'static str, pct: u8, sub: String, col: Hsla| {
            v_flex()
                .w_full()
                .gap(px(3.))
                .child(
                    h_flex()
                        .w_full()
                        .items_baseline()
                        .justify_between()
                        .child(div().text_size(px(11.)).text_color(gpui_kit::rgba(0xCBD5E1DD)).child(label))
                        .child(
                            h_flex()
                                .gap_1p5()
                                .items_baseline()
                                .child(div().text_size(px(10.)).text_color(gpui_kit::rgba(0x94A3B8CC)).child(sub))
                                .child(div().text_sm().font_weight(FontWeight::BOLD).text_color(col).child(format!("{pct}%"))),
                        ),
                )
                .child(
                    div()
                        .w_full()
                        .h(px(7.))
                        .rounded_full()
                        .bg(gpui_kit::rgba(0xFFFFFF18))
                        .overflow_hidden()
                        .child(div().h_full().rounded_full().bg(col).w(relative((pct as f32 / 100.0).max(0.03)))),
                )
        };

        let spark = h_flex()
            .w_full()
            .h(px(24.))
            .gap(px(3.))
            .items_end()
            .children(self.cpu_history.iter().map(|&v| {
                let h = (24.0 * (v as f32 / 100.0)).max(3.0);
                div()
                    .flex_1()
                    .h(px(h))
                    .rounded(px(2.))
                    .bg(cyan.opacity(0.35 + 0.65 * (v as f32 / 100.0)))
            }));

        v_flex()
            .size_full()
            .p_3()
            .gap_2()
            .child(self.header("المعالج والذاكرة · Barq", cyan))
            .child(gauge("المعالج CPU", m.cpu_pct, String::new(), cyan))
            .child(gauge(
                "الذاكرة RAM",
                m.ram_pct,
                format!("{:.1}/{:.0} GB", m.ram_used_gb, m.ram_total_gb),
                violet,
            ))
            .child(spark)
            .into_any_element()
    }

    fn render_clock_power(&self) -> AnyElement {
        let cyan: Hsla = gpui_kit::rgb(0x38BDF8).into();
        let amber: Hsla = gpui_kit::rgb(0xF59E0B).into();
        let now = chrono::Local::now();
        let time_str = now.format("%I:%M:%S %p").to_string();
        let date_str = now.format("%Y / %m / %d").to_string();

        let pbtn = |id: &'static str, label: &'static str, col: Hsla, on_click: fn()| {
            div()
                .id(id)
                .flex_1()
                .h(px(26.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(6.))
                .bg(col.opacity(0.18))
                .border_1()
                .border_color(col.opacity(0.45))
                .text_size(px(11.))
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
            .p_3()
            .gap_1p5()
            .child(self.header("الساعة والطاقة · Barq", cyan))
            .child(
                div()
                    .w_full()
                    .text_center()
                    .text_size(px(22.))
                    .font_weight(FontWeight::BOLD)
                    .text_color(gpui_kit::rgb(0xF8FAFC))
                    .child(time_str),
            )
            .child(
                div()
                    .w_full()
                    .text_center()
                    .text_size(px(11.))
                    .text_color(gpui_kit::rgba(0x94A3B8DD))
                    .child(date_str),
            )
            .child(
                h_flex()
                    .w_full()
                    .gap_2()
                    .pt_0p5()
                    .child(pbtn("gad-lock", "قفل الشاشة", cyan, icon_flow::lock_workstation))
                    .child(pbtn("gad-sleep", "سكون", amber, icon_flow::sleep_workstation)),
            )
            .into_any_element()
    }

    fn render_battery(&self) -> AnyElement {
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
            "على البطارية"
        };

        v_flex()
            .size_full()
            .p_3()
            .gap_2()
            .child(self.header("البطارية · Barq", col))
            .child(
                h_flex()
                    .w_full()
                    .gap_2p5()
                    .items_center()
                    .child(
                        div()
                            .flex_1()
                            .h(px(26.))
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
                    .child(div().text_size(px(18.)).font_weight(FontWeight::BOLD).text_color(col).child(format!("{pct}%"))),
            )
            .child(div().text_size(px(10.)).text_color(gpui_kit::rgba(0xCBD5E1CC)).child(status))
            .into_any_element()
    }

    fn render_volume(&self, cx: &mut Context<Self>) -> AnyElement {
        let cyan: Hsla = gpui_kit::rgb(0x38BDF8).into();
        let muted = self.metrics.volume_muted;
        let pct = self.metrics.volume_pct;
        let col: Hsla = if muted { gpui_kit::rgb(0xEF4444).into() } else { cyan };

        let mut eq = h_flex().w_full().h(px(34.)).gap(px(4.)).items_end();
        for i in 1..=12u8 {
            let target = ((i as f32) / 12.0).clamp(0.0, 1.0);
            let bar_pct = (target * 100.0).round() as u8;
            let lit = !muted && pct >= bar_pct.saturating_sub(4);
            let bh = 10.0 + (i as f32) * 2.0;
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
            .px_2()
            .py(px(2.))
            .rounded(px(5.))
            .bg(col.opacity(0.18))
            .border_1()
            .border_color(col.opacity(0.45))
            .text_size(px(10.))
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
            .p_3()
            .gap_2()
            .child(self.header("مستوى الصوت · Barq", col))
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .child(div().text_sm().font_weight(FontWeight::BOLD).text_color(col).child(if muted { "مكتوم".into() } else { format!("{pct}%") }))
                    .child(mute_btn),
            )
            .child(eq)
            .into_any_element()
    }

    fn render_drives(&self) -> AnyElement {
        let cyan: Hsla = gpui_kit::rgb(0x38BDF8).into();
        let mut rows = v_flex().w_full().gap_1p5();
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
                    .gap(px(2.))
                    .child(
                        h_flex()
                            .w_full()
                            .justify_between()
                            .text_size(px(10.))
                            .child(div().font_weight(FontWeight::BOLD).text_color(gpui_kit::rgb(0xF8FAFC)).child(d.label.clone()))
                            .child(div().text_color(gpui_kit::rgba(0x94A3B8DD)).child(format!("{:.0}/{:.0} GB ({}%)", d.used_gb, d.total_gb, d.used_pct))),
                    )
                    .child(
                        div()
                            .w_full()
                            .h(px(5.))
                            .rounded_full()
                            .bg(gpui_kit::rgba(0xFFFFFF1A))
                            .overflow_hidden()
                            .child(div().h_full().rounded_full().bg(col).w(relative((d.used_pct as f32 / 100.0).max(0.03)))),
                    ),
            );
        }
        v_flex()
            .size_full()
            .p_3()
            .gap_2()
            .child(self.header("الأقراص · Barq", cyan))
            .child(rows)
            .into_any_element()
    }

    fn render_hud_bar(&self) -> AnyElement {
        let cyan: Hsla = gpui_kit::rgb(0x38BDF8).into();
        let green: Hsla = gpui_kit::rgb(0x30D158).into();
        let violet: Hsla = gpui_kit::rgb(0xA78BFA).into();
        let m = &self.metrics;
        let now = chrono::Local::now().format("%I:%M %p").to_string();
        let hwnd = self.hwnd;
        let kind = self.kind;

        let chip = |lbl: &'static str, val: String, col: Hsla| {
            h_flex()
                .gap_1()
                .items_baseline()
                .child(div().text_size(px(10.)).text_color(gpui_kit::rgba(0x94A3B8CC)).child(lbl))
                .child(div().text_xs().font_weight(FontWeight::BOLD).text_color(col).child(val))
        };

        h_flex()
            .id("gad-hud")
            .size_full()
            .px_3()
            .gap_3()
            .items_center()
            .cursor_grab()
            .on_mouse_down(MouseButton::Left, move |_, _, _| {
                icon_flow::begin_window_drag(hwnd);
            })
            .child(div().text_xs().font_weight(FontWeight::BOLD).text_color(gpui_kit::rgb(0xF8FAFC)).child(now))
            .child(chip("CPU", format!("{}%", m.cpu_pct), cyan))
            .child(chip("RAM", format!("{}%", m.ram_pct), violet))
            .child(chip("BAT", format!("{}%", if m.battery_present { m.battery_pct } else { 100 }), green))
            .child(chip("VOL", if m.volume_muted { "×".into() } else { format!("{}%", m.volume_pct) }, cyan))
            .child(div().flex_1())
            .child(
                div()
                    .id("gad-hud-x")
                    .size(px(18.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(4.))
                    .text_size(px(11.))
                    .text_color(gpui_kit::rgba(0x94A3B8CC))
                    .cursor_pointer()
                    .hover(|s| s.bg(gpui_kit::rgba(0xEF444444)).text_color(gpui_kit::rgb(0xFFFFFF)))
                    .child("×")
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(move |_, _, cx| close(kind, cx)),
            )
            .into_any_element()
    }
}

impl Render for GadgetView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = match self.kind {
            GadgetKind::CpuRam => self.render_cpu_ram(),
            GadgetKind::ClockPower => self.render_clock_power(),
            GadgetKind::Battery => self.render_battery(),
            GadgetKind::Volume => self.render_volume(cx),
            GadgetKind::Drives => self.render_drives(),
            GadgetKind::HudBar => self.render_hud_bar(),
        };
        div()
            .size_full()
            .rounded(theme::RADIUS)
            .bg(gpui_kit::rgba(0x0B1221E6))
            .border_1()
            .border_color(gpui_kit::rgba(0x38BDF855))
            .shadow_lg()
            .overflow_hidden()
            .child(body)
    }
}
