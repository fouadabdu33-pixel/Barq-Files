//! A running copy, move or delete where the user looks: a strip in the status bar, a floating
//! card at the corner of the content, and the ring and pulse on the Status Center button.
//! The rules (what is shown, when, in which order, what gives way) are in
//! `rf_core::transfer`; this file only draws them.
//!
//! Nothing here draws a path. The ring is a small set of pictures of arcs made once (a 64 px
//! square is 16 KB; the window never allocates the toolkit's window-sized path textures for it),
//! the chart of the last minute is boxes, the bars are boxes.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use gpui_kit::assets::IconName as L;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rf_core::format;
use rf_core::transfer::{self as xfer, Outcome, Ring, Stage, Strip};
use rf_win::fastcopy::Resolve;

use crate::settings::TransferProgress;
use crate::status_center::{OpPhase, OpView, Ops, RingState};
use crate::t;
use crate::theme::{self, Palette};

/// "45,3 MB/sn" in the app's own size formatting.
pub(crate) fn speed_text(bytes_per_sec: f64) -> String {
    format!("{}/{}", format::size(bytes_per_sec as u64), t!("sn"))
}

/// "~34 sn kaldı".
fn eta_text(secs: f64) -> String {
    crate::status_center::time_left(secs as f32)
}

/// "3,2 GB / 8,1 GB".
fn bytes_text((done, total): (u64, u64)) -> String {
    format!("{} / {}", format::size(done), format::size(total))
}

// ---------------------------------------------------------------------------------------------
// Where the progress is shown
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Surface {
    Strip,
    Card,
    /// Only the Status Center (and the button's ring).
    Nothing,
}

/// The setting, made real: a strip needs a status bar to sit in, so when the user turned the
/// status bar off the card stands in for it; a file dialog of another program (`picker`) gets
/// neither.
pub(crate) fn surface(mode: TransferProgress, status_bar_on: bool, picker: bool) -> Surface {
    if picker {
        return Surface::Nothing;
    }
    match mode {
        TransferProgress::StatusBar if status_bar_on => Surface::Strip,
        TransferProgress::StatusBar | TransferProgress::FloatingCard => Surface::Card,
        TransferProgress::StatusCenter => Surface::Nothing,
    }
}

/// Whether a conflict question opens its dialog at once. With a strip or a card in the
/// window the work started from the question is on them. The dialog opens only from the
/// choose button there. Work started on the desktop has no strip or card to ask on. The
/// same holds for the Status Center setting and for work with no asking window at all.
pub(crate) fn question_in_dialog(mode: TransferProgress, asking_window: bool) -> bool {
    mode == TransferProgress::StatusCenter || !asking_window
}

// ---------------------------------------------------------------------------------------------
// The ring and the pulse on the Status Center button
// ---------------------------------------------------------------------------------------------

/// Side of a ring picture in pixels (the button is 32 logical pixels: twice that for sharp edges).
const RING_PX: usize = 64;

type RingKey = (u32, u8, u8);

/// Pictures kept at most; past it the cache starts over.
const RING_CACHE_MAX: usize = 300;

/// The ring pictures made so far, and the ones given up that the toolkit has yet to be told about.
#[derive(Default)]
struct RingCache {
    pictures: HashMap<RingKey, Arc<RenderImage>>,
    /// Dropping an `Arc` is not enough: GPUI keeps an uploaded picture in each window's sprite
    /// atlas until `drop_image` (see `release_retired`).
    retired: Vec<Arc<RenderImage>>,
}

impl RingCache {
    fn get(&mut self, key: RingKey, max: usize, make: impl FnOnce() -> Arc<RenderImage>) -> Arc<RenderImage> {
        if self.pictures.len() >= max && !self.pictures.contains_key(&key) {
            self.retired.extend(self.pictures.drain().map(|(_, v)| v));
        }
        self.pictures.entry(key).or_insert_with(make).clone()
    }
}

static RING_PICTURES: LazyLock<Mutex<RingCache>> = LazyLock::new(Default::default);

/// Gives the toolkit back the ring pictures the cache gave up (after a long session with many
/// accent colours). Called from where an operation begins and ends, which have an `App`; the
/// drop runs after the current update because a window being updated is out of the app's list
/// for a moment (as `image_cache.rs` does).
pub(crate) fn release_retired(cx: &mut App) {
    let old = std::mem::take(&mut RING_PICTURES.lock().unwrap_or_else(|e| e.into_inner()).retired);
    if old.is_empty() {
        return;
    }
    cx.defer(move |cx| {
        for img in old {
            cx.drop_image(img, None);
        }
    });
}

/// The picture of an arc in a colour, made the first time it is asked for. A user sees at
/// most the 40 lengths of one colour plus the 40 positions of the turning arc, about 1.3 MB for
/// a long copy; the cache starts over at [`RING_CACHE_MAX`] pictures (several colours) so it cannot grow.
fn ring_picture(color: Hsla, start: usize, sweep: usize) -> Arc<RenderImage> {
    let c: Rgba = color.into();
    let ch = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    let (r, g, b) = (ch(c.r), ch(c.g), ch(c.b));
    let key = ((u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b), start as u8, sweep as u8);
    let mut cache = RING_PICTURES.lock().unwrap_or_else(|e| e.into_inner());
    cache.get(key, RING_CACHE_MAX, || {
        let coverage = xfer::ring_coverage(RING_PX, 3.0, 4.0, start, sweep);
        // GPUI wants straight-alpha BGRA
        let mut px = Vec::with_capacity(RING_PX * RING_PX * 4);
        for a in coverage {
            px.extend_from_slice(&[b, g, r, a]);
        }
        let buf = image::RgbaImage::from_raw(RING_PX as u32, RING_PX as u32, px).expect("size matches");
        Arc::new(RenderImage::new(vec![image::Frame::new(buf)]))
    })
}

