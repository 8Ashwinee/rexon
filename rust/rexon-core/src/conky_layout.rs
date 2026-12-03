//! A screen mini-map for Conky widgets: the position from `conky.config`
//! (`alignment`, `gap_x`, `gap_y`, `xinerama_head`) ↔ the window rectangle on
//! a monitor, and back again when the person has dragged the rectangle.
//!
//! HOW CONKY PLACES THE WINDOW (conky 1.2x sources, `update_text_area`, and
//! the settings reference; checked 14.11.2026):
//! * the work area is the whole monitor `xinerama_head` (0 by default; a
//!   number outside the list means the whole X screen). Panels are NOT
//!   subtracted;
//! * on each axis the alignment is start, middle or end:
//!   start: `text = edge + gap`; end: `text = edge − text width − gap`;
//!   middle: `text = middle − text width / 2 − gap` (for the middle a
//!   positive `gap` shifts towards the left/top edge);
//! * the window is larger than the text by the border `b = border_inner_margin
//!   + border_outer_margin + border_width` (3 + 1 + 1 by default) on each side
//!   and sits at `text − b`;
//! * `gap_*` and the border are multiplied by the scale `Xft.dpi / 96` (on X11);
//! * conky defaults: `alignment = bottom_left`, `gap_x = 5`, `gap_y = 60`;
//!   `alignment = none` means the window manager places the window.
//!
//! Wayland: conky 1.25 with layers (KWin, wlroots, Hyprland, niri, COSMIC)
//! anchors the window to an edge with the same alignment and `gap_*`
//! offsets, and the desktop picks the monitor itself (conky supports only one
//! output), so on the map widgets sit on the first screen and are not moved
//! between screens. GNOME, Cinnamon and Pantheon under Wayland have no
//! layers — the desktop places the window, and the map honestly says there
//! is nothing to move it with.
//!
//! Window size: exact for a widget started from Rexon on X11 (the window from
//! the conky log); otherwise from the tile snapshot of the invisible screen
//! (`conky_preview`: the margins are known); otherwise roughly from
//! `minimum_width/height`. An approximate size is marked on the map.
//!
//! Writing goes the same way as the numbers in the card settings: the
//! `conky_overlay` overlay (the author's file is not touched, "As the author
//! made it" removes everything); a single `position` field writes the
//! alignment, offsets and screen at once, so that conky rereads the overlay
//! only once.

use std::collections::BTreeMap;

use crate::animations::LookIo;
use crate::conky_overlay::{self as ov, Overrides, Value};
use crate::de_apply::Ctx;
use crate::i18n::{tr, trf};

/// conky defaults.
pub const DEFAULT_ALIGNMENT: &str = "bottom_left";
pub const DEFAULT_GAP_X: i64 = 5;
pub const DEFAULT_GAP_Y: i64 = 60;
/// The default `border_inner_margin` + `border_outer_margin` +
/// `border_width`.
pub const DEFAULT_BORDER: i64 = 3 + 1 + 1;
/// Snapping to an edge or the middle when closer than this many screen points.
pub const SNAP_PX: i32 = 24;
/// The window size when nothing is known about it.
pub const GUESS_SIZE: (i32, i32) = (220, 160);
/// The offset, within the same limits as the field in the settings.
const GAP_LIMIT: i64 = 10000;

// ════════════════════════════════════════════════════════════════════════════
//  Geometry
// ════════════════════════════════════════════════════════════════════════════

/// A rectangle in screen points.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    fn centre(&self) -> (i64, i64) {
        (
            self.x as i64 * 2 + self.w as i64,
            self.y as i64 * 2 + self.h as i64,
        )
    }
    fn overlap(&self, o: &Rect) -> i64 {
        let w = (self.x + self.w).min(o.x + o.w) - self.x.max(o.x);
        let h = (self.y + self.h).min(o.y + o.h) - self.y.max(o.y);
        if w > 0 && h > 0 {
            w as i64 * h as i64
        } else {
            0
        }
    }
}

/// A monitor on the map.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Area {
    /// The number for `xinerama_head`; `None` means conky does not understand a
    /// number (Wayland, the whole screen).
    pub head: Option<u32>,
    pub name: String,
    pub rect: Rect,
    pub primary: bool,
}

/// The scale and border of the widget window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Metrics {
    /// `Xft.dpi / 96` on X11, 1 on Wayland.
    pub scale: f64,
    /// The border in settings file units (before scaling).
    pub border: i64,
}

impl Default for Metrics {
    fn default() -> Self {
        Metrics {
            scale: 1.0,
            border: DEFAULT_BORDER,
        }
    }
}

impl Metrics {
    fn px(&self, v: i64) -> i64 {
        (v as f64 * self.scale).round() as i64
    }
    fn units(&self, px: i64) -> i64 {
        let s = if self.scale > 0.0 { self.scale } else { 1.0 };
        ((px as f64 / s).round() as i64).clamp(-GAP_LIMIT, GAP_LIMIT)
    }
}

/// The position in conky's terms.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Placement {
    /// The full alignment name (`top_right`).
    pub alignment: String,
    pub gap_x: i64,
    pub gap_y: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Axis {
    Start,
    Middle,
    End,
}

/// The alignment axes: (horizontal, vertical).
fn axes(alignment: &str) -> (Axis, Axis) {
    let full = ov::normalize_alignment(alignment).unwrap_or(DEFAULT_ALIGNMENT);
    let (v, h) = full.split_once('_').unwrap_or(("bottom", "left"));
    let h = match h {
        "left" => Axis::Start,
        "right" => Axis::End,
        _ => Axis::Middle,
    };
    let v = match v {
        "top" => Axis::Start,
        "bottom" => Axis::End,
        _ => Axis::Middle,
    };
    (h, v)
}

fn alignment_name(h: Axis, v: Axis) -> String {
    let v = match v {
        Axis::Start => "top",
        Axis::Middle => "middle",
        Axis::End => "bottom",
    };
    let h = match h {
        Axis::Start => "left",
        Axis::Middle => "middle",
        Axis::End => "right",
    };
    format!("{v}_{h}")
}

/// The window start on one axis: `start`/`len` is the work area, `size` is
/// the whole window, `gap` and `b` are in points.
fn window_start(axis: Axis, start: i64, len: i64, size: i64, gap: i64, b: i64) -> i64 {
    let text = (size - 2 * b).max(0);
    let text_start = match axis {
        Axis::Start => start + gap,
        Axis::End => start + len - text - gap,
        Axis::Middle => start + len / 2 - text / 2 - gap,
    };
    text_start - b
}

/// The offset on one axis for a window starting at `pos` (the inverse of
/// [`window_start`]), in points.
fn gap_px(axis: Axis, start: i64, len: i64, size: i64, pos: i64, b: i64) -> i64 {
    let text = (size - 2 * b).max(0);
    let text_start = pos + b;
    match axis {
        Axis::Start => text_start - start,
        Axis::End => start + len - text - text_start,
        Axis::Middle => start + len / 2 - text / 2 - text_start,
    }
}

