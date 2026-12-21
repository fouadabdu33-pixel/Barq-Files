//! Barq Icon Flow Studio — embedded inside Settings -> Desktop (`desktop_page.rs`).
//!
//! Brings the full IconFlowPro / Desktop Icon Toy experience natively into Barq Files:
//! live interactive preview of real desktop icons, 41 geometric/artistic shapes, layout & icon-size
//! controls, 9 smooth desktop animations with emergency stop, automatic backup/restore, and saved profiles.

use std::collections::HashSet;
use std::sync::{LazyLock, Mutex};

use gpui_kit::assets::IconName as L;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rf_win::icon_flow::{
    self, AnimConfig, AnimEffect, DanceStyle, DesktopIcon, DesktopSnapshot, FlowRect,
    LayoutParams, SHAPES, SavedProfile, ShapeCategory,
};

use crate::desktop_gadgets::{self, GadgetKind, GadgetTheme};
use crate::theme::{self, Palette};

struct FlowUiState {
    loaded: bool,
    snapshot: Option<DesktopSnapshot>,
    category: ShapeCategory,
    shape_id: &'static str,
    params: LayoutParams,
    anim: AnimConfig,
    locked: HashSet<String>,
    profiles: Vec<SavedProfile>,
    status: Option<String>,
}

impl Default for FlowUiState {
    fn default() -> Self {
        Self {
            loaded: false,
            snapshot: None,
            category: ShapeCategory::Basic,
            shape_id: "heart",
            params: LayoutParams::default(),
            anim: AnimConfig::default(),
            locked: HashSet::new(),
            profiles: icon_flow::load_profiles(),
            status: None,
        }
    }
}

static STATE: LazyLock<Mutex<FlowUiState>> = LazyLock::new(Default::default);

fn refresh_snapshot_bg(window: Option<AnyWindowHandle>, cx: &mut App) {
    cx.spawn(async move |cx| {
        let res = cx
            .background_executor()
            .spawn(async move { icon_flow::snapshot_desktop() })
            .await;
        {
            let mut st = STATE.lock().unwrap_or_else(|e| e.into_inner());
            st.loaded = true;
            match res {
                Ok(snap) => {
                    st.snapshot = Some(snap);
                }
                Err(err) => {
                    st.status = Some(format!("تعذر قراءة سطح المكتب: {err}"));
                }
            }
        }
        let _ = cx.update(|cx| {
            if let Some(w) = window {
                let _ = w.update(cx, |_, win, _| win.refresh());
            } else {
                cx.refresh_windows();
            }
        });
    })
    .detach();
}

fn ensure_loaded() {
    let mut st = STATE.lock().unwrap_or_else(|e| e.into_inner());
    if !st.loaded {
        st.loaded = true;
        // Quick synchronous first-time read on a short helper thread so UI never blocks.
        std::thread::spawn(|| {
            if let Ok(snap) = icon_flow::snapshot_desktop() {
                let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
                g.snapshot = Some(snap);
            }
        });
    }
}

fn demo_icons() -> Vec<DesktopIcon> {
    (0..28)
        .map(|i| DesktopIcon {
            key: format!("demo-{i}"),
            name: format!("أيقونة {}", i + 1),
            x: 0,
            y: 0,
        })
        .collect()
}

fn pill_btn(
    id: impl Into<ElementId>,
    p: &Palette,
    label: impl Into<SharedString>,
    active: bool,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    let cyan: Hsla = gpui_kit::rgb(0x38BDF8).into();
    div()
        .id(id)
        .h(px(26.))
        .px_2p5()
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded(theme::RADIUS_SM)
        .text_xs()
        .cursor_pointer()
        .border_1()
        .when(active, |d| {
            d.bg(cyan.opacity(0.20))
                .border_color(cyan.opacity(0.70))
                .text_color(cyan)
                .font_weight(FontWeight::SEMIBOLD)
        })
        .when(!active, |d| {
            d.bg(p.content_bg.opacity(0.55))
                .border_color(p.border)
                .text_color(p.text_secondary)
                .hover(|s| s.bg(p.hover).text_color(p.text))
        })
        .child(label.into())
        .on_click(move |_, w, cx| {
            on_click(w, cx);
            w.refresh();
        })
        .into_any_element()
}

fn action_btn(
    id: impl Into<ElementId>,
    p: &Palette,
    icon: L,
    label: &'static str,
    style: u8, // 0 = normal, 1 = primary, 2 = danger
    on_click: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    let cyan: Hsla = gpui_kit::rgb(0x0EA5E9).into();
    div()
        .id(id)
        .h(px(30.))
        .px_3()
        .gap_1p5()
        .flex_shrink_0()
        .flex()
        .items_center()
        .rounded(theme::RADIUS_SM)
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .cursor_pointer()
        .border_1()
        .when(style == 1, |d| {
            d.bg(cyan)
                .border_color(cyan)
                .text_color(gpui_kit::rgb(0xFFFFFF))
                .hover(|s| s.opacity(0.9))
        })
        .when(style == 2, |d| {
            d.bg(p.danger.opacity(0.14))
                .border_color(p.danger.opacity(0.55))
                .text_color(p.danger)
                .hover(|s| s.bg(p.danger.opacity(0.24)))
        })
        .when(style == 0, |d| {
            d.bg(p.content_bg.opacity(0.65))
                .border_color(p.border)
                .text_color(p.text)
                .hover(|s| s.bg(p.hover))
        })
        .child(Icon::new(icon).size(px(13.)))
        .child(label)
        .on_click(move |_, w, cx| {
            on_click(w, cx);
            w.refresh();
        })
        .into_any_element()
}