fn ring_img(color: Hsla, start: usize, sweep: usize) -> Img {
    img(ring_picture(color, start, sweep)).size_full()
}

/// The ring around the button's icon (`None` when nothing runs and nothing is fading).
pub(crate) fn ring_layer(st: &RingState, accent: Hsla, track: Hsla, animate: bool) -> Option<AnyElement> {
    let layer = || div().absolute().inset_0();
    let track_layer = || layer().opacity(0.2).child(ring_img(track, 0, xfer::RING_STEPS));
    match xfer::ring(st.running, st.fraction, st.since_end_ms, animate, 0) {
        Ring::None => None,
        Ring::Track => Some(track_layer().into_any_element()),
        Ring::Arc { steps, .. } => match st.since_end_ms {
            // closed and fading: an animation of a fixed length that starts when the fade is first drawn (under the
            // run's id, so a redraw does not restart it). The length must not depend on how old the fade is: the
            // toolkit reads the length afresh each frame but keeps the start, so a length that shrinks with the
            // age would be fed back into the fade and run it far too fast.
            Some(_) => Some(
                layer()
                    .child(ring_img(accent, 0, steps))
                    .with_animation(("sc-ring-fade", st.end_epoch as usize), Animation::new(Duration::from_millis(xfer::RING_FADE_MS)), |el, t| el.opacity(xfer::fade_alpha(t)))
                    .into_any_element(),
            ),
            None => Some(layer().child(track_layer()).child(ring_img(accent, 0, steps)).into_any_element()),
        },
        // the arc has RING_STEPS positions: more redraws than that would only make the whole window
        // redraw at the monitor's rate for as long as the total stays unknown
        Ring::Spin { .. } => Some(
            layer()
                .child(track_layer())
                .child(layer().with_animation(
                    "sc-ring-spin",
                    Animation::new(Duration::from_millis(xfer::SPIN_MS)).repeat().with_max_fps(xfer::SPIN_FPS),
                    move |el, t| {
                        let start = ((t * xfer::RING_STEPS as f32) as usize) % xfer::RING_STEPS;
                        el.child(ring_img(accent, start, xfer::SPIN_SWEEP))
                    },
                ))
                .into_any_element(),
        ),
    }
}

/// The short attention pulse when an operation starts and when everything has finished: a
/// frame that grows out of the button and fades. Not with animations off.
pub(crate) fn pulse_layer(st: &RingState, color: Hsla, animate: bool) -> Option<AnyElement> {
    if !animate {
        return None;
    }
    // (the age is not used: the animation has the pulse's own fixed length and starts when it is first drawn)
    let (n, _age) = st.pulse?;
    Some(
        div()
            .absolute()
            .inset_0()
            .child(
                div()
                    .absolute()
                    .rounded(theme::RADIUS_SM)
                    .border_2()
                    .border_color(color)
                    .with_animation(("sc-pulse-ev", n as usize), Animation::new(Duration::from_millis(xfer::PULSE_MS)), move |el, t| {
                        // (the growth is eased inside `pulse_at`)
                        let (grow, alpha) = xfer::pulse_at(t);
                        let out = px(-7.0 * grow);
                        el.top(out).left(out).right(out).bottom(out).opacity(alpha)
                    }),
            )
            .into_any_element(),
    )
}

// ---------------------------------------------------------------------------------------------
// Small parts
// ---------------------------------------------------------------------------------------------

fn bar(p: &Palette, frac: Option<f32>, color: Hsla, w: Option<f32>) -> Div {
    // an unknown total (git, network): a short segment, as the Status Center draws it
    let f = frac.map_or(0.15, |f| f.max(0.02));
    div()
        .h(px(4.))
        .when_some(w, |d, w| d.w(px(w)))
        .when(w.is_none(), |d| d.w_full())
        .flex_shrink_0()
        .rounded_full()
        .bg(p.pressed)
        .child(div().h_full().rounded_full().bg(color).w(relative(f)))
}

fn icon_button(id: impl Into<ElementId>, p: &Palette, icon: L, tip: &'static str, on_click: impl Fn(&mut Window, &mut App) + 'static) -> AnyElement {
    div()
        .id(id)
        .size(px(22.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded(theme::RADIUS_SM)
        .text_color(p.text_secondary)
        .cursor_pointer()
        .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(tip).build(w, cx))
        .hover(|s| s.bg(p.pressed).text_color(p.text))
        .child(Icon::new(icon).size(px(12.)))
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            on_click(window, cx)
        })
        .into_any_element()
}

fn text_button(id: impl Into<ElementId>, p: &Palette, label: impl Into<SharedString>, primary: bool, on_click: impl Fn(&mut Window, &mut App) + 'static) -> AnyElement {
    div()
        .id(id)
        .h(px(22.))
        .px_2()
        .flex_shrink_0()
        .flex()
        .items_center()
        .rounded(theme::RADIUS_SM)
        .text_xs()
        .cursor_pointer()
        .when(primary, |d| d.bg(p.accent).text_color(p.accent_text).hover(|s| s.opacity(0.9)))
        .when(!primary, |d| d.text_color(p.text).border_1().border_color(p.border).hover(|s| s.bg(p.hover)).active(|s| s.bg(p.pressed)))
        .child(label.into())
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            on_click(window, cx)
        })
        .into_any_element()
}

fn open_center(ops: &Entity<Ops>, window: &mut Window, cx: &mut App) {
    let owner = window.window_handle();
    ops.update(cx, |o, cx| o.show_center(owner, cx));
}