/// Where conky will place a window of size `size` with position `p` on
/// monitor `area`.
pub fn rect_of(area: &Rect, p: &Placement, size: (i32, i32), m: &Metrics) -> Rect {
    let (h, v) = axes(&p.alignment);
    let b = m.px(m.border);
    let x = window_start(
        h,
        area.x as i64,
        area.w as i64,
        size.0 as i64,
        m.px(p.gap_x),
        b,
    );
    let y = window_start(
        v,
        area.y as i64,
        area.h as i64,
        size.1 as i64,
        m.px(p.gap_y),
        b,
    );
    Rect {
        x: x as i32,
        y: y as i32,
        w: size.0,
        h: size.1,
    }
}

/// The third in which the window's middle lies: this is how the corner or
/// edge nearest to where the window was dropped is chosen.
fn third(start: i64, len: i64, centre2: i64) -> Axis {
    // centre2 is the doubled middle: no fractions.
    let rel = centre2 - 2 * start;
    if rel * 3 < 2 * len {
        Axis::Start
    } else if rel * 3 >= 4 * len {
        Axis::End
    } else {
        Axis::Middle
    }
}

/// The conky position for window `r` on monitor `area`: the corner or edge is
/// chosen by the third of the screen containing the window's middle, and the
/// offsets are measured from that corner or edge.
pub fn placement_of(area: &Rect, r: &Rect, m: &Metrics) -> Placement {
    let (cx, cy) = r.centre();
    let h = third(area.x as i64, area.w as i64, cx);
    let v = third(area.y as i64, area.h as i64, cy);
    let b = m.px(m.border);
    let gx = gap_px(h, area.x as i64, area.w as i64, r.w as i64, r.x as i64, b);
    let gy = gap_px(v, area.y as i64, area.h as i64, r.h as i64, r.y as i64, b);
    Placement {
        alignment: alignment_name(h, v),
        gap_x: m.units(gx),
        gap_y: m.units(gy),
    }
}

/// The monitor window `r` is on: the one with the largest overlap, or without
/// overlap, the one with the nearest middle. `None` means there are no monitors.
pub fn area_of(areas: &[Area], r: &Rect) -> Option<usize> {
    let best = areas
        .iter()
        .enumerate()
        .max_by_key(|(i, a)| (a.rect.overlap(r), -(*i as i64)))?;
    if best.1.rect.overlap(r) > 0 {
        return Some(best.0);
    }
    let (cx, cy) = r.centre();
    areas
        .iter()
        .enumerate()
        .min_by_key(|(_, a)| {
            let (ax, ay) = a.rect.centre();
            (ax - cx).pow(2) + (ay - cy).pow(2)
        })
        .map(|(i, _)| i)
}

/// Keeps the window within the monitor and, if `snap`, snaps it to an edge or
/// the middle when closer than [`SNAP_PX`].
pub fn settle(area: &Rect, r: &Rect, snap: bool) -> Rect {
    fn axis(start: i32, len: i32, pos: i32, size: i32, snap: bool) -> i32 {
        let max = start + (len - size).max(0);
        let pos = pos.clamp(start, max);
        if !snap {
            return pos;
        }
        let centre = start + (len - size).max(0) / 2;
        [start, centre, max]
            .into_iter()
            .map(|c| ((c - pos).abs(), c))
            .filter(|(d, _)| *d <= SNAP_PX)
            .min()
            .map_or(pos, |(_, c)| c)
    }
    Rect {
        x: axis(area.x, area.w, r.x, r.w, snap),
        y: axis(area.y, area.h, r.y, r.h, snap),
        w: r.w,
        h: r.h,
    }
}

/// The frame around all monitors (the whole X screen).
pub fn bounds(areas: &[Area]) -> Rect {
    let Some(first) = areas.first() else {
        return Rect::default();
    };
    let (mut x0, mut y0) = (first.rect.x, first.rect.y);
    let (mut x1, mut y1) = (first.rect.x + first.rect.w, first.rect.y + first.rect.h);
    for a in areas {
        x0 = x0.min(a.rect.x);
        y0 = y0.min(a.rect.y);
        x1 = x1.max(a.rect.x + a.rect.w);
        y1 = y1.max(a.rect.y + a.rect.h);
    }
    Rect {
        x: x0,
        y: y0,
        w: x1 - x0,
        h: y1 - y0,
    }
}

// ════════════════════════════════════════════════════════════════════════════
//  A widget on the map: the author's fields + the person's choice
// ════════════════════════════════════════════════════════════════════════════

/// Where the window size is known from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SizeFrom {
    /// The window of a running widget: exact.
    Window,
    /// The tile snapshot: almost exact.
    Picture,
    /// `minimum_width/height` or nothing: approximate.
    Guess,
}

/// The widget position as it is in effect: `(position, conky monitor number,
/// whether it is unknown)`. Unknown means the author used an expression or
/// `none`; then the conky defaults are shown.
pub fn effective(cfg: &BTreeMap<String, Value>, o: &Overrides) -> (Placement, Option<i64>, bool) {
    let mut unknown = false;
    let alignment = match (&o.alignment, cfg.get("alignment")) {
        (Some(a), _) => a.clone(),
        (None, Some(Value::Str(s))) => match ov::normalize_alignment(s) {
            Some(a) => a.to_string(),
            None => {
                unknown = true; // `none`: the window manager places the window
                DEFAULT_ALIGNMENT.to_string()
            }
        },
        (None, Some(_)) => {
            unknown = true;
            DEFAULT_ALIGNMENT.to_string()
        }
        (None, None) => DEFAULT_ALIGNMENT.to_string(),
    };
    let mut num = |own: Option<i64>, key: &str, default: i64| match (own, cfg.get(key)) {
        (Some(v), _) => v,
        (None, None) => default,
        (None, Some(v)) => v.as_i64().unwrap_or_else(|| {
            unknown = true;
            default
        }),
    };
    let gap_x = num(o.gap_x, "gap_x", DEFAULT_GAP_X);
    let gap_y = num(o.gap_y, "gap_y", DEFAULT_GAP_Y);
    let head = match (o.xinerama_head, cfg.get("xinerama_head")) {
        (Some(h), _) => Some(h as i64),
        (None, Some(v)) => v.as_i64(),
        (None, None) => None,
    };
    (
        Placement {
            alignment,
            gap_x,
            gap_y,
        },
        head,
        unknown,
    )
}

/// The window border from the author's fields (an expression means the conky default).
pub fn border_of(cfg: &BTreeMap<String, Value>) -> i64 {
    [
        ("border_inner_margin", 3),
        ("border_outer_margin", 1),
        ("border_width", 1),
    ]
    .iter()
    .map(|(k, d)| {
        cfg.get(*k)
            .and_then(Value::as_i64)
            .filter(|v| *v >= 0)
            .unwrap_or(*d)
    })
    .sum()
}