/// Renders the complete **Barq Icon Flow Studio** block for `desktop_page::page`.
pub(crate) fn section(p: &Palette) -> AnyElement {
    ensure_loaded();
    let st = STATE.lock().unwrap_or_else(|e| e.into_inner()).clone_view();
    let cyan: Hsla = gpui_kit::rgb(0x38BDF8).into();
    let amber: Hsla = gpui_kit::rgb(0xF59E0B).into();
    let green: Hsla = gpui_kit::rgb(0x30D158).into();

    let (icons, work_area, cell_w, cell_h, icon_size, icons_visible, is_real) = match &st.snapshot {
        Some(snap) => (
            snap.icons.clone(),
            snap.work_area,
            snap.cell_w,
            snap.cell_h,
            snap.icon_size,
            snap.icons_visible,
            true,
        ),
        None => (
            demo_icons(),
            FlowRect::from_bounds(0.0, 0.0, 1920.0, 1000.0),
            95.0,
            102.0,
            48,
            true,
            false,
        ),
    };

    let placements = icon_flow::compute_layout(
        &icons,
        st.shape_id,
        st.params,
        work_area,
        cell_w,
        cell_h,
        &st.locked,
    );
    let current_shape = icon_flow::find_shape(st.shape_id);
    let animating = icon_flow::is_animating();

    // 1. Live Preview Canvas (exact same math as real desktop)
    const PREVIEW_W: f32 = 520.0;
    const PREVIEW_H: f32 = 250.0;
    let wa_w = work_area.width.max(1.0);
    let wa_h = work_area.height.max(1.0);
    let dot_palette: [u32; 8] = [0x38BDF8, 0x34D399, 0xFBBF24, 0xA78BFA, 0xF472B6, 0x60A5FA, 0xFB923C, 0x2DD4BF];

    let mut preview_canvas = div()
        .id("iflow-preview")
        .relative()
        .w(px(PREVIEW_W))
        .h(px(PREVIEW_H))
        .rounded(theme::RADIUS)
        .bg(gpui_kit::rgb(0x0B1120))
        .border_1()
        .border_color(cyan.opacity(0.35))
        .overflow_hidden();

    for (idx, pl) in placements.iter().enumerate() {
        let nx = ((pl.x as f64 - work_area.left()) / wa_w).clamp(0.02, 0.96);
        let ny = ((pl.y as f64 - work_area.top()) / wa_h).clamp(0.04, 0.92);
        let lx = (nx as f32) * (PREVIEW_W - 18.0);
        let ly = (ny as f32) * (PREVIEW_H - 18.0);
        let col: Hsla = gpui_kit::rgb(dot_palette[idx % dot_palette.len()]).into();
        let key_for_lock = pl.key.clone();
        let tip_name = pl.name.clone();
        preview_canvas = preview_canvas.child(
            div()
                .id(("iflow-dot", idx))
                .absolute()
                .left(px(lx))
                .top(px(ly))
                .size(px(14.))
                .rounded(px(4.))
                .bg(col.opacity(0.90))
                .border_1()
                .border_color(gpui_kit::rgba(0xFFFFFF44))
                .cursor_pointer()
                .tooltip(move |w, cx| {
                    gpui_kit::component::tooltip::Tooltip::new(format!("{tip_name} (اضغط للقفل)")).build(w, cx)
                })
                .on_click(move |_, w, _| {
                    let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
                    if !g.locked.remove(&key_for_lock) {
                        g.locked.insert(key_for_lock.clone());
                    }
                    w.refresh();
                }),
        );
    }

    // Also show locked icons in amber at their current position
    for (idx, icon) in icons.iter().filter(|i| st.locked.contains(&i.key)).enumerate() {
        let nx = ((icon.x as f64 - work_area.left()) / wa_w).clamp(0.02, 0.96);
        let ny = ((icon.y as f64 - work_area.top()) / wa_h).clamp(0.04, 0.92);
        let lx = (nx as f32) * (PREVIEW_W - 18.0);
        let ly = (ny as f32) * (PREVIEW_H - 18.0);
        let key_unlock = icon.key.clone();
        let tip_name = icon.name.clone();
        preview_canvas = preview_canvas.child(
            div()
                .id(("iflow-lock", idx))
                .absolute()
                .left(px(lx))
                .top(px(ly))
                .size(px(14.))
                .rounded(px(4.))
                .bg(amber)
                .border_2()
                .border_color(gpui_kit::rgb(0xFFFFFF))
                .cursor_pointer()
                .tooltip(move |w, cx| {
                    gpui_kit::component::tooltip::Tooltip::new(format!("مقفل: {tip_name} (اضغط لفتح القفل)")).build(w, cx)
                })
                .on_click(move |_, w, _| {
                    let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
                    g.locked.remove(&key_unlock);
                    w.refresh();
                }),
        );
    }

    // 2. Primary Action Buttons
    let apply_now = {
        let shape_name = current_shape.name_ar;
        action_btn("iflow-apply", p, L::Sparkles, "تطبيق على سطح المكتب", 1, move |w, cx| {
            let win = w.window_handle();
            let (shape_id, params, locked) = {
                let g = STATE.lock().unwrap_or_else(|e| e.into_inner());
                (g.shape_id, g.params, g.locked.clone())
            };
            cx.spawn(async move |cx| {
                let res = cx
                    .background_executor()
                    .spawn(async move {
                        icon_flow::stop_animation();
                        let snap = icon_flow::snapshot_desktop()?;
                        let _ = icon_flow::save_backup(&snap.icons);
                        let targets = icon_flow::compute_layout(
                            &snap.icons,
                            shape_id,
                            params,
                            snap.work_area,
                            snap.cell_w,
                            snap.cell_h,
                            &locked,
                        );
                        let count = targets.len();
                        icon_flow::apply_placements(&targets)?;
                        let fresh = icon_flow::snapshot_desktop().ok();
                        Ok::<(usize, Option<DesktopSnapshot>), anyhow::Error>((count, fresh))
                    })
                    .await;
                {
                    let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
                    match res {
                        Ok((n, fresh)) => {
                            if let Some(f) = fresh {
                                g.snapshot = Some(f);
                            }
                            g.status = Some(format!("تم تطبيق شكل ({shape_name}) على {n} أيقونة بنجاح ✓"));
                        }
                        Err(e) => g.status = Some(format!("تعذر التطبيق: {e}")),
                    }
                }
                let _ = cx.update(|cx| {
                    let _ = win.update(cx, |_, win, _| win.refresh());
                });
            })
            .detach();
        })
    };

    let animate_now = {
        let shape_name = current_shape.name_ar;
        action_btn("iflow-animate", p, L::Play, "تطبيق بحركة انسيابية", 0, move |w, cx| {
            let win = w.window_handle();
            let (shape_id, params, anim, locked) = {
                let g = STATE.lock().unwrap_or_else(|e| e.into_inner());
                (g.shape_id, g.params, g.anim, g.locked.clone())
            };
            cx.spawn(async move |cx| {
                let res = cx
                    .background_executor()
                    .spawn(async move {
                        let snap = icon_flow::snapshot_desktop()?;
                        let _ = icon_flow::save_backup(&snap.icons);
                        let targets = icon_flow::compute_layout(
                            &snap.icons,
                            shape_id,
                            params,
                            snap.work_area,
                            snap.cell_w,
                            snap.cell_h,
                            &locked,
                        );
                        let count = targets.len();
                        icon_flow::spawn_animation(targets, anim);
                        Ok::<usize, anyhow::Error>(count)
                    })
                    .await;
                {
                    let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
                    match res {
                        Ok(n) => {
                            g.status = Some(format!(
                                "جارٍ تحريك {n} أيقونة إلى شكل ({shape_name}) بتأثير ({})…",
                                anim.effect.label_ar()
                            ));
                        }
                        Err(e) => g.status = Some(format!("تعذر تشغيل الحركة: {e}")),
                    }
                }
                let _ = cx.update(|cx| {
                    let _ = win.update(cx, |_, win, _| win.refresh());
                });
            })
            .detach();
        })
    };

    let stop_btn = action_btn("iflow-stop", p, L::Square, "إيقاف الحركة (طوارئ)", 2, move |_, _| {
        icon_flow::stop_animation();
        let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
        g.status = Some("تم إيقاف الحركة وإعادة الأيقونات إلى مواقعها المستهدفة ✓".into());
    });

    let surprise_btn = action_btn("iflow-surprise", p, L::Sparkles, "شكل مفاجئ", 0, move |w, cx| {
        let win = w.window_handle();
        let pool: Vec<&'static str> = SHAPES
            .iter()
            .filter(|s| s.category != ShapeCategory::Alignment && s.id != "grid")
            .map(|s| s.id)
            .collect();
        let idx = (std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.subsec_nanos() as usize))
            % pool.len().max(1);
        let picked = pool[idx];
        let picked_ar = icon_flow::find_shape(picked).name_ar;
        let (params, anim, locked) = {
            let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
            g.shape_id = picked;
            g.category = icon_flow::find_shape(picked).category;
            (g.params, g.anim, g.locked.clone())
        };
        cx.spawn(async move |cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    let snap = icon_flow::snapshot_desktop()?;
                    let _ = icon_flow::save_backup(&snap.icons);
                    let targets = icon_flow::compute_layout(
                        &snap.icons,
                        picked,
                        params,
                        snap.work_area,
                        snap.cell_w,
                        snap.cell_h,
                        &locked,
                    );
                    let n = targets.len();
                    icon_flow::spawn_animation(targets, anim);
                    Ok::<usize, anyhow::Error>(n)
                })
                .await;
            {
                let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
                g.status = Some(match res {
                    Ok(n) => format!("تم اختيار شكل ({picked_ar}) وتحريك {n} أيقونة إليه ✨"),
                    Err(e) => format!("تعذر التشغيل: {e}"),
                });
            }
            let _ = cx.update(|cx| {
                let _ = win.update(cx, |_, win, _| win.refresh());
            });
        })
        .detach();
    });

    let restore_btn = action_btn("iflow-restore", p, L::Undo2, "استعادة الترتيب السابق", 0, move |w, cx| {
        let win = w.window_handle();
        cx.spawn(async move |cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    icon_flow::stop_animation();
                    let Some(backup) = icon_flow::load_backup() else {
                        anyhow::bail!("لا توجد نسخة احتياطية محفوظة بعد");
                    };
                    icon_flow::apply_placements(&backup)?;
                    let fresh = icon_flow::snapshot_desktop().ok();
                    Ok::<(usize, Option<DesktopSnapshot>), anyhow::Error>((backup.len(), fresh))
                })
                .await;
            {
                let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
                match res {
                    Ok((n, fresh)) => {
                        if let Some(f) = fresh {
                            g.snapshot = Some(f);
                        }
                        g.status = Some(format!("تمت استعادة الترتيب السابق ({n} أيقونة) ✓"));
                    }
                    Err(e) => g.status = Some(format!("{e}")),
                }
            }
            let _ = cx.update(|cx| {
                let _ = win.update(cx, |_, win, _| win.refresh());
            });
        })
        .detach();
    });

    // 3. Category Tabs & 55 Shape Tiles
    let basic_n = SHAPES.iter().filter(|s| s.category == ShapeCategory::Basic).count();
    let adv_n = SHAPES.iter().filter(|s| s.category == ShapeCategory::Advanced).count();
    let align_n = SHAPES.iter().filter(|s| s.category == ShapeCategory::Alignment).count();
    let cat_tabs = h_flex()
        .gap_1p5()
        .child(pill_btn("iflow-cat-b", p, format!("الأشكال الأساسية ({basic_n})"), st.category == ShapeCategory::Basic, |_, _| {
            STATE.lock().unwrap_or_else(|e| e.into_inner()).category = ShapeCategory::Basic;
        }))
        .child(pill_btn("iflow-cat-a", p, format!("الأشكال المتقدمة ({adv_n})"), st.category == ShapeCategory::Advanced, |_, _| {
            STATE.lock().unwrap_or_else(|e| e.into_inner()).category = ShapeCategory::Advanced;
        }))
        .child(pill_btn("iflow-cat-al", p, format!("المحاذاة السريعة ({align_n})"), st.category == ShapeCategory::Alignment, |_, _| {
            STATE.lock().unwrap_or_else(|e| e.into_inner()).category = ShapeCategory::Alignment;
        }));

    let mut shape_grid = h_flex().w_full().flex_wrap().gap_1p5();
    for (sidx, shape) in SHAPES.iter().filter(|s| s.category == st.category).enumerate() {
        let active = st.shape_id == shape.id;
        let sid = shape.id;
        shape_grid = shape_grid.child(
            div()
                .id(("iflow-sh", sidx))
                .w(px(108.))
                .h(px(46.))
                .px_2()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(2.))
                .rounded(theme::RADIUS_SM)
                .cursor_pointer()
                .border_1()
                .when(active, |d| {
                    d.bg(cyan.opacity(0.18))
                        .border_color(cyan)
                        .text_color(cyan)
                })
                .when(!active, |d| {
                    d.bg(p.content_bg.opacity(0.55))
                        .border_color(p.border)
                        .text_color(p.text)
                        .hover(|s| s.bg(p.hover))
                })
                .child(div().text_sm().child(shape.glyph))
                .child(
                    div()
                        .text_size(px(11.))
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(shape.name_ar),
                )
                .on_click(move |_, w, _| {
                    STATE.lock().unwrap_or_else(|e| e.into_inner()).shape_id = sid;
                    w.refresh();
                }),
        );
    }

    // 4. Layout & Appearance Controls
    let pct_row = |prefix: &'static str, title: &'static str, current: f64, is_width: bool| {
        let mut row = h_flex()
            .gap_1p5()
            .items_center()
            .child(div().w(px(64.)).text_xs().text_color(p.text_secondary).child(title));
        for &val in &[45.0_f64, 62.0, 78.0, 90.0, 100.0] {
            let active = (current - val).abs() < 1.0;
            row = row.child(pill_btn(
                (prefix, val as usize),
                p,
                format!("{}%", val as u32),
                active,
                move |_, _| {
                    let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
                    if is_width {
                        g.params.width_pct = val;
                    } else {
                        g.params.height_pct = val;
                    }
                },
            ));
        }
        row
    };

    let mut rot_row = h_flex()
        .gap_1p5()
        .items_center()
        .flex_wrap()
        .child(div().w(px(64.)).text_xs().text_color(p.text_secondary).child("الدوران"));
    for &deg in &[0.0_f64, 45.0, 90.0, 180.0, 270.0] {
        let active = (st.params.rotation_deg - deg).abs() < 1.0;
        rot_row = rot_row.child(pill_btn(
            ("iflow-rot", deg as usize),
            p,
            format!("{}°", deg as u32),
            active,
            move |_, _| {
                STATE.lock().unwrap_or_else(|e| e.into_inner()).params.rotation_deg = deg;
            },
        ));
    }
    rot_row = rot_row
        .child(pill_btn("iflow-flip-x", p, "عكس أفقي ↔", st.params.flip_x, |_, _| {
            let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
            g.params.flip_x = !g.params.flip_x;
        }))
        .child(pill_btn("iflow-flip-y", p, "عكس رأسي ↕", st.params.flip_y, |_, _| {
            let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
            g.params.flip_y = !g.params.flip_y;
        }));

    // 4b. Dance Icon (Hover Dance — Desktop Icon Toy style with full Amplitude + Speed controls)
    let dancing = icon_flow::is_dancing();
    let cur_dance_style = icon_flow::dance_style();
    let cur_dance_amp = icon_flow::dance_intensity();
    let cur_dance_spd = icon_flow::dance_speed();
    let dance_toggle = action_btn(
        "iflow-dance-toggle",
        p,
        if dancing { L::Square } else { L::Sparkles },
        if dancing { "إيقاف حركة الأيقونات" } else { "تفعيل حركة الأيقونات عند التأشير" },
        if dancing { 2 } else { 1 },
        move |_, _| {
            if icon_flow::is_dancing() {
                icon_flow::stop_dance();
                STATE.lock().unwrap_or_else(|e| e.into_inner()).status =
                    Some("تم إيقاف حركة الأيقونات عند التأشير وإعادتها لثباتها ✓".into());
            } else {
                icon_flow::start_dance();
                STATE.lock().unwrap_or_else(|e| e.into_inner()).status =
                    Some("تم التفعيل! مرّر مؤشر الفأرة فوق أي أيقونة على سطح المكتب لتتحرك بلطف ✨".into());
            }
        },
    );
    let mut dance_styles = h_flex().w_full().flex_wrap().gap_1p5();
    for (didx, &ds) in DanceStyle::ALL.iter().enumerate() {
        dance_styles = dance_styles.child(pill_btn(
            ("iflow-ds", didx),
            p,
            ds.label_ar(),
            cur_dance_style == ds,
            move |_, _| icon_flow::set_dance_style(ds),
        ));
    }
    let dance_amps = h_flex()
        .gap_1p5()
        .flex_wrap()
        .items_center()
        .child(div().w(px(76.)).text_xs().text_color(p.text_secondary).child("مسافة الحركة:"))
        .child(pill_btn("iflow-da-2", p, "خفيف جداً", cur_dance_amp <= 2, |_, _| icon_flow::set_dance_intensity(2)))
        .child(pill_btn("iflow-da-4", p, "ناعم", (3..=5).contains(&cur_dance_amp), |_, _| icon_flow::set_dance_intensity(4)))
        .child(pill_btn("iflow-da-7", p, "متوسط", (6..=8).contains(&cur_dance_amp), |_, _| icon_flow::set_dance_intensity(7)))
        .child(pill_btn("iflow-da-11", p, "واضح", (9..=13).contains(&cur_dance_amp), |_, _| icon_flow::set_dance_intensity(11)))
        .child(pill_btn("iflow-da-16", p, "قوي", cur_dance_amp >= 14, |_, _| icon_flow::set_dance_intensity(16)));

    let dance_speeds = h_flex()
        .gap_1p5()
        .flex_wrap()
        .items_center()
        .child(div().w(px(76.)).text_xs().text_color(p.text_secondary).child("سرعة الحركة:"))
        .child(pill_btn("iflow-sp-1", p, "بطيء جداً", cur_dance_spd == 1, |_, _| icon_flow::set_dance_speed(1)))
        .child(pill_btn("iflow-sp-2", p, "بطيء", cur_dance_spd == 2, |_, _| icon_flow::set_dance_speed(2)))
        .child(pill_btn("iflow-sp-3", p, "متوسط", cur_dance_spd == 3, |_, _| icon_flow::set_dance_speed(3)))
        .child(pill_btn("iflow-sp-4", p, "سريع", cur_dance_spd == 4, |_, _| icon_flow::set_dance_speed(4)))
        .child(pill_btn("iflow-sp-5", p, "سريع جداً", cur_dance_spd == 5, |_, _| icon_flow::set_dance_speed(5)));

    let dance_card = v_flex()
        .w_full()
        .p_3()
        .gap_2()
        .rounded(theme::RADIUS_SM)
        .bg(if dancing { cyan.opacity(0.10) } else { p.content_bg.opacity(0.55) })
        .border_1()
        .border_color(if dancing { cyan.opacity(0.65) } else { p.border })
        .child(
            h_flex()
                .w_full()
                .gap_2()
                .items_center()
                .child(Icon::new(L::Sparkles).size(px(15.)).text_color(if dancing { green } else { cyan }))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(p.text)
                                .child(if dancing {
                                    "رقص الأيقونات عند تمرير الفأرة (مفعّل الآن)"
                                } else {
                                    "رقص الأيقونات عند تمرير الفأرة"
                                }),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(p.text_secondary)
                                .child("عند تمرير مؤشر الفأرة على أي أيقونة في سطح المكتب تتحرك بلطف ثم تعود لمكانها تلقائياً عند الابتعاد عنها."),
                        ),
                )
                .child(dance_toggle),
        )
        .child(dance_styles)
        .child(dance_amps)
        .child(dance_speeds);

    let mut size_row = h_flex()
        .gap_1p5()
        .items_center()
        .flex_wrap()
        .child(div().w(px(82.)).text_xs().text_color(p.text_secondary).child("حجم الأيقونة"));
    for &(sz, lbl) in &[(32, "صغير (32)"), (48, "متوسط (48)"), (64, "كبير (64)"), (96, "ضخم (96)")] {
        let active = (icon_size - sz).abs() <= 4;
        size_row = size_row.child(pill_btn(("iflow-sz", sz as usize), p, lbl, active, move |w, cx| {
            let win = w.window_handle();
            cx.spawn(async move |cx| {
                let res = cx.background_executor().spawn(async move { icon_flow::set_icon_size(sz) }).await;
                {
                    let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
                    match res {
                        Ok(()) => {
                            if let Some(snap) = &mut g.snapshot {
                                snap.icon_size = sz;
                            }
                            g.status = Some(format!("تم تغيير حجم أيقونات سطح المكتب إلى {sz}px ✓"));
                        }
                        Err(e) => g.status = Some(format!("تعذر تغيير الحجم: {e}")),
                    }
                }
                let _ = cx.update(|cx| {
                    let _ = win.update(cx, |_, win, _| win.refresh());
                });
            })
            .detach();
        }));
    }
    size_row = size_row.child(pill_btn(
        "iflow-vis",
        p,
        if icons_visible { "إخفاء أيقونات سطح المكتب" } else { "إظهار أيقونات سطح المكتب" },
        !icons_visible,
        move |w, cx| {
            let target_vis = !icons_visible;
            let win = w.window_handle();
            cx.spawn(async move |cx| {
                let res = cx.background_executor().spawn(async move { icon_flow::set_icons_visible(target_vis) }).await;
                {
                    let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
                    match res {
                        Ok(()) => {
                            if let Some(snap) = &mut g.snapshot {
                                snap.icons_visible = target_vis;
                            }
                            g.status = Some(if target_vis {
                                "تم إظهار أيقونات سطح المكتب ✓".into()
                            } else {
                                "تم إخفاء أيقونات سطح المكتب ✓".into()
                            });
                        }
                        Err(e) => g.status = Some(format!("تعذر التبديل: {e}")),
                    }
                }
                let _ = cx.update(|cx| {
                    let _ = win.update(cx, |_, win, _| win.refresh());
                });
            })
            .detach();
        },
    ));

    // 5. Animation Effects & Options
    let mut anim_effects = h_flex().w_full().flex_wrap().gap_1p5();
    for (eidx, &eff) in AnimEffect::ALL.iter().enumerate() {
        let active = st.anim.effect == eff;
        anim_effects = anim_effects.child(pill_btn(
            ("iflow-eff", eidx),
            p,
            eff.label_ar(),
            active,
            move |_, _| {
                STATE.lock().unwrap_or_else(|e| e.into_inner()).anim.effect = eff;
            },
        ));
    }

    let anim_opts = h_flex()
        .gap_1p5()
        .flex_wrap()
        .child(pill_btn(
            "iflow-spd-slow",
            p,
            "بطيء",
            st.anim.speed < 0.9,
            |_, _| STATE.lock().unwrap_or_else(|e| e.into_inner()).anim.speed = 0.65,
        ))
        .child(pill_btn(
            "iflow-spd-med",
            p,
            "متوسط",
            (0.9..=1.5).contains(&st.anim.speed),
            |_, _| STATE.lock().unwrap_or_else(|e| e.into_inner()).anim.speed = 1.2,
        ))
        .child(pill_btn(
            "iflow-spd-fast",
            p,
            "سريع",
            st.anim.speed > 1.5,
            |_, _| STATE.lock().unwrap_or_else(|e| e.into_inner()).anim.speed = 2.0,
        ))
        .child(pill_btn(
            "iflow-stagger",
            p,
            "تتابع الأيقونات",
            st.anim.stagger,
            |_, _| {
                let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
                g.anim.stagger = !g.anim.stagger;
            },
        ))
        .child(pill_btn(
            "iflow-loop",
            p,
            "حركة مستمرة",
            st.anim.loop_mode,
            |_, _| {
                let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
                g.anim.loop_mode = !g.anim.loop_mode;
            },
        ));

    // 6. Saved Profiles Bar
    let save_prof_btn = action_btn("iflow-save-prof", p, L::Save, "حفظ الترتيب الحالي كملف شخصي", 0, move |w, cx| {
        let win = w.window_handle();
        let shape_id = STATE.lock().unwrap_or_else(|e| e.into_inner()).shape_id;
        let shape_ar = icon_flow::find_shape(shape_id).name_ar;
        cx.spawn(async move |cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    let snap = icon_flow::snapshot_desktop()?;
                    let now = chrono::Local::now().format("%H:%M").to_string();
                    let name = format!("{shape_ar} · {now}");
                    let placements = snap
                        .icons
                        .iter()
                        .map(|i| icon_flow::IconPlacement {
                            key: i.key.clone(),
                            name: i.name.clone(),
                            x: i.x,
                            y: i.y,
                        })
                        .collect();
                    icon_flow::save_profile(SavedProfile {
                        name: name.clone(),
                        shape_id: shape_id.into(),
                        saved_at: now,
                        placements,
                    })?;
                    Ok::<(String, Vec<SavedProfile>), anyhow::Error>((name, icon_flow::load_profiles()))
                })
                .await;
            {
                let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
                match res {
                    Ok((name, list)) => {
                        g.profiles = list;
                        g.status = Some(format!("تم حفظ الترتيب ({name}) ✓"));
                    }
                    Err(e) => g.status = Some(format!("تعذر الحفظ: {e}")),
                }
            }
            let _ = cx.update(|cx| {
                let _ = win.update(cx, |_, win, _| win.refresh());
            });
        })
        .detach();
    });

    let mut profiles_row = h_flex().w_full().flex_wrap().gap_1p5().child(save_prof_btn);
    for (idx, prof) in st.profiles.iter().enumerate() {
        let pname = prof.name.clone();
        let pname_del = prof.name.clone();
        let placements_restore = prof.placements.clone();
        profiles_row = profiles_row.child(
            h_flex()
                .id(("iflow-prof", idx))
                .h(px(28.))
                .px_2()
                .gap_1p5()
                .items_center()
                .rounded(theme::RADIUS_SM)
                .bg(p.content_bg.opacity(0.65))
                .border_1()
                .border_color(p.border)
                .text_xs()
                .child(
                    div()
                        .id(("iflow-prof-go", idx))
                        .cursor_pointer()
                        .text_color(p.text)
                        .hover(|s| s.text_color(cyan))
                        .child(pname.clone())
                        .on_click(move |_, w, cx| {
                            let win = w.window_handle();
                            let pts = placements_restore.clone();
                            let nm = pname.clone();
                            cx.spawn(async move |cx| {
                                let res = cx
                                    .background_executor()
                                    .spawn(async move {
                                        icon_flow::stop_animation();
                                        icon_flow::apply_placements(&pts)
                                    })
                                    .await;
                                {
                                    let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
                                    g.status = Some(match res {
                                        Ok(()) => format!("تمت استعادة الملف الشخصي ({nm}) ✓"),
                                        Err(e) => format!("تعذرت الاستعادة: {e}"),
                                    });
                                }
                                let _ = cx.update(|cx| {
                                    let _ = win.update(cx, |_, win, _| win.refresh());
                                });
                            })
                            .detach();
                        }),
                )
                .child(
                    div()
                        .id(("iflow-prof-del", idx))
                        .cursor_pointer()
                        .text_color(p.text_tertiary)
                        .hover(|s| s.text_color(p.danger))
                        .child("×")
                        .on_click(move |_, w, _| {
                            let _ = icon_flow::delete_profile(&pname_del);
                            let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
                            g.profiles = icon_flow::load_profiles();
                            w.refresh();
                        }),
                ),
        );
    }

    // 7. 100% Built-in Native Barq Desktop Gadgets Panel (14 Pro Gadgets + Auto-Stack + Persistence + 4 Themes)
    let open_all_gads = action_btn("iflow-gad-all", p, L::Sparkles, "تشغيل الأساسية", 1, move |_, cx| {
        desktop_gadgets::open_all(cx);
        STATE.lock().unwrap_or_else(|e| e.into_inner()).status =
            Some("تم تشغيل الأدوات الأساسية وصفّها تلقائياً على الجهة الفارغة من سطح المكتب ✓".into());
    });
    let arrange_gads = action_btn("iflow-gad-arrange", p, L::LayoutGrid, "ترتيب تلقائي", 0, move |_, cx| {
        desktop_gadgets::auto_arrange_all(cx);
        STATE.lock().unwrap_or_else(|e| e.into_inner()).status =
            Some("تمت محاذاة جميع الأدوات تلقائياً بانتظام بعيداً عن أيقونات سطح المكتب ✓".into());
    });
    let close_all_gads = action_btn("iflow-gad-close", p, L::Square, "إغلاق الكل", 2, move |_, cx| {
        desktop_gadgets::close_all(cx);
        STATE.lock().unwrap_or_else(|e| e.into_inner()).status =
            Some("تم إغلاق جميع أدوات سطح المكتب المدمجة ✓".into());
    });

    let cur_gad_scale = desktop_gadgets::global_scale_pct();
    let gad_scale_row = h_flex()
        .gap_1p5()
        .flex_wrap()
        .items_center()
        .child(div().w(px(76.)).text_xs().text_color(p.text_secondary).child("حجم الأدوات:"))
        .child(pill_btn("iflow-gs-65", p, "صغير جداً", cur_gad_scale <= 68, |_, cx| desktop_gadgets::set_global_scale_pct(65, cx)))
        .child(pill_btn("iflow-gs-75", p, "مدمج (افتراضي)", (69..=84).contains(&cur_gad_scale), |_, cx| desktop_gadgets::set_global_scale_pct(75, cx)))
        .child(pill_btn("iflow-gs-95", p, "متوسط", (85..=108).contains(&cur_gad_scale), |_, cx| desktop_gadgets::set_global_scale_pct(95, cx)))
        .child(pill_btn("iflow-gs-120", p, "كبير", (109..=132).contains(&cur_gad_scale), |_, cx| desktop_gadgets::set_global_scale_pct(120, cx)))
        .child(pill_btn("iflow-gs-145", p, "ضخم", cur_gad_scale >= 133, |_, cx| desktop_gadgets::set_global_scale_pct(145, cx)));

    let cur_theme = desktop_gadgets::current_theme();
    let mut gad_theme_row = h_flex()
        .gap_1p5()
        .flex_wrap()
        .items_center()
        .child(div().w(px(76.)).text_xs().text_color(p.text_secondary).child("شكل الأدوات:"));
    for (tidx, &th) in GadgetTheme::ALL.iter().enumerate() {
        gad_theme_row = gad_theme_row.child(pill_btn(
            ("iflow-gt", tidx),
            p,
            th.label_ar(),
            cur_theme == th,
            move |_, cx| desktop_gadgets::set_theme(th, cx),
        ));
    }

    let mut gadgets_grid = h_flex().w_full().flex_wrap().gap_2();
    for (gidx, &kind) in GadgetKind::ALL.iter().enumerate() {
        let on = desktop_gadgets::is_open(kind);
        gadgets_grid = gadgets_grid.child(
            h_flex()
                .id(("iflow-gad-card", gidx))
                .w(px(248.))
                .p_2p5()
                .gap_2()
                .items_center()
                .rounded(theme::RADIUS_SM)
                .cursor_pointer()
                .border_1()
                .when(on, |d| d.bg(cyan.opacity(0.16)).border_color(cyan))
                .when(!on, |d| d.bg(p.content_bg.opacity(0.65)).border_color(p.border).hover(|s| s.bg(p.hover)))
                .child(Icon::new(kind.icon()).size(px(16.)).text_color(if on { green } else { cyan }))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(p.text).child(kind.title_ar()))
                        .child(div().text_size(px(10.)).text_color(p.text_secondary).child(kind.desc_ar())),
                )
                .child(
                    div()
                        .px_1p5()
                        .py(px(2.))
                        .rounded(px(4.))
                        .bg(if on { green.opacity(0.20) } else { p.hover })
                        .text_size(px(10.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(if on { green } else { p.text_secondary })
                        .child(if on { "مفعّل" } else { "تشغيل" }),
                )
                .on_click(move |_, w, cx| {
                    desktop_gadgets::toggle(kind, cx);
                    w.refresh();
                }),
        );
    }

    let gadgets_panel = v_flex()
        .w_full()
        .p_3()
        .gap_2p5()
        .rounded(theme::RADIUS_SM)
        .bg(p.content_bg.opacity(0.50))
        .border_1()
        .border_color(cyan.opacity(0.40))
        .child(
            h_flex()
                .w_full()
                .gap_2()
                .items_center()
                .child(Icon::new(L::LayoutGrid).size(px(16.)).text_color(cyan))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::BOLD)
                                .text_color(p.text)
                                .child("أدوات سطح المكتب المدمجة (15 أداة · 8 ألوان زجاجية · حفظ تلقائي)"),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(p.text_secondary)
                                .child("أدوات ذكية تظهر على سطح المكتب بانتظام بعيداً عن أيقوناتك، وتُحفظ أماكنها وأحجامها تلقائياً عند إعادة تشغيل الجهاز."),
                        ),
                )
                .child(open_all_gads)
                .child(arrange_gads)
                .child(close_all_gads),
        )
        .child(gad_theme_row)
        .child(gad_scale_row)
        .child(gadgets_grid);

    let refresh_btn = action_btn("iflow-refresh", p, L::RefreshCw, "تحديث الأيقونات", 0, move |w, cx| {
        refresh_snapshot_bg(Some(w.window_handle()), cx);
    });

    v_flex()
        .id("barq-icon-flow-studio")
        .w_full()
        .mb_4()
        .p_4()
        .gap_3()
        .rounded(theme::RADIUS)
        .bg(p.card_bg)
        .border_1()
        .border_color(cyan.opacity(0.35))
        // Header
        .child(
            h_flex()
                .w_full()
                .gap_2()
                .items_center()
                .child(Icon::new(L::Sparkles).size(px(18.)).text_color(cyan))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .text_base()
                                .font_weight(FontWeight::BOLD)
                                .text_color(p.text)
                                .child("تشكيل وتحريك أيقونات سطح المكتب"),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(p.text_secondary)
                                .child(if is_real {
                                    format!(
                                        "متصل بسطح المكتب · {} أيقونة · الشكل المختار: {} {} · اضغط أي أيقونة في المعاينة لقفلها",
                                        icons.len(),
                                        current_shape.glyph,
                                        current_shape.name_ar
                                    )
                                } else {
                                    "جارٍ قراءة أيقونات سطح المكتب… اضغط «تحديث الأيقونات» إذا لم تظهر".into()
                                }),
                        ),
                )
                .child(refresh_btn),
        )
        // Live Preview + Actions
        .child(
            v_flex()
                .w_full()
                .gap_2()
                .items_center()
                .child(preview_canvas)
                .when(!st.locked.is_empty(), |d| {
                    d.child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .text_xs()
                            .text_color(amber)
                            .child(format!("أيقونات مقفلة: {}", st.locked.len()))
                            .child(pill_btn("iflow-unlock-all", p, "فتح كل الأقفال", false, |_, _| {
                                STATE.lock().unwrap_or_else(|e| e.into_inner()).locked.clear();
                            })),
                    )
                }),
        )
        // Action Toolbar
        .child(
            h_flex()
                .w_full()
                .flex_wrap()
                .gap_2()
                .child(apply_now)
                .child(animate_now)
                .child(surprise_btn)
                .when(animating, |d| d.child(stop_btn))
                .child(restore_btn),
        )
        // Dance Icon (Hover Dance) Card
        .child(dance_card)
        // Status banner
        .when_some(st.status.clone(), |d, msg| {
            d.child(
                div()
                    .w_full()
                    .px_2p5()
                    .py_1p5()
                    .rounded(theme::RADIUS_SM)
                    .bg(green.opacity(0.12))
                    .border_1()
                    .border_color(green.opacity(0.35))
                    .text_xs()
                    .text_color(p.text)
                    .child(msg),
            )
        })
        // Shape Picker
        .child(cat_tabs)
        .child(shape_grid)
        // Geometry & Size Controls
        .child(
            v_flex()
                .w_full()
                .gap_2()
                .pt_2()
                .border_t_1()
                .border_color(p.border)
                .child(pct_row("iflow-w", "العرض", st.params.width_pct, true))
                .child(pct_row("iflow-h", "الارتفاع", st.params.height_pct, false))
                .child(rot_row)
                .child(size_row),
        )
        // Animation Controls
        .child(
            v_flex()
                .w_full()
                .gap_1p5()
                .pt_2()
                .border_t_1()
                .border_color(p.border)
                .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(p.text_secondary).child("تأثيرات الحركة الانسيابية"))
                .child(anim_effects)
                .child(anim_opts),
        )
        // Profiles
        .child(
            v_flex()
                .w_full()
                .gap_1p5()
                .pt_2()
                .border_t_1()
                .border_color(p.border)
                .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(p.text_secondary).child("الملفات الشخصية (الترتيبات المحفوظة)"))
                .child(profiles_row),
        )
        // Desktop Gadgets (8GadgetPack)
        .child(gadgets_panel)
        .into_any_element()
}

#[derive(Clone)]
struct FlowView {
    snapshot: Option<DesktopSnapshot>,
    category: ShapeCategory,
    shape_id: &'static str,
    params: LayoutParams,
    anim: AnimConfig,
    locked: HashSet<String>,
    profiles: Vec<SavedProfile>,
    status: Option<String>,
}

impl FlowUiState {
    fn clone_view(&self) -> FlowView {
        FlowView {
            snapshot: self.snapshot.clone(),
            category: self.category,
            shape_id: self.shape_id,
            params: self.params,
            anim: self.anim,
            locked: self.locked.clone(),
            profiles: self.profiles.clone(),
            status: self.status.clone(),
        }
    }
}