/// The three answers the Status Center's dialog gives for everything, and its "choose for each".
fn answer_buttons(ops: &Entity<Ops>, p: &Palette, v: &OpView) -> Vec<AnyElement> {
    let id = v.id;
    let ans = |name: &'static str, label: &'static str, r: Resolve, primary: bool| {
        let ops = ops.clone();
        text_button((name, id as usize), p, label, primary, move |_, cx| ops.update(cx, |o, cx| o.answer(id, r.clone(), cx)))
    };
    let one = v.question == Some(1);
    let mut v_out = vec![
        ans("q-replace", t!("Değiştir"), Resolve::Replace, false),
        ans("q-skip", t!("Atla"), Resolve::Skip, false),
        ans("q-both", t!("İkisini de tut"), Resolve::KeepBoth, true),
    ];
    // one item only: keep both, the arriving one under a name the user types (discussion 1194)
    if one {
        let ops2 = ops.clone();
        v_out.push(text_button(("q-as", id as usize), p, t!("Başka adla…"), false, move |window, cx| ask_name_for(&ops2, id, window, cx)));
    }
    v_out.extend([
        // the full list is the dialog's: opened here, in the window the click is in
        text_button(("q-each", id as usize), p, t!("Seç…"), false, {
            let ops = ops.clone();
            move |window, cx| {
                let w = window.window_handle();
                ops.update(cx, |o, cx| o.choose_each(id, w, cx))
            }
        }),
    ]);
    v_out
}

/// "Başka adla…": the name of the item already there, filled in to be changed; the arriving item is kept beside it under the name
/// given. A name that is not allowed or is taken is said in the dialog, which stays open.
fn ask_name_for(ops: &Entity<Ops>, id: u64, window: &mut Window, cx: &mut App) {
    let Some(there) = ops.read(cx).single_conflict(id) else { return };
    let dir = there.parent().map(std::path::Path::to_path_buf).unwrap_or_default();
    let name = there.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let ops = ops.clone();
    crate::prompt::show(
        t!("Başka adla"),
        None,
        Some((name, String::new())),
        vec![
            crate::prompt::Button::new(t!("Tamam"), crate::prompt::Kind::Primary, move |typed, _, cx| {
                let typed = typed.unwrap_or_default().trim().to_string();
                rf_core::rename::validate(&typed).map_err(|e| e.to_string())?;
                if std::fs::symlink_metadata(dir.join(&typed)).is_ok() {
                    return Err(t!("Bu adda bir öğe zaten var. Başka bir ad deneyin.").to_string());
                }
                ops.update(cx, |o, cx| o.answer(id, Resolve::As(typed), cx));
                Ok(())
            }),
            crate::prompt::Button::cancel(),
        ],
        window,
        cx,
    );
}

fn question_text(v: &OpView) -> String {
    format!("{} ({})", t!("Hedefte aynı adlı öğeler var"), v.question.unwrap_or(0))
}

fn failure_text(v: &OpView) -> String {
    match &v.phase {
        OpPhase::Failed(e) => format!("{} {}", t!("Hata:"), crate::i18n::td(e)),
        _ => String::new(),
    }
}

// ---------------------------------------------------------------------------------------------
// The status bar's strip
// ---------------------------------------------------------------------------------------------

/// What the strip would show now (the window shows its status bar for it even on Home).
pub(crate) fn strip_due(ops: &Entity<Ops>, cx: &App) -> bool {
    let views = ops.read(cx).views();
    let briefs: Vec<xfer::Brief> = views.iter().map(|v| v.brief).collect();
    xfer::strip_pick(&briefs) != Strip::Nothing
}