/// A rough window size from `minimum_width/height` (in points, with the border).
pub fn guess_size(cfg: &BTreeMap<String, Value>, o: &Overrides, m: &Metrics) -> (i32, i32) {
    let get = |own: Option<i64>, key: &str| {
        own.or_else(|| cfg.get(key).and_then(Value::as_i64))
            .unwrap_or(0)
            .max(0)
    };
    let b = 2 * m.px(m.border);
    let w = m.px(get(o.min_width, "minimum_width")) + b;
    let h = m.px(get(o.min_height, "minimum_height")) + b;
    (
        w.max(GUESS_SIZE.0 as i64) as i32,
        h.max(GUESS_SIZE.1 as i64) as i32,
    )
}

/// The window size from a tile snapshot `w×h`: the tile is the window plus the
/// `conky_preview::CARD_MARGIN` margins, if it was not scaled down. At the
/// screen edge the margin is cut off, so the size comes out slightly larger
/// than the real one.
pub fn size_from_card(w: u32, h: u32) -> Option<(i32, i32)> {
    let m = crate::conky_preview::CARD_MARGIN;
    if w.max(h) >= crate::conky_preview::CARD_MAX || w <= 2 * m + 4 || h <= 2 * m + 4 {
        return None;
    }
    Some(((w - 2 * m) as i32, (h - 2 * m) as i32))
}

/// The monitor conky places the widget on: conky's `head` (none means 0,
/// outside the list means the whole screen). On Wayland, the first screen.
pub fn home_area(areas: &[Area], head: Option<i64>, wayland: bool) -> Option<Rect> {
    if wayland {
        return areas.first().map(|a| a.rect);
    }
    let head = head.unwrap_or(0);
    match areas
        .iter()
        .find(|a| a.head.is_some_and(|h| h as i64 == head))
    {
        Some(a) => Some(a.rect),
        None if areas.is_empty() => None,
        None => Some(bounds(areas)),
    }
}

/// The value of the `position` field for [`ov::set_value`]: the person's
/// choice for the four position fields (null means as the author made it).
pub fn position_value(o: &Overrides) -> serde_json::Value {
    serde_json::json!({
        "alignment": o.alignment,
        "gap_x": o.gap_x,
        "gap_y": o.gap_y,
        "xinerama_head": o.xinerama_head,
    })
}

/// Where it was dragged to: the monitor, the window on it (within bounds,
/// with snapping) and the new value of the `position` field.
///
/// `fixed` means the monitor cannot be changed (Wayland): the window stays on
/// `home`. The monitor number is written only if there is more than one X11
/// monitor.
pub fn drop_to(
    areas: &[Area],
    home: Option<Rect>,
    fixed: bool,
    r: &Rect,
    snap: bool,
    m: &Metrics,
    o: &Overrides,
) -> Option<(Rect, serde_json::Value)> {
    let (area, head) = if fixed {
        (home?, None)
    } else {
        let i = area_of(areas, r)?;
        (areas[i].rect, areas[i].head)
    };
    let placed = settle(&area, r, snap);
    let p = placement_of(&area, &placed, m);
    let mut next = o.clone();
    next.alignment = Some(p.alignment);
    next.gap_x = Some(p.gap_x);
    next.gap_y = Some(p.gap_y);
    if !fixed && areas.iter().filter(|a| a.head.is_some()).count() > 1 {
        next.xinerama_head = head;
    }
    Some((placed, position_value(&next)))
}

// ════════════════════════════════════════════════════════════════════════════
//  For the window: the whole map
// ════════════════════════════════════════════════════════════════════════════

/// A widget on the map.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct MapWidget {
    pub item_id: String,
    pub title: String,
    pub conf: String,
    pub rect: Rect,
    pub size_from: SizeFrom,
    pub running: bool,
    /// The widget of the open card.
    pub focus: bool,
    /// Where it stands is unknown (an expression from the author or `none`): it
    /// is shown at the conky defaults; dragging sets its own position.
    pub unknown: bool,
    /// The current position, for "Restore" ([`position_value`]).
    pub saved: serde_json::Value,
    pub tooltip: String,
    /// The widget stands partly or wholly past the edge of its screen ([`fit_note`]).
    pub fit: Option<FitNote>,
}

/// A widget past the edge of its screen: the warning and the position that puts
/// it on the screen (through Rexon's overlay, the same field as "Restore").
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct FitNote {
    pub text: String,
    pub button: String,
    /// The value of the `position` field ([`position_value`]).
    pub value: serde_json::Value,
}

/// The window may stand this many pixels past the edge without a warning: a
/// border or a rounding of the scale.
const FIT_SLACK_PX: i32 = 4;

/// Whether the window `r` stands past the edge of the monitor `area` and the
/// note about it: the corner or edge it is aligned to is kept, the offsets are
/// cut so the window stands inside; a window bigger than the screen is said to
/// be so honestly (its corner is put on the screen). The "Ridge V2" widget with
/// a 2380-point offset on a 1920 × 1080 screen stood wholly past the right edge
/// (the owner's check of 28.11.2026). `None` — it fits.
pub fn fit_note(
    area: &Rect,
    p: &Placement,
    r: &Rect,
    m: &Metrics,
    o: &Overrides,
    title: &str,
) -> Option<FitNote> {
    let inside = r.x >= area.x - FIT_SLACK_PX
        && r.y >= area.y - FIT_SLACK_PX
        && r.x + r.w <= area.x + area.w + FIT_SLACK_PX
        && r.y + r.h <= area.y + area.h + FIT_SLACK_PX;
    if inside {
        return None;
    }
    let placed = settle(area, r, false);
    let (h, v) = axes(&p.alignment);
    let b = m.px(m.border);
    let gx = gap_px(
        h,
        area.x as i64,
        area.w as i64,
        placed.w as i64,
        placed.x as i64,
        b,
    );
    let gy = gap_px(
        v,
        area.y as i64,
        area.h as i64,
        placed.h as i64,
        placed.y as i64,
        b,
    );
    let mut next = o.clone();
    next.alignment = Some(p.alignment.clone());
    next.gap_x = Some(m.units(gx));
    next.gap_y = Some(m.units(gy));
    let bigger = r.w > area.w + FIT_SLACK_PX || r.h > area.h + FIT_SLACK_PX;
    let text = if bigger {
        trf(
            // TRANSLATORS: %1 is the widget name; %2 × %3 its size, %4 × %5 the screen size, in pixels.
            "⚠️ “%1” is bigger than this screen (%2 × %3, the screen is %4 × %5): its author made it for a bigger \
             one. Rexon can put it into the corner, but part of it will stay past the edge.",
            &[&title, &r.w, &r.h, &area.w, &area.h],
        )
    } else if r.x >= area.x + area.w
        || r.y >= area.y + area.h
        || r.x + r.w <= area.x
        || r.y + r.h <= area.y
    {
        // Smaller than the screen: nothing says what screen the author had, only
        // the offset is off. Ridge V2 at 2380 on a 1920-point screen.
        trf(
            // TRANSLATORS: %1 is the widget name.
            "⚠️ “%1” stands past the edge of this screen, where you won't see it.",
            &[&title],
        )
    } else {
        // ShelyakDark_Modified: 390 × 435 with `gap_y = -50` sticks out at the top.
        trf(
            // TRANSLATORS: %1 is the widget name.
            "⚠️ “%1” stands partly past the edge of this screen: that part can't be seen.",
            &[&title],
        )
    };
    Some(FitNote {
        text,
        button: tr("Put it on the screen"),
        value: position_value(&next),
    })
}