/// The strip for the newest running operation (or a question, or an unseen failure), `avail`
/// pixels wide: the middle of the status bar.
pub(crate) fn strip(ops: &Entity<Ops>, p: &Palette, avail: f32, cx: &App) -> Option<AnyElement> {
    let views = ops.read(cx).views();
    let briefs: Vec<xfer::Brief> = views.iter().map(|v| v.brief).collect();
    let (v, others) = match xfer::strip_pick(&briefs) {
        Strip::Nothing => return None,
        Strip::Failed { index } => (&views[index], 0),
        Strip::Running { index, others } => (&views[index], others),
    };
    let fit = xfer::strip_fit(avail, others);
    let id = v.id;
    // (clipped: the room is an estimate of what the rest of the status bar leaves, and a wrong guess must cut the strip, not overlap its neighbours)
    let frame = h_flex().id("transfer-strip").h(px(24.)).flex_1().min_w_0().overflow_hidden().mx_3().gap(px(6.)).items_center().text_xs().text_color(p.text_secondary);
    let center = {
        let ops = ops.clone();
        move |_: &ClickEvent, window: &mut Window, cx: &mut App| open_center(&ops, window, cx)
    };
    let main = || {
        h_flex()
            .id("transfer-strip-main")
            .h_full()
            .flex_1()
            .min_w_0()
            .px_2()
            .gap(px(10.))
            .items_center()
            .rounded(theme::RADIUS_SM)
            .cursor_pointer()
            .hover(|s| s.bg(p.hover))
            .tooltip(|w, cx| gpui_kit::component::tooltip::Tooltip::new(t!("Durum Merkezi")).build(w, cx))
            .on_click(center.clone())
    };
    let words = |s: String, color: Hsla| div().flex_1().min_w_0().overflow_hidden().text_ellipsis().whitespace_nowrap().text_color(color).child(s);

    // a failure nobody has looked at
    if matches!(v.phase, OpPhase::Failed(_)) {
        let dismiss = {
            let ops = ops.clone();
            icon_button(("strip-dismiss", id as usize), p, L::X, t!("Kapat"), move |_, cx| ops.update(cx, |o, cx| o.dismiss(id, cx)))
        };
        return Some(
            frame
                .child(
                    main()
                        .child(Icon::new(L::CircleAlert).size(px(14.)).text_color(p.danger))
                        .child(words(failure_text(v), p.text)),
                )
                .child(dismiss)
                .into_any_element(),
        );
    }

    // the copy waits for an answer
    if v.question.is_some() {
        let cancel = {
            let ops = ops.clone();
            icon_button(("strip-cancel", id as usize), p, L::X, t!("İptal"), move |_, cx| ops.update(cx, |o, cx| o.cancel_op(id, cx)))
        };
        // the copy stands still until this is answered: an accent-tinted bar, not a status line like the others (issue 95: the
        // question went unseen and the copy "would not begin")
        return Some(
            frame
                .bg(p.accent.opacity(0.14))
                .border_1()
                .border_color(p.accent.opacity(0.45))
                .rounded(theme::RADIUS_SM)
                .child(
                    main()
                        .child(Icon::new(L::CircleAlert).size(px(14.)).text_color(p.accent))
                        .child(words(question_text(v), p.text)),
                )
                .children(answer_buttons(ops, p, v))
                .child(cancel)
                .into_any_element(),
        );
    }

    let accent = if v.paused { p.text_tertiary } else { p.accent };
    let pct = v.frac.map(|f| crate::i18n::pct(f * 100.0)).unwrap_or_default();
    let speed = v.pace.speed.filter(|s| *s >= 1.0 && fit.speed).map(speed_text);
    let eta = v.pace.eta_secs.filter(|_| fit.eta).map(eta_text);
    let text = if v.paused { format!("{} · {}", v.words, t!("Duraklatıldı")) } else { v.words.clone() };
    let pause = {
        let ops = ops.clone();
        icon_button(
            ("strip-pause", id as usize),
            p,
            if v.paused { L::Play } else { L::Pause },
            if v.paused { t!("Devam et") } else { t!("Duraklat") },
            move |_, cx| ops.update(cx, |o, cx| o.toggle_pause(id, cx)),
        )
    };
    let cancel = {
        let ops = ops.clone();
        icon_button(("strip-cancel", id as usize), p, L::X, t!("İptal"), move |_, cx| ops.update(cx, |o, cx| o.cancel_op(id, cx)))
    };
    let chip = {
        let ops = ops.clone();
        div()
            .id("strip-more")
            .h(px(18.))
            .min_w(px(26.))
            .px_1p5()
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .bg(p.accent)
            .text_color(p.accent_text)
            .font_weight(FontWeight::SEMIBOLD)
            .cursor_pointer()
            .hover(|s| s.opacity(0.9))
            .tooltip(|w, cx| gpui_kit::component::tooltip::Tooltip::new(t!("Durum Merkezi")).build(w, cx))
            .child(format!("+{others}"))
            .on_click(move |_, window, cx| {
                cx.stop_propagation();
                open_center(&ops, window, cx)
            })
            .into_any_element()
    };
    Some(
        frame
            .child(
                main()
                    .when(fit.text, |d| d.child(words(text, p.text)))
                    .child(bar(p, v.frac, accent, Some(96.)))
                    .child(div().w(px(36.)).flex_shrink_0().text_right().text_color(p.text).child(pct))
                    // (fixed widths: the speed and the time change every moment, and the strip must not shake)
                    .children(speed.map(|s| div().w(px(xfer::SPEED_W)).flex_shrink_0().text_right().whitespace_nowrap().child(s)))
                    .children(eta.map(|s| div().w(px(xfer::ETA_W)).flex_shrink_0().whitespace_nowrap().overflow_hidden().text_ellipsis().child(s))),
            )
            .when(fit.buttons, |d| d.child(pause).child(cancel))
            .when(fit.chip, |d| d.child(chip))
            .into_any_element(),
    )
}

// ---------------------------------------------------------------------------------------------
// The floating card
// ---------------------------------------------------------------------------------------------

const CARD_W: f32 = 560.0;

/// Thick TeraCopy-style progress bar (`10px` tall).
fn teracopy_bar(p: &Palette, frac: Option<f32>, color: Hsla) -> Div {
    let f = frac.map_or(0.15, |f| f.clamp(0.02, 1.0));
    div()
        .h(px(10.))
        .w_full()
        .flex_shrink_0()
        .rounded(px(5.))
        .bg(p.pressed)
        .overflow_hidden()
        .child(div().h_full().rounded(px(5.)).bg(color).w(relative(f)))
}

/// Prominent TeraCopy-style action button with icon + label.
fn action_button(
    id: impl Into<ElementId>,
    p: &Palette,
    icon: L,
    label: &'static str,
    danger: bool,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    div()
        .id(id)
        .h(px(26.))
        .px_2p5()
        .gap_1p5()
        .flex_shrink_0()
        .flex()
        .items_center()
        .rounded(theme::RADIUS_SM)
        .text_xs()
        .font_weight(FontWeight::MEDIUM)
        .cursor_pointer()
        .border_1()
        .when(danger, |d| {
            d.border_color(p.danger.opacity(0.45))
                .bg(p.danger.opacity(0.10))
                .text_color(p.danger)
                .hover(|s| s.bg(p.danger.opacity(0.20)))
        })
        .when(!danger, |d| {
            d.border_color(p.border)
                .bg(p.content_bg.opacity(0.65))
                .text_color(p.text)
                .hover(|s| s.bg(p.hover))
                .active(|s| s.bg(p.pressed))
        })
        .child(Icon::new(icon).size(px(12.)))
        .child(label)
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            on_click(window, cx)
        })
        .into_any_element()
}

/// One metric cell inside the TeraCopy stats strip.
fn stat_cell(p: &Palette, label: &'static str, value: String) -> Div {
    v_flex()
        .flex_1()
        .min_w_0()
        .gap(px(1.))
        .child(div().text_size(px(10.)).text_color(p.text_tertiary).whitespace_nowrap().child(label))
        .child(
            div()
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.text)
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .child(value),
        )
}

/// The cards at the bottom right corner of the content, `bottom` pixels above its lower edge
/// (above the status bar). `None` when no card is due.
pub(crate) fn cards(ops: &Entity<Ops>, p: &Palette, bottom: f32, cx: &App) -> Option<AnyElement> {
    let views = ops.read(cx).views();
    let stages: Vec<(u64, Stage)> = views.iter().map(|v| (v.id, v.stage)).collect();
    let stack = xfer::stack(&stages);
    if stack.shown.is_empty() {
        return None;
    }
    let animate = crate::settings::animations();
    let mut col = v_flex().id("transfer-cards").absolute().right(px(16.)).bottom(px(bottom)).w(px(CARD_W)).gap_2().items_end();
    if stack.more > 0 {
        let ops = ops.clone();
        col = col.child(
            div()
                .id("cards-more")
                .h(px(22.))
                .px_2()
                .flex()
                .items_center()
                .rounded_full()
                .bg(p.accent)
                .text_color(p.accent_text)
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .cursor_pointer()
                .tooltip(|w, cx| gpui_kit::component::tooltip::Tooltip::new(t!("Durum Merkezi")).build(w, cx))
                .child(format!("+{}", stack.more))
                .on_click(move |_, window, cx| open_center(&ops, window, cx)),
        );
    }
    for id in &stack.shown {
        let Some(v) = views.iter().find(|v| v.id == *id) else { continue };
        let card = card(ops, p, v);
        col = col.child(if animate {
            // slides up and fades in once (the id is the operation's, so a redraw does not restart it)
            card.with_animation(("card-in", v.id as usize), Animation::new(Duration::from_millis(220)).with_easing(ease_out_quint()), |el, t| el.opacity(t).mb(px(-10. * (1. - t)))).into_any_element()
        } else {
            card.into_any_element()
        });
    }
    Some(col.into_any_element())
}

fn card(ops: &Entity<Ops>, p: &Palette, v: &OpView) -> Stateful<Div> {
    let id = v.id as usize;
    let shell = v_flex()
        .id(("card", id))
        .w(px(CARD_W))
        .p_3()
        .gap_2()
        .rounded(theme::RADIUS)
        .bg(p.card_bg)
        .border_1()
        .border_color(p.border)
        .shadow_lg()
        // the list behind must not take a click that lands on the card
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
        .text_color(p.text);
    let title = |icon: L, color: Hsla, text: String| {
        h_flex()
            .gap_2()
            .items_center()
            .child(Icon::new(icon).size(px(15.)).text_color(color))
            .child(div().flex_1().min_w_0().overflow_hidden().text_ellipsis().whitespace_nowrap().text_sm().font_weight(FontWeight::SEMIBOLD).child(text))
    };
    let dismiss = {
        let ops = ops.clone();
        let vid = v.id;
        icon_button(("card-dismiss", id), p, L::X, t!("Kapat"), move |_, cx| ops.update(cx, |o, cx| o.dismiss(vid, cx)))
    };
    let cancel_icon = {
        let ops = ops.clone();
        let vid = v.id;
        icon_button(("card-cancel", id), p, L::X, t!("İptal"), move |_, cx| ops.update(cx, |o, cx| o.cancel_op(vid, cx)))
    };
    let green: Hsla = gpui_kit::rgb(0x30D158).into();
    match v.stage {
        Stage::Result(Outcome::Failed) => {
            let details = {
                let ops = ops.clone();
                text_button(("card-details", id), p, t!("Ayrıntılar"), false, move |window, cx| open_center(&ops, window, cx))
            };
            shell
                .child(h_flex().gap_2().items_center().child(div().flex_1().min_w_0().child(title(L::CircleAlert, p.danger, v.title.clone()))).child(dismiss))
                .child(teracopy_bar(p, v.frac, p.danger))
                .child(div().text_xs().text_color(p.danger).child(failure_text(v)))
                .children(teracopy_file_list(ops, p, v, false))
                .child(h_flex().gap_2().items_center().child(details).child(div().flex_1()))
        }
        Stage::Result(Outcome::Done) => {
            let open = v.open_dest.clone().map(|dir| {
                text_button(("card-open", id), p, t!("Hedefi aç"), true, move |_, cx| {
                    // (after this window's own update: see `workspace::show_in_folder_from`)
                    let dir = dir.clone();
                    cx.defer(move |cx| crate::workspace::route_ipc(dir.to_string_lossy().into_owned(), cx));
                })
            });
            let undo = v.can_undo.then(|| {
                let ops = ops.clone();
                let vid = v.id;
                text_button(("card-undo", id), p, t!("Geri al"), false, move |_, cx| {
                    crate::undo::undo(cx);
                    ops.update(cx, |o, cx| o.dismiss(vid, cx));
                })
            });
            // a button the operation brought itself (the folder organizer's "Geri al")
            let own = v.action.clone().map(|(label, run)| text_button(("card-act", id), p, label, false, move |_, cx| run(cx)));
            let done_summary = if let Some(b) = v.bytes {
                format!("{} · {}", t!("Tamamlandı"), format::size(b.1))
            } else {
                t!("Tamamlandı").to_string()
            };
            shell
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(div().flex_1().min_w_0().child(title(L::CircleCheck, green, v.title.clone())))
                        .child(div().text_sm().font_weight(FontWeight::BOLD).text_color(green).child("100%"))
                        .child(dismiss),
                )
                .child(teracopy_bar(p, Some(1.0), green))
                .child(div().text_xs().text_color(p.text_secondary).child(done_summary))
                .children(teracopy_file_list(ops, p, v, false))
                .child(h_flex().gap_2().items_center().children(open).children(undo).children(own).child(div().flex_1()))
        }
        Stage::Result(Outcome::Cancelled) => shell
            .child(h_flex().gap_2().items_center().child(div().flex_1().min_w_0().child(title(L::CircleSlash, p.text_secondary, v.title.clone()))).child(dismiss))
            .child(div().text_xs().text_color(p.text_secondary).child(t!("İptal edildi")))
            .children(teracopy_file_list(ops, p, v, false)),
        Stage::Asking => shell
            .child(h_flex().gap_2().items_center().child(div().flex_1().min_w_0().child(title(L::CircleAlert, p.accent, v.title.clone()))).child(cancel_icon))
            .child(
                div()
                    .p_2()
                    .rounded(theme::RADIUS_SM)
                    .bg(p.accent.opacity(0.12))
                    .border_1()
                    .border_color(p.accent.opacity(0.35))
                    .text_xs()
                    .text_color(p.text)
                    .child(question_text(v)),
            )
            .child(h_flex().gap_2().flex_wrap().children(answer_buttons(ops, p, v)))
            .children(teracopy_file_list(ops, p, v, false)),
        _ => running_card(ops, p, v, shell, cancel_icon),
    }
}