/// Mini-map labels.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct MapTexts {
    pub title: String,
    pub hint: String,
    pub revert: String,
    pub revert_tooltip: String,
    pub guess: String,
    pub unknown: String,
    pub empty: String,
}

pub fn map_texts() -> MapTexts {
    MapTexts {
        title: tr("Where the widgets are on the screen"),
        hint: tr(
            "Drag a widget to move it; it sticks to the edges and the middle. Arrow keys move the chosen widget \
             (with Shift — by one point).",
        ),
        revert: tr("Undo moves"),
        revert_tooltip: tr("Put the widgets moved here back where they were before."),
        guess: tr("The size is approximate: Rexon will know it exactly once the widget is running."),
        unknown: tr("The widget works out its place itself — Rexon shows a guess. Move it to set your own place."),
        empty: tr("No widgets on the screen yet. Start a widget to see it here."),
    }
}

/// The mini-map.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct MapView {
    /// Moving is possible.
    pub available: bool,
    /// Why not.
    pub reason: String,
    pub areas: Vec<Area>,
    /// The map's frame: every monitor and every widget on the map.
    pub bounds: Rect,
    pub widgets: Vec<MapWidget>,
    /// The monitor cannot be changed (Wayland).
    pub fixed_area: bool,
    /// The caveat under the map.
    pub note: Option<String>,
    pub t: MapTexts,
}

/// Why there is nothing to move with on this desktop; `None` means moving is possible.
pub fn unavailable_reason(ctx: &Ctx) -> Option<String> {
    (ctx.wayland && ov::wayland_without_layers(&ctx.de)).then(|| {
        tr("On this desktop under Wayland the desktop itself decides where the Conky window goes, so it can't be moved here.")
    })
}

/// Screens for the map as reported by the Rexon window:
/// `[{name, x, y, width, height}]` in logical points (`Qt.application.screens`).
pub fn parse_gui_screens(json: &str) -> Vec<Area> {
    let Ok(serde_json::Value::Array(list)) = serde_json::from_str::<serde_json::Value>(json) else {
        return Vec::new();
    };
    let num = |v: &serde_json::Value, k: &str| {
        v.get(k)
            .and_then(serde_json::Value::as_f64)
            .map(|n| n.round() as i32)
    };
    list.iter()
        .enumerate()
        .filter_map(|(i, s)| {
            let (w, h) = (num(s, "width")?, num(s, "height")?);
            (w >= 100 && h >= 100).then(|| Area {
                head: None,
                name: s
                    .get("name")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                rect: Rect {
                    x: num(s, "x").unwrap_or(0),
                    y: num(s, "y").unwrap_or(0),
                    w,
                    h,
                },
                primary: i == 0,
            })
        })
        .collect()
}

/// Map monitors: on X11 from `xrandr` (conky numbers), otherwise from the Rexon window.
pub fn areas(io: &dyn LookIo, ctx: &Ctx, gui: &[Area]) -> Vec<Area> {
    if !ctx.wayland {
        let mons = ov::monitors(io, false);
        if !mons.is_empty() {
            return mons
                .into_iter()
                .map(|m| Area {
                    head: Some(m.index),
                    name: m.name,
                    rect: Rect {
                        x: m.x,
                        y: m.y,
                        w: m.width as i32,
                        h: m.height as i32,
                    },
                    primary: m.primary,
                })
                .collect();
        }
    }
    gui.to_vec()
}

/// The conky scale on X11: `Xft.dpi / 96`; 1 if it cannot be determined.
pub fn scale(io: &dyn LookIo, ctx: &Ctx) -> f64 {
    if ctx.wayland || !io.have("xrdb") {
        return 1.0;
    }
    let (ok, out) = io.run(&["xrdb".to_string(), "-query".to_string()]);
    ok.then(|| crate::conky_preview::parse_xft_dpi(&out))
        .flatten()
        .map_or(1.0, |d| d as f64 / 96.0)
}

/// How to find the window size: substitutable (live X11 / a fake in tests).
pub type SizeProbe<'a> = &'a dyn Fn(&str, bool) -> Option<((i32, i32), SizeFrom)>;

/// A single settings file on the map. `None` means the author's fields cannot be read.
#[allow(clippy::too_many_arguments)]
pub fn map_widget(
    io: &dyn LookIo,
    ctx: &Ctx,
    areas: &[Area],
    scale: f64,
    item_id: &str,
    title: &str,
    conf: &str,
    running: bool,
    focus: bool,
    probe: SizeProbe,
) -> Option<MapWidget> {
    let text = io.read(conf)?;
    let (_, cfg) = ov::author_config(&text);
    let cfg = cfg?;
    let o = ov::load(io, &ov::live_paths(ctx, conf));
    let m = Metrics {
        scale,
        border: border_of(&cfg),
    };
    let (p, head, unknown) = effective(&cfg, &o);
    let (size, size_from) =
        probe(conf, running).unwrap_or_else(|| (guess_size(&cfg, &o, &m), SizeFrom::Guess));
    let area = home_area(areas, head, ctx.wayland)?;
    let rect = rect_of(&area, &p, size, &m);
    let fit = (!unknown)
        .then(|| fit_note(&area, &p, &rect, &m, &o, title))
        .flatten();
    let tooltip = trf(
        "“%1”: %2, %3 × %4 from the edge",
        &[&title, &align_label(&p.alignment), &p.gap_x, &p.gap_y],
    );
    Some(MapWidget {
        item_id: item_id.to_string(),
        title: title.to_string(),
        conf: conf.to_string(),
        rect,
        size_from,
        running,
        focus,
        unknown,
        saved: position_value(&o),
        tooltip,
        fit,
    })
}

/// The corner or edge label, the same as for the grid in the settings.
fn align_label(alignment: &str) -> String {
    ov::align_label(alignment).unwrap_or_else(|| alignment.to_string())
}

/// The map: running widgets `running` (`(tile id, title, file)`) and the file
/// of the open card `focus`.
#[allow(clippy::too_many_arguments)]
pub fn map_view(
    io: &dyn LookIo,
    ctx: &Ctx,
    areas: Vec<Area>,
    scale: f64,
    running: &[(String, String, String)],
    focus: Option<(String, String, String)>,
    probe: SizeProbe,
) -> MapView {
    let mut v = MapView {
        available: false,
        reason: String::new(),
        bounds: bounds(&areas),
        areas,
        widgets: Vec::new(),
        fixed_area: ctx.wayland,
        note: ctx.wayland.then(|| tr("Under Wayland the desktop chooses the screen for Conky, so widgets stay on one screen.")),
        t: map_texts(),
    };
    if let Some(why) = unavailable_reason(ctx) {
        v.reason = why;
        return v;
    }
    if v.areas.is_empty() {
        v.reason = tr("Rexon couldn't find out the size of the screen.");
        return v;
    }
    let mut seen: Vec<String> = Vec::new();
    let focus_conf = focus.as_ref().map(|f| f.2.clone());
    for (id, title, conf) in running.iter().cloned().chain(focus.into_iter()) {
        if seen.contains(&conf) {
            continue;
        }
        let is_running = running.iter().any(|r| r.2 == conf);
        let is_focus = focus_conf.as_deref() == Some(conf.as_str());
        if let Some(w) = map_widget(
            io, ctx, &v.areas, scale, &id, &title, &conf, is_running, is_focus, probe,
        ) {
            v.widgets.push(w);
        }
        seen.push(conf);
    }
    v.bounds = v.widgets.iter().fold(v.bounds, |b, w| union(&b, &w.rect));
    v.available = true;
    v
}

/// The frame holding both `a` and `b`. The map's frame holds the widgets too:
/// a widget past the edge of the screen (Ridge V2, 1210 × 1827 at an offset of
/// 2380 on a 1920 × 1080 screen, the owner's check of 29.11.2026) was drawn
/// outside the map, over the warning and its button, and could not be dragged back.
fn union(a: &Rect, b: &Rect) -> Rect {
    let x0 = a.x.min(b.x);
    let y0 = a.y.min(b.y);
    let x1 = (a.x + a.w).max(b.x + b.w);
    let y1 = (a.y + a.h).max(b.y + b.h);
    Rect {
        x: x0,
        y: y0,
        w: x1 - x0,
        h: y1 - y0,
    }
}

// ════════════════════════════════════════════════════════════════════════════
//  Live
// ════════════════════════════════════════════════════════════════════════════

/// The size of the visible X11 window `window` on the session display.
pub fn live_window_size(window: u64) -> Option<(i32, i32)> {
    use x11_dl::xlib;
    let lib = xlib::Xlib::open().ok()?;
    // SAFETY: the display is opened and closed right here; the "no such window"
    // error is silenced by our own handler.
    unsafe {
        let dpy = (lib.XOpenDisplay)(std::ptr::null());
        if dpy.is_null() {
            return None;
        }
        unsafe extern "C" fn quiet(_: *mut xlib::Display, _: *mut xlib::XErrorEvent) -> i32 {
            0
        }
        let prev = (lib.XSetErrorHandler)(Some(quiet));
        let mut a: xlib::XWindowAttributes = std::mem::zeroed();
        let ok = (lib.XGetWindowAttributes)(dpy, window as xlib::Window, &mut a) != 0;
        (lib.XSync)(dpy, 0);
        (lib.XSetErrorHandler)(prev);
        (lib.XCloseDisplay)(dpy);
        (ok && a.map_state == xlib::IsViewable && a.width > 0 && a.height > 0)
            .then_some((a.width, a.height))
    }
}

/// The live widget window size: the window from the log (X11, started from
/// Rexon), otherwise the tile snapshot.
pub fn live_size(ctx: &Ctx, conf: &str, running: bool) -> Option<((i32, i32), SizeFrom)> {
    if running && !ctx.wayland {
        let log = std::fs::read(crate::conky_log::live_log_path(ctx, conf)).ok();
        let win =
            log.and_then(|b| crate::conky_preview::window_of_log(&String::from_utf8_lossy(&b)));
        if let Some(size) = win.and_then(live_window_size) {
            return Some((size, SizeFrom::Window));
        }
    }
    let png = crate::conky_preview::cached_one(ctx, conf)?;
    let (w, h) = image::image_dimensions(&png).ok()?;
    size_from_card(w, h).map(|s| (s, SizeFrom::Picture))
}

/// A map entry: `(tile id, title, file)`.
pub type MapEntry = (String, String, String);

/// The widgets for the map: the running ones and the file `focus_conf` of the
/// card of widget `focus_name` (empty means without a card). A widget of
/// several files is named with the part ([`crate::conky_procs::conf_title`]):
/// two windows of one theme are told apart.
pub fn map_entries(
    io: &dyn LookIo,
    ctx: &Ctx,
    focus_name: &str,
    focus_conf: &str,
) -> (Vec<MapEntry>, Option<MapEntry>) {
    let extra = crate::conky_scan::extra_dirs_for(ctx);
    let running = crate::conky_procs::running_confs(io, ctx)
        .into_iter()
        .map(|conf| {
            let name = crate::conky_sets::widget_name_of(ctx, &extra, &conf);
            (
                format!("local:conky:{name}"),
                crate::conky_procs::conf_title(io, ctx, &name, &conf),
                conf,
            )
        })
        .collect();
    let focus = (!focus_name.is_empty() && !focus_conf.is_empty()).then(|| {
        (
            format!("local:conky:{focus_name}"),
            crate::conky_procs::conf_title(io, ctx, focus_name, focus_conf),
            focus_conf.to_string(),
        )
    });
    (running, focus)
}

/// The live map: running widgets and the file `focus_conf` of widget
/// `focus_name` (empty means without a card). `gui_screens` are the screens
/// as reported by the Rexon window ([`parse_gui_screens`]).
pub fn live_map(focus_name: &str, focus_conf: &str, gui_screens: &str) -> MapView {
    let io = crate::animations::SystemIo;
    // Through XWayland conky is in an X11 session: screens and positions are as there.
    let ctx = crate::conky_overlay::conky_ctx(&io, &Ctx::live());
    let areas = areas(&io, &ctx, &parse_gui_screens(gui_screens));
    let s = scale(&io, &ctx);
    let (running, focus) = map_entries(&io, &ctx, focus_name, focus_conf);
    let probe = |conf: &str, running: bool| live_size(&ctx, conf, running);
    map_view(&io, &ctx, areas, s, &running, focus, &probe)
}