fn running_card(ops: &Entity<Ops>, p: &Palette, v: &OpView, shell: Stateful<Div>, cancel_icon: AnyElement) -> Stateful<Div> {
    let id = v.id as usize;
    let vid = v.id;
    let green: Hsla = gpui_kit::rgb(0x30D158).into();
    let amber: Hsla = gpui_kit::rgb(0xF59E0B).into();
    let bar_color = if v.paused { amber } else { green };
    let fold = {
        let ops = ops.clone();
        icon_button(("card-fold", id), p, if v.collapsed { L::ChevronUp } else { L::ChevronDown }, if v.collapsed { t!("Genişlet") } else { t!("Küçült") }, move |_, cx| {
            ops.update(cx, |o, cx| o.toggle_collapsed(vid, cx))
        })
    };
    let pause_btn = {
        let ops = ops.clone();
        action_button(
            ("card-pause", id),
            p,
            if v.paused { L::Play } else { L::Pause },
            if v.paused { t!("Devam et") } else { t!("Duraklat") },
            false,
            move |_, cx| ops.update(cx, |o, cx| o.toggle_pause(vid, cx)),
        )
    };
    let cancel_btn = {
        let ops = ops.clone();
        action_button(("card-cancel-btn", id), p, L::X, t!("İptal"), true, move |_, cx| {
            ops.update(cx, |o, cx| o.cancel_op(vid, cx))
        })
    };
    let pct = v.frac.map(|f| crate::i18n::pct(f * 100.0)).unwrap_or_else(|| "0%".into());
    let speed = v.pace.speed.filter(|s| *s >= 1.0).map(speed_text);
    let eta = v.pace.eta_secs.map(eta_text);

    // folded to one compact TeraCopy bar
    if v.collapsed {
        let pace = [Some(pct), speed, eta].into_iter().flatten().collect::<Vec<_>>().join(" · ");
        let pace = if v.paused { t!("Duraklatıldı").to_string() } else { pace };
        return shell
            .p_2()
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(Icon::new(L::LoaderCircle).size(px(14.)).text_color(bar_color))
                    .child(div().flex_1().min_w_0().overflow_hidden().text_ellipsis().whitespace_nowrap().text_xs().text_color(p.text).child(pace))
                    .child(bar(p, v.frac, bar_color, Some(80.)))
                    .child(fold)
                    .child(cancel_icon),
            );
    }

    let current = v.current.clone().map(|c| crate::rtl::display_text(&xfer::middle_truncate(&c, 64)));
    let totals = v.bytes.map(bytes_text).unwrap_or_else(|| "—".into());
    let speed_val = if v.paused { t!("Duraklatıldı").to_string() } else { speed.unwrap_or_else(|| "—".into()) };
    let eta_val = if v.paused { "—".into() } else { eta.unwrap_or_else(|| "—".into()) };
    let files_val = if v.total > 0 {
        format!("{} / {}", v.done, v.total)
    } else if !v.file_log.is_empty() {
        format!("{}", v.file_log.len())
    } else {
        "—".into()
    };

    let bars = (!v.bars.is_empty()).then(|| {
        h_flex().h(px(22.)).gap(px(2.)).items_end().children(v.bars.iter().map(|b| {
            div().w(px(4.)).h(px(22. * b.max(0.08))).rounded(px(1.5)).bg(bar_color).opacity(0.35 + 0.65 * b)
        }))
    });

    // TeraCopy-style stats bar (Speed · Size · Files · Time left)
    let stats_strip = h_flex()
        .w_full()
        .gap_3()
        .px_2p5()
        .py_1p5()
        .rounded(theme::RADIUS_SM)
        .bg(p.content_bg.opacity(0.55))
        .border_1()
        .border_color(p.border.opacity(0.75))
        .child(stat_cell(p, t!("Hız"), speed_val))
        .child(stat_cell(p, t!("Boyut"), totals))
        .child(stat_cell(p, t!("Dosyalar"), files_val))
        .child(stat_cell(p, t!("Durum"), eta_val));

    shell
        // 1. TeraCopy Header: icon + Source -> Dest + large percentage + fold
        .child(
            h_flex()
                .gap_2()
                .items_center()
                .child(Icon::new(L::LoaderCircle).size(px(15.)).text_color(bar_color))
                .child(div().flex_1().min_w_0().overflow_hidden().text_ellipsis().whitespace_nowrap().text_sm().font_weight(FontWeight::SEMIBOLD).child(v.title.clone()))
                .child(div().flex_shrink_0().text_base().font_weight(FontWeight::BOLD).text_color(bar_color).child(pct))
                .child(fold),
        )
        // 2. Current file being copied
        .children(current.map(|c| {
            h_flex()
                .w_full()
                .gap_1p5()
                .items_center()
                .text_xs()
                .text_color(p.text_secondary)
                .child(Icon::new(L::File).size(px(12.)).text_color(p.text_tertiary))
                .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(c))
        }))
        // 3. Thick TeraCopy green/amber progress bar
        .child(teracopy_bar(p, v.frac, bar_color))
        // 4. Stats strip
        .child(stats_strip)
        // 5. Speed graph + Pause/Cancel controls
        .child(h_flex().gap_2().items_center().child(div().flex_1().children(bars)).child(pause_btn).child(cancel_btn))
        // 6. Always-visible TeraCopy file table
        .children(teracopy_file_list(ops, p, v, true))
}