/// The person dropped the widget (file `conf` of widget `name`) at `r`
/// (screen points): choose the corner or edge, recompute the offsets, write
/// the overlay and apply it, like the numbers in the settings.
pub fn live_move(name: &str, conf: &str, r: Rect, snap: bool, gui_screens: &str) -> (bool, String) {
    let io = crate::animations::SystemIo;
    // Through XWayland conky is in an X11 session: screens and positions are as there.
    let ctx = crate::conky_overlay::conky_ctx(&io, &Ctx::live());
    if let Some(why) = unavailable_reason(&ctx) {
        return (false, why);
    }
    let areas = areas(&io, &ctx, &parse_gui_screens(gui_screens));
    let Some(cfg) = io.read(conf).and_then(|t| ov::author_config(&t).1) else {
        return (
            false,
            tr("Rexon can't read this widget's settings file, so it can't change them."),
        );
    };
    let o = ov::load(&io, &ov::live_paths(&ctx, conf));
    let m = Metrics {
        scale: scale(&io, &ctx),
        border: border_of(&cfg),
    };
    let (_, head, _) = effective(&cfg, &o);
    let home = home_area(&areas, head, ctx.wayland);
    let Some((_, value)) = drop_to(&areas, home, ctx.wayland, &r, snap, &m, &o) else {
        return (false, tr("Rexon couldn't find out the size of the screen."));
    };
    ov::live_set(name, conf, "position", &value)
}

/// "Restore": the position of file `conf` as it was (`saved` from the map).
pub fn live_restore(name: &str, conf: &str, saved: &serde_json::Value) -> (bool, String) {
    ov::live_set(name, conf, "position", saved)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// "Ridge V2" on a 1920 × 1080 screen: a 2380-point offset from the left edge
    /// puts the 1200 × 900 window wholly past the right edge. The note keeps the
    /// corner and cuts the offset; a window bigger than the screen is said to be so.
    #[test]
    fn a_widget_past_the_edge_is_noted_and_put_on_screen() {
        crate::i18n::set_language(Some("en"));
        let area = Rect {
            x: 0,
            y: 0,
            w: 1920,
            h: 1080,
        };
        let m = Metrics {
            scale: 1.0,
            border: 0,
        };
        let o = Overrides::default();
        let p = Placement {
            alignment: "top_left".into(),
            gap_x: 2380,
            gap_y: 130,
        };
        let r = rect_of(&area, &p, (1200, 900), &m);
        let n = fit_note(&area, &p, &r, &m, &o, "Ridge V2").expect("past the edge");
        // Smaller than the screen: only the offset is off, nothing about the author's screen.
        assert!(
            n.text
                .contains("“Ridge V2” stands past the edge of this screen, where you won't see it"),
            "{}",
            n.text
        );
        assert!(!n.text.contains("bigger"), "{}", n.text);
        assert_eq!(n.button, "Put it on the screen");
        assert_eq!(n.value["alignment"], "top_left");
        assert_eq!(n.value["gap_x"], 720);
        assert_eq!(n.value["gap_y"], 130);
        // Where the note puts it, it fits.
        let fixed = Placement {
            alignment: "top_left".into(),
            gap_x: 720,
            gap_y: 130,
        };
        assert_eq!(
            fit_note(
                &area,
                &fixed,
                &rect_of(&area, &fixed, (1200, 900), &m),
                &m,
                &o,
                "Ridge V2"
            ),
            None
        );
        // A right-aligned widget keeps its side.
        let right = Placement {
            alignment: "top_right".into(),
            gap_x: -500,
            gap_y: 10,
        };
        let n = fit_note(
            &area,
            &right,
            &rect_of(&area, &right, (300, 200), &m),
            &m,
            &o,
            "W",
        )
        .unwrap();
        assert_eq!(
            (n.value["alignment"].as_str(), n.value["gap_x"].as_i64()),
            (Some("top_right"), Some(0))
        );
        // ShelyakDark_Modified: 390 × 435 with `gap_y = -50` sticks out 50 points at the top.
        let up = Placement {
            alignment: "top_left".into(),
            gap_x: 0,
            gap_y: -50,
        };
        let n = fit_note(
            &area,
            &up,
            &rect_of(&area, &up, (390, 435), &m),
            &m,
            &o,
            "ShelyakDark Modified",
        )
        .expect("partly past the top edge");
        assert!(
            n.text.contains(
                "“ShelyakDark Modified” stands partly past the edge of this screen: that part can't be seen"
            ),
            "{}",
            n.text
        );
        assert!(!n.text.contains("bigger"), "{}", n.text);
        assert_eq!(n.value["gap_y"], 0);
        // Bigger than the screen — said honestly.
        let big = Placement {
            alignment: "top_left".into(),
            gap_x: 0,
            gap_y: 0,
        };
        let n = fit_note(
            &area,
            &big,
            &rect_of(&area, &big, (2560, 900), &m),
            &m,
            &o,
            "Wide",
        )
        .unwrap();
        assert!(
            n.text
                .contains("bigger than this screen (2560 × 900, the screen is 1920 × 1080)"),
            "{}",
            n.text
        );
    }

    const SCREEN: Rect = Rect {
        x: 0,
        y: 0,
        w: 1920,
        h: 1080,
    };

    fn p(a: &str, x: i64, y: i64) -> Placement {
        Placement {
            alignment: a.to_string(),
            gap_x: x,
            gap_y: y,
        }
    }

    #[test]
    fn rect_follows_conky_formula() {
        let m = Metrics::default(); // border 5
                                    // Top left: window = gap − border.
        assert_eq!(
            rect_of(&SCREEN, &p("top_left", 20, 30), (200, 100), &m),
            Rect {
                x: 15,
                y: 25,
                w: 200,
                h: 100
            }
        );
        // Bottom right: the window's right edge = edge − gap + border.
        let r = rect_of(&SCREEN, &p("br", 20, 30), (200, 100), &m);
        assert_eq!((r.x + r.w, r.y + r.h), (1920 - 20 + 5, 1080 - 30 + 5));
        // Middle: a positive gap goes left/up, the border has no effect.
        let r = rect_of(&SCREEN, &p("middle_middle", 10, 0), (200, 100), &m);
        assert_eq!((r.x, r.y), (960 - 100 - 10, 540 - 50));
        // Scale 2: gap and border are doubled.
        let m2 = Metrics {
            scale: 2.0,
            border: 5,
        };
        assert_eq!(
            rect_of(&SCREEN, &p("top_left", 20, 30), (200, 100), &m2),
            Rect {
                x: 30,
                y: 50,
                w: 200,
                h: 100
            }
        );
    }

    #[test]
    fn placement_round_trips_on_every_alignment() {
        let mons = [
            SCREEN,
            Rect {
                x: 1920,
                y: -200,
                w: 2560,
                h: 1440,
            },
        ];
        for area in mons {
            for a in ov::ALIGNMENTS {
                for m in [
                    Metrics::default(),
                    Metrics {
                        scale: 1.0,
                        border: 0,
                    },
                ] {
                    let r = rect_of(&area, &p(a, 40, 70), (300, 180), &m);
                    let back = placement_of(&area, &r, &m);
                    assert_eq!(rect_of(&area, &back, (300, 180), &m), r, "{a}");
                    assert_eq!(back.alignment, a, "окно у своего угла — тот же угол");
                    assert_eq!((back.gap_x, back.gap_y), (40, 70), "{a}");
                }
            }
        }
    }

    #[test]
    fn placement_picks_nearest_corner_and_rounds_with_scale() {
        let m = Metrics {
            scale: 1.5,
            border: 0,
        };
        // Right third, bottom: the bottom right corner, offsets from it.
        let r = Rect {
            x: 1600,
            y: 900,
            w: 200,
            h: 100,
        };
        let pl = placement_of(&SCREEN, &r, &m);
        assert_eq!(pl.alignment, "bottom_right");
        assert_eq!(
            (pl.gap_x, pl.gap_y),
            (
                (120.0f64 / 1.5).round() as i64,
                (80.0f64 / 1.5).round() as i64
            )
        );
        // The middle of the screen: center, zero offsets.
        let r = Rect {
            x: 860,
            y: 490,
            w: 200,
            h: 100,
        };
        assert_eq!(
            placement_of(
                &SCREEN,
                &r,
                &Metrics {
                    scale: 1.0,
                    border: 0
                }
            ),
            p("middle_middle", 0, 0)
        );
        // The left third, vertically in the middle.
        let r = Rect {
            x: 10,
            y: 500,
            w: 100,
            h: 50,
        };
        assert_eq!(placement_of(&SCREEN, &r, &m).alignment, "middle_left");
    }

    #[test]
    fn settle_clamps_and_snaps() {
        let r = Rect {
            x: -50,
            y: 2000,
            w: 200,
            h: 100,
        };
        assert_eq!(
            settle(&SCREEN, &r, false),
            Rect {
                x: 0,
                y: 980,
                w: 200,
                h: 100
            }
        );
        // Close to an edge: snapped; far away: not; close to the middle: to the middle.
        assert_eq!(
            settle(
                &SCREEN,
                &Rect {
                    x: 15,
                    y: 300,
                    w: 200,
                    h: 100
                },
                true
            )
            .x,
            0
        );
        assert_eq!(
            settle(
                &SCREEN,
                &Rect {
                    x: 1700,
                    y: 300,
                    w: 200,
                    h: 100
                },
                true
            )
            .x,
            1720
        );
        assert_eq!(
            settle(
                &SCREEN,
                &Rect {
                    x: 100,
                    y: 300,
                    w: 200,
                    h: 100
                },
                true
            )
            .x,
            100
        );
        assert_eq!(
            settle(
                &SCREEN,
                &Rect {
                    x: 870,
                    y: 300,
                    w: 200,
                    h: 100
                },
                true
            )
            .x,
            860
        );
        // Without snapping (keyboard): exactly where told.
        assert_eq!(
            settle(
                &SCREEN,
                &Rect {
                    x: 15,
                    y: 300,
                    w: 200,
                    h: 100
                },
                false
            )
            .x,
            15
        );
        // A window larger than the screen goes to the start.
        assert_eq!(
            settle(
                &SCREEN,
                &Rect {
                    x: 100,
                    y: 0,
                    w: 3000,
                    h: 100
                },
                true
            )
            .x,
            0
        );
    }

    fn two_heads() -> Vec<Area> {
        vec![
            Area {
                head: Some(0),
                name: "eDP-1".into(),
                rect: SCREEN,
                primary: true,
            },
            Area {
                head: Some(1),
                name: "HDMI-A-1".into(),
                rect: Rect {
                    x: 1920,
                    y: -200,
                    w: 2560,
                    h: 1440,
                },
                primary: false,
            },
        ]
    }

    #[test]
    fn areas_overlap_head_and_bounds() {
        let a = two_heads();
        assert_eq!(
            area_of(
                &a,
                &Rect {
                    x: 1800,
                    y: 0,
                    w: 300,
                    h: 100
                }
            ),
            Some(1),
            "больше на втором"
        );
        assert_eq!(
            area_of(
                &a,
                &Rect {
                    x: 5000,
                    y: 0,
                    w: 100,
                    h: 100
                }
            ),
            Some(1),
            "вне всех — ближайший"
        );
        assert_eq!(area_of(&[], &SCREEN), None);
        assert_eq!(
            home_area(&a, None, false),
            Some(SCREEN),
            "по умолчанию — номер 0"
        );
        assert_eq!(home_area(&a, Some(1), false), Some(a[1].rect));
        assert_eq!(
            home_area(&a, Some(7), false),
            Some(Rect {
                x: 0,
                y: -200,
                w: 4480,
                h: 1440
            }),
            "вне списка — весь экран"
        );
        assert_eq!(
            home_area(&a, Some(1), true),
            Some(SCREEN),
            "Wayland — первый экран"
        );
    }

    #[test]
    fn drop_writes_head_only_with_several_monitors() {
        let a = two_heads();
        let m = Metrics::default();
        let o = Overrides {
            bg_none: Some(true),
            ..Default::default()
        };
        let r = Rect {
            x: 1920 + 2560 - 210,
            y: -200 + 10,
            w: 200,
            h: 100,
        };
        let (placed, v) = drop_to(&a, None, false, &r, true, &m, &o).unwrap();
        assert_eq!(placed.x, 1920 + 2560 - 200, "прилип к правому краю второго");
        assert_eq!(placed.y, -200, "и к верхнему");
        assert_eq!(v["alignment"], "top_right");
        assert_eq!(v["xinerama_head"], 1);
        assert_eq!(
            (v["gap_x"].as_i64(), v["gap_y"].as_i64()),
            (Some(5), Some(5)),
            "край окна = край экрана: gap = рамка"
        );
        // One monitor: no number is written; Wayland: the screen does not change.
        let (_, v) = drop_to(
            &a[..1],
            None,
            false,
            &Rect {
                x: 0,
                y: 0,
                w: 10,
                h: 10,
            },
            false,
            &m,
            &o,
        )
        .unwrap();
        assert!(v["xinerama_head"].is_null());
        let (placed, v) = drop_to(&a, Some(SCREEN), true, &r, false, &m, &o).unwrap();
        assert!(placed.x + placed.w <= 1920 && v["xinerama_head"].is_null());
    }

    #[test]
    fn effective_uses_conky_defaults_and_marks_unknown() {
        let cfg = ov::parse_config("conky.config = { gap_y = 30 }").unwrap();
        let (pl, head, unknown) = effective(&cfg, &Overrides::default());
        assert_eq!(pl, p("bottom_left", 5, 30));
        assert_eq!((head, unknown), (None, false));
        let cfg = ov::parse_config(
            "local s=2\nconky.config = { alignment = 'none', gap_x = 10 * s, xinerama_head = 1 }",
        )
        .unwrap();
        let (_, head, unknown) = effective(&cfg, &Overrides::default());
        assert!(unknown);
        assert_eq!(head, Some(1));
        let own = Overrides {
            alignment: Some("top_right".into()),
            gap_x: Some(1),
            ..Default::default()
        };
        let (pl, _, unknown) = effective(&cfg, &own);
        assert_eq!(
            (pl.alignment.as_str(), pl.gap_x, unknown),
            ("top_right", 1, false)
        );
    }

    #[test]
    fn border_and_sizes() {
        let cfg = ov::parse_config("conky.config = { border_inner_margin = 10, border_width = x }")
            .unwrap();
        assert_eq!(border_of(&cfg), 10 + 1 + 1);
        let cfg = ov::parse_config("conky.config = { minimum_width = 300, minimum_height = 40 }")
            .unwrap();
        let m = Metrics::default();
        assert_eq!(
            guess_size(&cfg, &Overrides::default(), &m),
            (310, GUESS_SIZE.1)
        );
        assert_eq!(size_from_card(232, 132), Some((200, 100)));
        assert_eq!(size_from_card(640, 200), None, "уменьшенная плитка");
        assert_eq!(size_from_card(30, 30), None);
    }

    #[test]
    fn gui_screens_parse() {
        let a = parse_gui_screens(
            r#"[{"name":"DP-1","x":0,"y":0,"width":2560,"height":1440},{"name":"x","x":2560,"y":0,"width":50,"height":50}]"#,
        );
        assert_eq!(a.len(), 1);
        assert_eq!(
            a[0].rect,
            Rect {
                x: 0,
                y: 0,
                w: 2560,
                h: 1440
            }
        );
        assert!(a[0].primary && a[0].head.is_none());
        assert!(parse_gui_screens("nope").is_empty());
    }

    #[test]
    fn position_value_round_trips_through_set_value() {
        let mut o = Overrides {
            gap_x: Some(3),
            bg_none: Some(true),
            ..Default::default()
        };
        let v =
            serde_json::json!({"alignment": "tr", "gap_x": 40, "gap_y": null, "xinerama_head": 1});
        ov::set_value(&mut o, "position", &v).unwrap();
        assert_eq!(o.alignment.as_deref(), Some("top_right"));
        assert_eq!(
            (o.gap_x, o.gap_y, o.xinerama_head, o.bg_none),
            (Some(40), None, Some(1), Some(true))
        );
        // "Restore": the previous values; null means as the author made it.
        let before = position_value(&Overrides::default());
        ov::set_value(&mut o, "position", &before).unwrap();
        assert_eq!(
            (o.alignment.clone(), o.gap_x, o.xinerama_head),
            (None, None, None)
        );
        assert_eq!(o.bg_none, Some(true), "прочие поля не тронуты");
        assert!(ov::set_value(
            &mut o,
            "position",
            &serde_json::json!({"alignment": "sideways"})
        )
        .is_err());
        assert!(ov::set_value(&mut o, "position", &serde_json::json!(5)).is_err());
    }

    #[test]
    fn unavailable_on_wayland_without_layers() {
        let c = |wayland: bool, de: &str| Ctx {
            home: "/h".into(),
            xdg_config_home: None,
            wayland,
            de: de.into(),
        };
        assert!(unavailable_reason(&c(true, "gnome")).is_some());
        assert!(unavailable_reason(&c(true, "kde")).is_none());
        assert!(unavailable_reason(&c(false, "gnome")).is_none());
    }

    /// One settings file and nothing else.
    struct OneFile(String, String);

    impl LookIo for OneFile {
        fn run(&self, _: &[String]) -> (bool, String) {
            (false, String::new())
        }
        fn have(&self, _: &str) -> bool {
            false
        }
        fn read(&self, path: &str) -> Option<String> {
            (path == self.0).then(|| self.1.clone())
        }
        fn write(&self, _: &str, _: &str) -> bool {
            false
        }
        fn list_dir(&self, _: &str) -> Vec<String> {
            Vec::new()
        }
    }

    /// Ridge V2 (the owner's check of 29.11.2026): a 1210 × 1827 window at an
    /// offset of 2380 on a 1920 × 1080 screen was drawn outside the map, over the
    /// warning and its button. The map's frame now holds it, so the map scales
    /// down; a widget on the screen leaves the frame as the screen.
    #[test]
    fn the_map_frame_holds_a_widget_past_the_edge() {
        crate::i18n::set_language(Some("en"));
        let conf = "/h/.config/conky/RidgeV2/Ridge_full.conf";
        let text = |gap_x: i32| {
            format!(
                "conky.config = {{\n  alignment = 'top_left',\n  gap_x = {gap_x},\n  gap_y = 30,\n}}\n\
                 conky.text = [[x]]\n"
            )
        };
        let ctx = Ctx {
            home: "/h".into(),
            xdg_config_home: None,
            wayland: false,
            de: "mate".into(),
        };
        let screen = Rect {
            x: 0,
            y: 0,
            w: 1920,
            h: 1080,
        };
        let areas = vec![Area {
            head: Some(0),
            name: "eDP-1".into(),
            rect: screen,
            primary: true,
        }];
        let running = vec![(
            "local:conky:RidgeV2".to_string(),
            "Ridge V2".to_string(),
            conf.to_string(),
        )];
        let probe = |_: &str, _: bool| Some(((1210, 1827), SizeFrom::Window));
        let io = OneFile(conf.into(), text(2380));
        let v = map_view(&io, &ctx, areas.clone(), 1.0, &running, None, &probe);
        assert_eq!(v.widgets.len(), 1);
        let w = &v.widgets[0];
        assert!(w.fit.is_some());
        assert!(
            v.bounds.w > screen.w && v.bounds.h > screen.h,
            "{:?}",
            v.bounds
        );
        assert!(v.bounds.x <= w.rect.x && v.bounds.x + v.bounds.w >= w.rect.x + w.rect.w);
        assert!(v.bounds.y <= w.rect.y && v.bounds.y + v.bounds.h >= w.rect.y + w.rect.h);
        assert!(v.bounds.x <= screen.x && v.bounds.x + v.bounds.w >= screen.w);
        // The map is drawn at a smaller scale than for the screen alone.
        let k = |b: &Rect| (560.0 / b.w as f64).min(320.0 / b.h as f64);
        assert!(k(&v.bounds) < k(&screen));
        // On the screen: the frame is the screen.
        let io = OneFile(conf.into(), text(100));
        let probe = |_: &str, _: bool| Some(((400, 300), SizeFrom::Window));
        let v = map_view(&io, &ctx, areas, 1.0, &running, None, &probe);
        assert_eq!(v.bounds, screen);
    }
}