/// TeraCopy-style per-file table on the transfer card: summary filter tabs (All / Copied / Skipped / Failed),
/// column header row (`Status | Name | Size`), and a scrollable striped list of processed files.
fn teracopy_file_list(ops: &Entity<Ops>, p: &Palette, v: &OpView, show_when_empty: bool) -> Option<AnyElement> {
    use rf_win::fileops::FileLogKind;
    if v.file_log.is_empty() && !show_when_empty {
        return None;
    }
    let total = v.file_log.len();
    let copied = v.file_log.iter().filter(|f| matches!(f.kind, FileLogKind::Copied)).count();
    let skipped = v.file_log.iter().filter(|f| matches!(f.kind, FileLogKind::Skipped)).count();
    let failed = v.file_log.iter().filter(|f| matches!(f.kind, FileLogKind::Failed(_))).count();

    let green: Hsla = gpui_kit::rgb(0x30D158).into();
    let amber: Hsla = gpui_kit::rgb(0xF59E0B).into();
    let vid = v.id;
    let id = v.id as usize;

    let pill = |filter: u8, label: String, color: Hsla| {
        let active = v.file_filter == filter && v.show_files;
        let ops = ops.clone();
        div()
            .id(("tc-flt", id.wrapping_mul(8) + filter as usize))
            .px_2()
            .py(px(3.))
            .rounded(theme::RADIUS_SM)
            .text_xs()
            .cursor_pointer()
            .when(active, |d| d.bg(color.opacity(0.20)).text_color(color).font_weight(FontWeight::SEMIBOLD))
            .when(!active, |d| d.text_color(p.text_secondary).hover(|s| s.bg(p.hover)))
            .child(label)
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                ops.update(cx, |o, cx| o.set_file_filter(vid, filter, cx));
            })
    };

    let toggle = {
        let ops = ops.clone();
        icon_button(
            ("tc-toggle", id),
            p,
            if v.show_files { L::ChevronUp } else { L::ChevronDown },
            if v.show_files { t!("Küçült") } else { t!("Genişlet") },
            move |_, cx| ops.update(cx, |o, cx| o.toggle_show_files(vid, cx)),
        )
    };

    let tabs = h_flex()
        .gap_1()
        .items_center()
        .pt_1p5()
        .border_t_1()
        .border_color(p.border)
        .child(pill(0, format!("{} ({total})", t!("Tümü")), p.text))
        .child(pill(1, format!("{} ({copied})", t!("Tamamlandı")), green))
        .child(pill(2, format!("{} ({skipped})", t!("Atla")), amber))
        .child(pill(3, format!("{} ({failed})", t!("Hata")), p.danger))
        .child(div().flex_1())
        .child(toggle);

    let mut box_el = v_flex().w_full().gap_1().child(tabs);
    if v.show_files {
        let col_header = h_flex()
            .w_full()
            .px_2()
            .py_1()
            .gap_2()
            .bg(p.content_bg.opacity(0.95))
            .border_b_1()
            .border_color(p.border)
            .text_size(px(11.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(p.text_secondary)
            .child(div().w(px(58.)).flex_shrink_0().child(t!("Durum")))
            .child(div().flex_1().min_w_0().child(t!("Ad")))
            .child(div().w(px(72.)).flex_shrink_0().text_right().child(t!("Boyut")));

        let rows: Vec<_> = v
            .file_log
            .iter()
            .rev()
            .filter(|f| match v.file_filter {
                1 => matches!(f.kind, FileLogKind::Copied),
                2 => matches!(f.kind, FileLogKind::Skipped),
                3 => matches!(f.kind, FileLogKind::Failed(_)),
                _ => true,
            })
            .take(100)
            .collect();

        let mut list = v_flex()
            .id(("tc-list", id))
            .w_full()
            .max_h(px(185.))
            .overflow_y_scroll();

        if rows.is_empty() {
            let empty_msg = v
                .current
                .as_deref()
                .map(|c| crate::rtl::display_text(&xfer::middle_truncate(c, 58)))
                .unwrap_or_else(|| t!("Hazırlanıyor…").to_string());
            list = list.child(
                h_flex()
                    .w_full()
                    .px_2()
                    .py_2()
                    .gap_2()
                    .items_center()
                    .text_xs()
                    .text_color(p.text_tertiary)
                    .child(Icon::new(L::LoaderCircle).size(px(12.)).text_color(p.text_tertiary))
                    .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(empty_msg)),
            );
        } else {
            for (idx, item) in rows.into_iter().enumerate() {
                let (icon, badge_text, color, err_msg) = match &item.kind {
                    FileLogKind::Copied => (L::CircleCheck, t!("Tamamlandı"), green, None),
                    FileLogKind::Skipped => (L::CircleSlash, t!("Atla"), amber, None),
                    FileLogKind::Failed(why) => (L::CircleAlert, t!("Hata"), p.danger, Some(why.as_str())),
                };
                let name = crate::rtl::display_text(&xfer::middle_truncate(&item.name, 52));
                let striped = idx % 2 == 1;
                let row = v_flex()
                    .w_full()
                    .px_2()
                    .py(px(4.))
                    .when(striped, |d| d.bg(p.hover.opacity(0.35)))
                    .child(
                        h_flex()
                            .w_full()
                            .gap_2()
                            .items_center()
                            .text_xs()
                            .child(
                                h_flex()
                                    .w(px(58.))
                                    .flex_shrink_0()
                                    .gap_1()
                                    .items_center()
                                    .text_color(color)
                                    .child(Icon::new(icon).size(px(12.)).text_color(color))
                                    .child(div().overflow_hidden().whitespace_nowrap().text_ellipsis().text_size(px(10.)).child(badge_text)),
                            )
                            .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().text_color(p.text).child(name))
                            .child(div().w(px(72.)).flex_shrink_0().text_right().text_color(p.text_tertiary).child(format::size(item.size))),
                    )
                    .when_some(err_msg, |d, why| {
                        d.child(div().pl(px(66.)).text_size(px(11.)).text_color(p.danger).overflow_hidden().whitespace_nowrap().text_ellipsis().child(crate::i18n::td(why)))
                    });
                list = list.child(row);
            }
        }

        let table = v_flex()
            .w_full()
            .rounded(theme::RADIUS_SM)
            .bg(p.content_bg.opacity(0.65))
            .border_1()
            .border_color(p.border)
            .overflow_hidden()
            .child(col_header)
            .child(list);

        box_el = box_el.child(table);
    }
    Some(box_el.into_any_element())
}

#[cfg(test)]
mod tests {
    // (not `use super::*`: the toolkit's glob brings an attribute named `test` that shadows the real one)
    use super::{RingCache, Surface, bytes_text, question_in_dialog, ring_picture, speed_text, surface};
    use crate::settings::TransferProgress;
    use gpui_kit::rgb;
    use rf_core::{format, transfer as xfer};
    use std::sync::Arc;

    #[test]
    fn the_setting_picks_where_the_progress_goes() {
        use TransferProgress::{FloatingCard, StatusBar, StatusCenter};
        assert_eq!(surface(StatusBar, true, false), Surface::Strip);
        assert_eq!(surface(FloatingCard, true, false), Surface::Card);
        assert_eq!(surface(StatusCenter, true, false), Surface::Nothing);
        // no status bar to sit in: the card stands in
        assert_eq!(surface(StatusBar, false, false), Surface::Card);
        assert_eq!(surface(FloatingCard, false, false), Surface::Card);
        assert_eq!(surface(StatusCenter, false, false), Surface::Nothing);
        // a file dialog of another program gets nothing
        for m in [StatusBar, FloatingCard, StatusCenter] {
            assert_eq!(surface(m, true, true), Surface::Nothing);
        }
    }

    #[test]
    fn a_question_opens_its_dialog_at_once_only_where_nothing_else_can_ask_it() {
        use TransferProgress::{FloatingCard, StatusBar, StatusCenter};
        assert!(question_in_dialog(StatusCenter, true));
        assert!(!question_in_dialog(StatusBar, true), "the strip asks in its own window");
        assert!(!question_in_dialog(FloatingCard, true));
        // no asking window: the dialog asks where the work started
        assert!(question_in_dialog(StatusBar, false));
        assert!(question_in_dialog(FloatingCard, false));
    }

    #[test]
    fn a_full_ring_cache_hands_back_what_it_gave_up() {
        let pic = || Arc::new(gpui_kit::RenderImage::new(vec![image::Frame::new(image::RgbaImage::new(1, 1))]));
        let mut c = RingCache::default();
        let a = c.get((1, 0, 0), 2, pic);
        let b = c.get((2, 0, 0), 2, pic);
        // asking again for a kept one makes nothing and retires nothing
        let again = c.get((1, 0, 0), 2, || panic!("made twice"));
        assert!(Arc::ptr_eq(&a, &again) && c.retired.is_empty());
        // a third picture: the cache starts over, and the two it held are for the toolkit to drop
        let _new = c.get((3, 0, 0), 2, pic);
        assert_eq!(c.retired.len(), 2);
        assert!(c.retired.iter().any(|r| Arc::ptr_eq(r, &a)) && c.retired.iter().any(|r| Arc::ptr_eq(r, &b)));
        assert_eq!(c.pictures.len(), 1);
    }

    #[test]
    fn speeds_are_in_the_apps_own_sizes() {
        // (the word for "a second" is not looked at: another test walks through every interface language at the same time,
        // and the ending is that language's: "/sn", "/s", "/วินาที")
        let s = speed_text(46_137_344.0);
        assert!(s.contains("MB") && s.contains('/') && !s.ends_with('/'), "{s}");
        assert_eq!(bytes_text((0, 1024)), format!("{} / {}", format::size(0), format::size(1024)));
    }

    #[test]
    fn every_ring_picture_is_what_it_says() {
        let a = ring_picture(rgb(0x0078D4).into(), 0, xfer::RING_STEPS);
        let b = ring_picture(rgb(0x0078D4).into(), 0, xfer::RING_STEPS);
        assert!(Arc::ptr_eq(&a, &b), "made once per colour and arc");
        let c = ring_picture(rgb(0x0078D4).into(), 0, 10);
        assert!(!Arc::ptr_eq(&a, &c));
        let d = ring_picture(rgb(0xFF0000).into(), 0, xfer::RING_STEPS);
        assert!(!Arc::ptr_eq(&a, &d), "another colour is another picture");
    }
}
