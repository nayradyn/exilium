//! Dependency-free icon set painted with [`egui::Painter`].
//!
//! Every glyph is a handful of polylines, discs and frames laid out on a
//! 16×16 grid; [`paint`] scales that grid to the requested pixel size, so the
//! icons stay crisp at any DPI and need no image assets, icon fonts, emoji or
//! extra crates. Strokes are 10% of the icon size (≈1.4 px at 14 px) with
//! round caps and round joins, which keeps them legible on a dark surface.
//!
//! Two widgets build on the set:
//!
//! * [`icon_button`] — a square, keyboard-focusable button (tab-focusable and
//!   activatable with Space/Enter through egui's default click handling) with
//!   a tooltip, a subtle hover background and an accent background when
//!   `active`.
//! * [`icon_label`] — an icon followed by a 4 px gap and a text label.

/// Stroke width as a fraction of the painted icon size (≈1.4 px at 14 px).
const STROKE_FRACTION: f32 = 0.1;
/// The icons are designed on a square grid of this many units.
const GRID: f32 = 16.0;
/// Horizontal gap between the icon and its text in [`icon_label`].
const ICON_TEXT_GAP: f32 = 4.0;
/// Square size used by [`icon_button`] when the style has no usable
/// `interact_size`.
const FALLBACK_BUTTON_SIDE: f32 = 22.0;

/// The icons in the set. [`Icon::all`] lists every variant.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Icon {
    /// Circular arrow — reload / re-run.
    Refresh,
    /// Push pin — pinning / sticky.
    Pin,
    /// Gear (ring + six teeth) — settings.
    Settings,
    /// X — dismiss / close.
    Close,
    /// Magnifier — search / filter by query.
    Search,
    /// Bell with clapper — alerts / watchlist.
    Bell,
    /// Closed book — wiki / documentation.
    Book,
    /// Speech bubble with tail — chat / whisper.
    Chat,
    /// Downward chevron — expand / dropdown.
    ChevronDown,
    /// Right chevron — submenu / breadcrumb.
    ChevronRight,
    /// Tick — confirmed / copied.
    Check,
    /// Two overlapping sheets — copy.
    Copy,
    /// Funnel — filter.
    Filter,
    /// Plus — add / expand.
    Plus,
    /// Minus — remove / collapse.
    Minus,
    /// Eye with pupil — show.
    Eye,
    /// Eye with a slash — hide.
    EyeOff,
    /// Triangle with exclamation mark — warning.
    Warning,
}

impl Icon {
    /// Every icon in the set, in declaration order.
    pub const fn all() -> [Icon; 18] {
        [
            Icon::Refresh,
            Icon::Pin,
            Icon::Settings,
            Icon::Close,
            Icon::Search,
            Icon::Bell,
            Icon::Book,
            Icon::Chat,
            Icon::ChevronDown,
            Icon::ChevronRight,
            Icon::Check,
            Icon::Copy,
            Icon::Filter,
            Icon::Plus,
            Icon::Minus,
            Icon::Eye,
            Icon::EyeOff,
            Icon::Warning,
        ]
    }
}

// ---------------------------------------------------------------------------
// Geometry
// ---------------------------------------------------------------------------

/// A point in icon-grid space: `(0,0)` is the top-left of the 16×16 grid.
#[derive(Clone, Copy, Debug, PartialEq)]
struct P {
    x: f32,
    y: f32,
}

impl P {
    const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    /// Point on a circle around `c`: `deg` grows clockwise, 0° is +x, 90° is
    /// down (screen coordinates).
    fn polar(c: P, r: f32, deg: f32) -> Self {
        let a = deg.to_radians();
        Self::new(c.x + r * a.cos(), c.y + r * a.sin())
    }
}

/// A drawing primitive in grid space. `paint` expands each one into painter
/// calls; nothing here allocates GPU resources or image data.
#[derive(Clone, Debug)]
enum Prim {
    /// Open polyline, stroked with round caps and joins.
    Line(Vec<P>),
    /// Closed polyline, stroked with round joins.
    Closed(Vec<P>),
    /// Filled disc (`radius` in grid units, floored to the stroke radius so
    /// tiny dots stay visible).
    Disc(P, f32),
    /// Stroked circle (`radius` in grid units).
    Ring(P, f32),
    /// Stroked rounded rectangle between two opposite corners, with a corner
    /// radius in grid units.
    Frame(P, P, f32),
    /// Filled triangle (arrow heads).
    Tri(P, P, P),
}

/// Sample an arc of `steps` segments (so `steps + 1` points) around `c`.
fn arc(c: P, r: f32, from_deg: f32, to_deg: f32, steps: usize) -> Vec<P> {
    let steps = steps.max(1);
    (0..=steps)
        .map(|i| {
            let t = i as f32 / steps as f32;
            P::polar(c, r, from_deg + (to_deg - from_deg) * t)
        })
        .collect()
}

/// Sample a quadratic Bézier from `a` to `b` bending towards `ctrl`.
fn quad(a: P, ctrl: P, b: P, steps: usize) -> Vec<P> {
    let steps = steps.max(1);
    (0..=steps)
        .map(|i| {
            let t = i as f32 / steps as f32;
            let u = 1.0 - t;
            P::new(
                u * u * a.x + 2.0 * u * t * ctrl.x + t * t * b.x,
                u * u * a.y + 2.0 * u * t * ctrl.y + t * t * b.y,
            )
        })
        .collect()
}

/// Arrow head for [`Icon::Refresh`]: a filled triangle whose tip sits at
/// `deg` on the circle around `c`, pointing along the clockwise tangent.
fn arrow_head(c: P, r: f32, deg: f32, len: f32, half_width: f32) -> Prim {
    let a = deg.to_radians();
    let tangent = P::new(-a.sin(), a.cos());
    let normal = P::new(tangent.y, -tangent.x);
    let tip = P::polar(c, r, deg);
    let back = P::new(tip.x - tangent.x * len, tip.y - tangent.y * len);
    Prim::Tri(
        tip,
        P::new(back.x + normal.x * half_width, back.y + normal.y * half_width),
        P::new(back.x - normal.x * half_width, back.y - normal.y * half_width),
    )
}

/// The almond outline shared by [`Icon::Eye`] and [`Icon::EyeOff`].
fn eye_outline() -> Vec<P> {
    let left = P::new(2.8, 8.0);
    let right = P::new(13.2, 8.0);
    let upper = quad(left, P::new(8.0, 3.0), right, 8);
    let lower = quad(right, P::new(8.0, 13.0), left, 8);
    let mut pts = upper;
    pts.extend(lower[1..lower.len() - 1].iter().copied());
    pts
}

/// The primitives composing `icon`, in grid space. Kept free of pixel sizes
/// so [`paint`] and [`shape_count`] can share one definition.
fn prims(icon: Icon) -> Vec<Prim> {
    match icon {
        Icon::Refresh => vec![
            // arc with a gap at the top...
            Prim::Line(arc(P::new(8.0, 8.0), 5.2, 302.0, 588.0, 18)),
            // ...closed by an arrow head pointing clockwise into the gap
            arrow_head(P::new(8.0, 8.0), 5.2, 264.0, 3.2, 2.0),
        ],
        Icon::Pin => vec![
            // wide head bar, solid tapered body, needle
            Prim::Line(vec![P::new(3.4, 3.0), P::new(12.6, 3.0)]),
            Prim::Tri(P::new(4.7, 4.7), P::new(11.3, 4.7), P::new(8.0, 9.6)),
            Prim::Line(vec![P::new(8.0, 9.6), P::new(8.0, 13.6)]),
        ],
        Icon::Settings => {
            let c = P::new(8.0, 8.0);
            let mut out = vec![Prim::Ring(c, 3.5)];
            for i in 0..6 {
                let deg = i as f32 * 60.0;
                out.push(Prim::Line(vec![
                    P::polar(c, 4.3, deg),
                    P::polar(c, 6.3, deg),
                ]));
            }
            out
        }
        Icon::Close => vec![
            Prim::Line(vec![P::new(4.0, 4.0), P::new(12.0, 12.0)]),
            Prim::Line(vec![P::new(12.0, 4.0), P::new(4.0, 12.0)]),
        ],
        Icon::Search => vec![
            Prim::Ring(P::new(7.0, 7.0), 4.0),
            Prim::Line(vec![P::new(9.9, 9.9), P::new(13.6, 13.6)]),
        ],
        Icon::Bell => {
            let mut body = vec![P::new(3.5, 11.0), P::new(5.0, 9.2)];
            body.extend(arc(P::new(8.0, 6.4), 3.0, 180.0, 360.0, 8));
            body.push(P::new(11.0, 9.2));
            body.push(P::new(12.5, 11.0));
            vec![Prim::Closed(body), Prim::Disc(P::new(8.0, 13.3), 0.8)]
        }
        Icon::Book => vec![
            // cover, spine fold, and two lines of "text" on the front
            Prim::Frame(P::new(3.4, 2.9), P::new(12.6, 13.1), 0.8),
            Prim::Line(vec![P::new(5.8, 2.9), P::new(5.8, 13.1)]),
            Prim::Line(vec![P::new(7.6, 5.9), P::new(11.0, 5.9)]),
            Prim::Line(vec![P::new(7.6, 8.5), P::new(10.4, 8.5)]),
        ],
        Icon::Chat => vec![
            Prim::Frame(P::new(2.8, 3.4), P::new(13.2, 10.8), 2.0),
            Prim::Line(vec![
                P::new(5.8, 10.8),
                P::new(5.2, 13.4),
                P::new(9.4, 10.8),
            ]),
        ],
        Icon::ChevronDown => vec![Prim::Line(vec![
            P::new(4.2, 6.0),
            P::new(8.0, 9.8),
            P::new(11.8, 6.0),
        ])],
        Icon::ChevronRight => vec![Prim::Line(vec![
            P::new(6.0, 4.2),
            P::new(9.8, 8.0),
            P::new(6.0, 11.8),
        ])],
        Icon::Check => vec![Prim::Line(vec![
            P::new(3.6, 8.4),
            P::new(6.8, 11.6),
            P::new(12.6, 4.4),
        ])],
        Icon::Copy => vec![
            Prim::Line(vec![
                P::new(5.4, 2.9),
                P::new(13.1, 2.9),
                P::new(13.1, 10.6),
            ]),
            Prim::Frame(P::new(2.9, 5.4), P::new(10.6, 13.1), 1.0),
        ],
        Icon::Filter => vec![Prim::Closed(vec![
            P::new(2.9, 3.8),
            P::new(13.1, 3.8),
            P::new(9.6, 8.6),
            P::new(9.6, 13.2),
            P::new(6.4, 13.2),
            P::new(6.4, 8.6),
        ])],
        Icon::Plus => vec![
            Prim::Line(vec![P::new(8.0, 3.8), P::new(8.0, 12.2)]),
            Prim::Line(vec![P::new(3.8, 8.0), P::new(12.2, 8.0)]),
        ],
        Icon::Minus => vec![Prim::Line(vec![P::new(3.8, 8.0), P::new(12.2, 8.0)])],
        Icon::Eye => vec![
            Prim::Closed(eye_outline()),
            Prim::Disc(P::new(8.0, 8.0), 1.6),
        ],
        Icon::EyeOff => vec![
            Prim::Closed(eye_outline()),
            Prim::Line(vec![P::new(2.4, 13.6), P::new(13.6, 2.4)]),
        ],
        Icon::Warning => vec![
            Prim::Closed(vec![
                P::new(8.0, 3.0),
                P::new(13.8, 13.6),
                P::new(2.2, 13.6),
            ]),
            Prim::Line(vec![P::new(8.0, 6.4), P::new(8.0, 9.6)]),
            Prim::Disc(P::new(8.0, 11.5), 0.65),
        ],
    }
}

// ---------------------------------------------------------------------------
// Painting
// ---------------------------------------------------------------------------

/// Where the geometry walker sends its pixel-space output. Implemented by
/// [`PainterSink`] (real painting) and, in tests, by a counter.
trait Sink {
    fn segment(&mut self, from: egui::Pos2, to: egui::Pos2);
    fn dot(&mut self, at: egui::Pos2);
    fn ring(&mut self, center: egui::Pos2, radius: f32);
    fn disc(&mut self, center: egui::Pos2, radius: f32);
    fn frame(&mut self, min: egui::Pos2, max: egui::Pos2, corner_radius: f32);
    fn tri(&mut self, a: egui::Pos2, b: egui::Pos2, c: egui::Pos2);
}

struct PainterSink<'a> {
    painter: &'a egui::Painter,
    stroke: egui::Stroke,
    dot_radius: f32,
}

impl Sink for PainterSink<'_> {
    fn segment(&mut self, from: egui::Pos2, to: egui::Pos2) {
        self.painter.line_segment([from, to], self.stroke);
    }

    fn dot(&mut self, at: egui::Pos2) {
        // Round caps and joins: one disc per vertex hides the segment seams.
        self.painter
            .circle_filled(at, self.dot_radius, self.stroke.color);
    }

    fn ring(&mut self, center: egui::Pos2, radius: f32) {
        if radius > 0.0 {
            self.painter.circle_stroke(center, radius, self.stroke);
        }
    }

    fn disc(&mut self, center: egui::Pos2, radius: f32) {
        self.painter.circle_filled(
            center,
            radius.max(self.dot_radius),
            self.stroke.color,
        );
    }

    fn frame(&mut self, min: egui::Pos2, max: egui::Pos2, corner_radius: f32) {
        let rect = egui::Rect::from_min_max(min, max);
        self.painter.rect_stroke(
            rect,
            corner_radius,
            self.stroke,
            egui::StrokeKind::Middle,
        );
    }

    fn tri(&mut self, a: egui::Pos2, b: egui::Pos2, c: egui::Pos2) {
        self.painter
            .add(egui::Shape::convex_polygon(vec![a, b, c], self.stroke.color, egui::Stroke::NONE));
    }
}

/// Counts draw calls; used by [`shape_count`].
struct CountingSink {
    count: usize,
}

impl Sink for CountingSink {
    fn segment(&mut self, _from: egui::Pos2, _to: egui::Pos2) {
        self.count += 1;
    }

    fn dot(&mut self, _at: egui::Pos2) {
        self.count += 1;
    }

    fn ring(&mut self, _center: egui::Pos2, _radius: f32) {
        self.count += 1;
    }

    fn disc(&mut self, _center: egui::Pos2, _radius: f32) {
        self.count += 1;
    }

    fn frame(&mut self, _min: egui::Pos2, _max: egui::Pos2, _corner_radius: f32) {
        self.count += 1;
    }

    fn tri(&mut self, _a: egui::Pos2, _b: egui::Pos2, _c: egui::Pos2) {
        self.count += 1;
    }
}

/// Walk `icon`'s primitives, converting grid units to pixels and emitting
/// them to `sink`. `scale` is pixels per grid unit.
fn walk(icon: Icon, center: egui::Pos2, scale: f32, sink: &mut impl Sink) {
    let map = |p: P| {
        egui::pos2(
            center.x + (p.x - GRID * 0.5) * scale,
            center.y + (p.y - GRID * 0.5) * scale,
        )
    };
    for prim in prims(icon) {
        match prim {
            Prim::Line(pts) => stroke_poly(&pts, false, &map, sink),
            Prim::Closed(pts) => stroke_poly(&pts, true, &map, sink),
            Prim::Disc(p, r) => sink.disc(map(p), r * scale),
            Prim::Ring(p, r) => sink.ring(map(p), r * scale),
            Prim::Frame(min, max, radius) => {
                sink.frame(map(min), map(max), radius * scale);
            }
            Prim::Tri(a, b, c) => sink.tri(map(a), map(b), map(c)),
        }
    }
}

/// Stroke a polyline as individual segments plus a disc at every vertex, so
/// caps and joins are round regardless of the tessellator.
fn stroke_poly(
    pts: &[P],
    close: bool,
    map: &impl Fn(P) -> egui::Pos2,
    sink: &mut impl Sink,
) {
    if pts.is_empty() {
        return;
    }
    let px: Vec<egui::Pos2> = pts.iter().map(|p| map(*p)).collect();
    if px.len() == 1 {
        sink.dot(px[0]);
        return;
    }
    for w in px.windows(2) {
        sink.segment(w[0], w[1]);
    }
    if close && px.len() > 2 {
        sink.segment(px[px.len() - 1], px[0]);
    }
    for p in &px {
        sink.dot(*p);
    }
}

/// Paint `icon` centred on `center`, occupying a square of `size` pixels.
///
/// Stroke width is `size * 0.1` (≈1.4 px at 14 px) with round caps and joins.
/// A `size` that is zero, negative, non-finite or non-positive draws nothing
/// and never panics.
pub fn paint(
    painter: &egui::Painter,
    center: egui::Pos2,
    size: f32,
    icon: Icon,
    color: egui::Color32,
) {
    if !(size > 0.0) || !size.is_finite() {
        return;
    }
    let stroke_width = size * STROKE_FRACTION;
    let mut sink = PainterSink {
        painter,
        stroke: egui::Stroke::new(stroke_width, color),
        dot_radius: stroke_width * 0.5,
    };
    walk(icon, center, size / GRID, &mut sink);
}

/// Number of painter draw calls [`paint`] issues for `icon` at a valid size.
///
/// Test helper: it runs the same geometry walk as [`paint`], so an icon that
/// returned `0` here would paint nothing. Every [`Icon`] must return at least
/// one.
pub fn shape_count(icon: Icon) -> usize {
    let mut sink = CountingSink { count: 0 };
    walk(icon, egui::Pos2::ZERO, 1.0, &mut sink);
    sink.count
}

// ---------------------------------------------------------------------------
// Widgets
// ---------------------------------------------------------------------------

/// Side length of the square [`icon_button`] allocates: the style's
/// `interact_size.y`, or [`FALLBACK_BUTTON_SIDE`] when that is unusable.
fn button_side(ui: &egui::Ui) -> f32 {
    let side = ui.spacing().interact_size.y;
    if side.is_finite() && side > 0.0 {
        side
    } else {
        FALLBACK_BUTTON_SIDE
    }
}

/// A square, keyboard-focusable icon button.
///
/// Allocates exactly `interact_size` squared (falling back to 22 px), paints
/// `icon` centred in it, and shows `tooltip` on hover. The icon uses
/// `weak_text_color()` normally and `text_color()` while hovered or `active`;
/// hover adds a subtle rounded background in the line colour at low alpha,
/// and `active` uses the selection accent at low alpha. Focus is egui's
/// default: the button takes tab focus, is activated by Space/Enter and
/// exposes its `tooltip` as its accessible label.
pub fn icon_button(
    ui: &mut egui::Ui,
    icon: Icon,
    tooltip: &str,
    active: bool,
) -> egui::Response {
    let side = button_side(ui);
    let (rect, response) =
        ui.allocate_exact_size(egui::Vec2::splat(side), egui::Sense::click());

    if ui.is_rect_visible(rect) {
        let visuals = ui.visuals();
        let hovered = response.hovered();
        let focused = response.has_focus();
        let radius = (side * 0.16).clamp(2.0, 6.0);
        let accent = visuals.selection.bg_fill;
        let line = visuals.widgets.noninteractive.bg_stroke.color;

        let painter = ui.painter();
        if active {
            let alpha = if hovered { 0.34 } else { 0.22 };
            painter.rect_filled(rect, radius, accent.gamma_multiply(alpha));
        } else if hovered {
            painter.rect_filled(rect, radius, line.gamma_multiply(0.14));
        }
        if focused {
            painter.rect_stroke(
                rect,
                radius,
                egui::Stroke::new(1.0_f32, accent.gamma_multiply(0.9)),
                egui::StrokeKind::Inside,
            );
        }

        let color = if hovered || active {
            visuals.text_color()
        } else {
            visuals.weak_text_color()
        };
        // Keep the glyph inside the square and at least 12 px so a 14 px icon
        // set still reads at the default 18 px interact size.
        let icon_size = (side * 0.62).clamp(12.0, 20.0).min(side - 4.0);
        paint(painter, rect.center(), icon_size, icon, color);
    }

    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::Button,
            ui.is_enabled(),
            active,
            tooltip,
        )
    });
    response.on_hover_text(tooltip)
}

/// An icon, a 4 px gap, and `text` laid out on one row in `color`.
///
/// Returns the response of the row, which spans the icon and the label.
pub fn icon_label(
    ui: &mut egui::Ui,
    icon: Icon,
    text: &str,
    color: egui::Color32,
) -> egui::Response {
    let icon_size = ui.spacing().icon_width.max(10.0);
    let response = ui
        .horizontal(|ui| {
            // The gap below is explicit, so drop the layout's item spacing.
            ui.spacing_mut().item_spacing.x = 0.0;
            let (rect, _) = ui.allocate_exact_size(
                egui::Vec2::splat(icon_size),
                egui::Sense::hover(),
            );
            paint(ui.painter(), rect.center(), icon_size, icon, color);
            ui.add_space(ICON_TEXT_GAP);
            ui.label(egui::RichText::new(text).color(color));
        })
        .response;
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Label, ui.is_enabled(), text)
    });
    response
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    fn raw_input() -> egui::RawInput {
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(400.0, 300.0),
            )),
            ..Default::default()
        }
    }

    fn run<R>(ctx: &egui::Context, f: impl FnMut(&mut egui::Ui) -> R) -> R {
        let slot = RefCell::new(None);
        let mut f = Some(f);
        let _ = ctx.run(raw_input(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                if let Some(f) = f.as_mut() {
                    *slot.borrow_mut() = Some(f(ui));
                }
            });
        });
        slot.into_inner().expect("the panel closure runs every frame")
    }

    /// Paint one icon on its own layer so `out.shapes` contains only that
    /// icon's shapes.
    fn paint_solo(size: f32, icon: Icon) -> egui::FullOutput {
        let ctx = egui::Context::default();
        ctx.run(raw_input(), |ctx| {
            let painter = ctx.layer_painter(egui::LayerId::new(
                egui::Order::Background,
                egui::Id::new("icon-under-test"),
            ));
            paint(&painter, egui::pos2(80.0, 80.0), size, icon, egui::Color32::WHITE);
        })
    }

    #[test]
    fn all_lists_eighteen_distinct_icons() {
        let all = Icon::all();
        assert_eq!(all.len(), 18);
        let unique: std::collections::HashSet<_> = all.iter().copied().collect();
        assert_eq!(unique.len(), 18);
        for icon in all {
            assert!(shape_count(icon) > 0, "{icon:?} paints no shapes");
        }
    }

    #[test]
    fn every_icon_paints_at_12_14_and_20_px() {
        for size in [12.0_f32, 14.0, 20.0] {
            let ctx = egui::Context::default();
            let out = ctx.run(raw_input(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    for (i, icon) in Icon::all().into_iter().enumerate() {
                        let center = egui::pos2(
                            24.0 + (i % 6) as f32 * 40.0,
                            24.0 + (i / 6) as f32 * 40.0,
                        );
                        paint(ui.painter(), center, size, icon, egui::Color32::WHITE);
                    }
                });
            });
            assert!(!out.shapes.is_empty());
        }
    }

    #[test]
    fn painted_shape_count_matches_shape_count_helper() {
        for icon in Icon::all() {
            let out = paint_solo(14.0, icon);
            assert!(
                !out.shapes.is_empty(),
                "{icon:?} emitted no shapes through a recording painter"
            );
            assert_eq!(
                out.shapes.len(),
                shape_count(icon),
                "{icon:?}: painter calls disagree with shape_count"
            );
        }
    }

    #[test]
    fn zero_negative_and_non_finite_sizes_paint_nothing() {
        for size in [0.0_f32, -1.0, -14.0, f32::NAN, f32::INFINITY] {
            for icon in Icon::all() {
                let out = paint_solo(size, icon);
                assert!(
                    out.shapes.is_empty(),
                    "{icon:?} drew shapes at size {size}"
                );
            }
        }
    }

    #[test]
    fn paint_stays_inside_the_requested_square() {
        for icon in Icon::all() {
            let size = 14.0_f32;
            let out = paint_solo(size, icon);
            let center = egui::pos2(80.0, 80.0);
            // Half the icon plus half a stroke (and the round cap) of slack.
            let limit = size * 0.5 + size * STROKE_FRACTION;
            for clipped in &out.shapes {
                let rect = clipped.shape.visual_bounding_rect();
                assert!(
                    rect.min.x >= center.x - limit && rect.max.x <= center.x + limit,
                    "{icon:?} escapes horizontally: {rect:?}"
                );
                assert!(
                    rect.min.y >= center.y - limit && rect.max.y <= center.y + limit,
                    "{icon:?} escapes vertically: {rect:?}"
                );
            }
        }
    }

    #[test]
    fn icon_button_allocates_a_square_of_interact_size() {
        let ctx = egui::Context::default();
        let response = run(&ctx, |ui| icon_button(ui, Icon::Settings, "Settings", false));
        let side = ctx.style().spacing.interact_size.y;
        assert_eq!(response.rect.width(), side);
        assert_eq!(response.rect.height(), side);
        assert!(response.sense.senses_click());
        assert!(!response.clicked());
    }

    #[test]
    fn icon_button_is_hoverable_and_clickable() {
        let ctx = egui::Context::default();
        let first = run(&ctx, |ui| icon_button(ui, Icon::Pin, "Pin item", false));
        let center = first.rect.center();

        let frame = |events: Vec<egui::Event>| {
            let input = egui::RawInput {
                events,
                ..raw_input()
            };
            let slot = RefCell::new(None);
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    *slot.borrow_mut() = Some(icon_button(ui, Icon::Pin, "Pin item", false));
                });
            });
            slot.into_inner().expect("panel ran")
        };

        let hovered = frame(vec![egui::Event::PointerMoved(center)]);
        assert!(hovered.hovered(), "button should report hover");
        assert!(!hovered.clicked());

        let pressed = frame(vec![egui::Event::PointerButton {
            pos: center,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::default(),
        }]);
        assert!(!pressed.clicked());

        let released = frame(vec![egui::Event::PointerButton {
            pos: center,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::default(),
        }]);
        assert!(released.clicked(), "release over the button should click");
    }

    #[test]
    fn icon_button_activates_from_the_keyboard_when_focused() {
        let ctx = egui::Context::default();
        let first = run(&ctx, |ui| icon_button(ui, Icon::Bell, "Alerts", true));
        ctx.memory_mut(|m| m.request_focus(first.id));

        let input = egui::RawInput {
            events: vec![egui::Event::Key {
                key: egui::Key::Space,
                physical_key: Some(egui::Key::Space),
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::default(),
            }],
            ..raw_input()
        };
        let slot = RefCell::new(None);
        let _ = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                *slot.borrow_mut() = Some(icon_button(ui, Icon::Bell, "Alerts", true));
            });
        });
        let response = slot.into_inner().expect("panel ran");
        assert!(response.has_focus(), "button should keep keyboard focus");
        assert!(response.clicked(), "Space should activate the focused button");
    }

    #[test]
    fn icon_button_active_state_also_paints_without_a_hover() {
        let ctx = egui::Context::default();
        let response = run(&ctx, |ui| icon_button(ui, Icon::Check, "Copied", true));
        assert!(!response.hovered());
        assert!(!response.clicked());
        assert_eq!(response.rect.width(), response.rect.height());
    }

    #[test]
    fn icon_label_contains_the_text_next_to_the_icon() {
        let ctx = egui::Context::default();
        let out = ctx.run(raw_input(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                icon_label(ui, Icon::Pin, "Pinned", egui::Color32::WHITE);
            });
        });
        let has_text = out.shapes.iter().any(|clipped| {
            matches!(&clipped.shape, egui::Shape::Text(text) if text.galley.text() == "Pinned")
        });
        assert!(has_text, "the label text must be laid out");

        let response = run(&ctx, |ui| {
            icon_label(ui, Icon::Pin, "Pinned", egui::Color32::WHITE)
        });
        assert!(response.rect.width() > ICON_TEXT_GAP);
        assert!(response.rect.height() > 0.0);
    }

    #[test]
    fn icon_label_puts_a_four_pixel_gap_between_icon_and_text() {
        let text_x = |with_icon: bool| -> f32 {
            let ctx = egui::Context::default();
            let out = ctx.run(raw_input(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    if with_icon {
                        let _ = icon_label(ui, Icon::Book, "Docs", egui::Color32::WHITE);
                    } else {
                        ui.label(egui::RichText::new("Docs"));
                    }
                });
            });
            out.shapes
                .iter()
                .find_map(|clipped| match &clipped.shape {
                    egui::Shape::Text(text) if text.galley.text() == "Docs" => Some(text.pos.x),
                    _ => None,
                })
                .expect("label text was laid out")
        };

        let ctx = egui::Context::default();
        let icon_size = ctx.style().spacing.icon_width.max(10.0);
        let delta = text_x(true) - text_x(false);
        assert!(
            (delta - (icon_size + ICON_TEXT_GAP)).abs() < 0.5,
            "icon + gap should be {icon_size} + {ICON_TEXT_GAP} px, got {delta}"
        );
    }

    #[test]
    #[ignore]
    fn ascii_preview() {
        fn seg_dist(p: P, a: P, b: P) -> f32 {
            let vx = b.x - a.x;
            let vy = b.y - a.y;
            let len2 = vx * vx + vy * vy;
            let t = if len2 <= f32::EPSILON {
                0.0
            } else {
                (((p.x - a.x) * vx + (p.y - a.y) * vy) / len2).clamp(0.0, 1.0)
            };
            let cx = a.x + vx * t;
            let cy = a.y + vy * t;
            ((p.x - cx).powi(2) + (p.y - cy).powi(2)).sqrt()
        }
        fn poly_dist(p: P, pts: &[P], close: bool) -> f32 {
            let mut d = f32::MAX;
            for w in pts.windows(2) {
                d = d.min(seg_dist(p, w[0], w[1]));
            }
            if close && pts.len() > 2 {
                d = d.min(seg_dist(p, pts[pts.len() - 1], pts[0]));
            }
            d
        }
        fn frame_dist(p: P, min: P, max: P) -> f32 {
            let cx = p.x.clamp(min.x, max.x);
            let cy = p.y.clamp(min.y, max.y);
            // distance to the boundary of the rect
            let inside = p.x >= min.x && p.x <= max.x && p.y >= min.y && p.y <= max.y;
            if inside {
                (p.x - min.x).min(max.x - p.x).min(p.y - min.y).min(max.y - p.y).abs()
            } else {
                ((p.x - cx).powi(2) + (p.y - cy).powi(2)).sqrt()
            }
        }
        const N: usize = 40;
        let half_stroke = 16.0 * STROKE_FRACTION * 0.5;
        for icon in Icon::all() {
            println!("--- {icon:?} ---");
            let prims = prims(icon);
            for j in 0..N {
                let mut row = String::new();
                for i in 0..N {
                    let p = P::new((i as f32 + 0.5) * 16.0 / N as f32, (j as f32 + 0.5) * 16.0 / N as f32);
                    let mut ink = false;
                    for prim in &prims {
                        match prim {
                            Prim::Line(pts) => ink |= poly_dist(p, pts, false) <= half_stroke,
                            Prim::Closed(pts) => ink |= poly_dist(p, pts, true) <= half_stroke,
                            Prim::Disc(c, r) => ink |= ((p.x - c.x).powi(2) + (p.y - c.y).powi(2)).sqrt() <= r.max(half_stroke),
                            Prim::Ring(c, r) => {
                                let d = ((p.x - c.x).powi(2) + (p.y - c.y).powi(2)).sqrt();
                                ink |= (d - r).abs() <= half_stroke;
                            }
                            Prim::Frame(min, max, _) => ink |= frame_dist(p, *min, *max) <= half_stroke,
                            Prim::Tri(a, b, c) => {
                                let s1 = (b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x);
                                let s2 = (c.x - b.x) * (p.y - b.y) - (c.y - b.y) * (p.x - b.x);
                                let s3 = (a.x - c.x) * (p.y - c.y) - (a.y - c.y) * (p.x - c.x);
                                ink |= (s1 >= 0.0 && s2 >= 0.0 && s3 >= 0.0) || (s1 <= 0.0 && s2 <= 0.0 && s3 <= 0.0);
                            }
                        }
                    }
                    row.push(if ink { '#' } else { '.' });
                }
                println!("{row}");
            }
        }
    }

    #[test]
    #[ignore]
    fn dump_ppm() {
        fn seg_dist(p: P, a: P, b: P) -> f32 {
            let vx = b.x - a.x;
            let vy = b.y - a.y;
            let len2 = vx * vx + vy * vy;
            let t = if len2 <= f32::EPSILON { 0.0 } else { (((p.x - a.x) * vx + (p.y - a.y) * vy) / len2).clamp(0.0, 1.0) };
            let cx = a.x + vx * t;
            let cy = a.y + vy * t;
            ((p.x - cx).powi(2) + (p.y - cy).powi(2)).sqrt()
        }
        fn poly_dist(p: P, pts: &[P], close: bool) -> f32 {
            let mut d = f32::MAX;
            for w in pts.windows(2) { d = d.min(seg_dist(p, w[0], w[1])); }
            if close && pts.len() > 2 { d = d.min(seg_dist(p, pts[pts.len() - 1], pts[0])); }
            d
        }
        fn frame_dist(p: P, min: P, max: P) -> f32 {
            let inside = p.x >= min.x && p.x <= max.x && p.y >= min.y && p.y <= max.y;
            if inside {
                (p.x - min.x).min(max.x - p.x).min(p.y - min.y).min(max.y - p.y)
            } else {
                let cx = p.x.clamp(min.x, max.x);
                let cy = p.y.clamp(min.y, max.y);
                ((p.x - cx).powi(2) + (p.y - cy).powi(2)).sqrt()
            }
        }
        fn tri_inside(p: P, a: P, b: P, c: P) -> bool {
            let s1 = (b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x);
            let s2 = (c.x - b.x) * (p.y - b.y) - (c.y - b.y) * (p.x - b.x);
            let s3 = (a.x - c.x) * (p.y - c.y) - (a.y - c.y) * (p.x - c.x);
            (s1 >= 0.0 && s2 >= 0.0 && s3 >= 0.0) || (s1 <= 0.0 && s2 <= 0.0 && s3 <= 0.0)
        }
        fn ink(prims: &[Prim], p: P, half_stroke: f32) -> bool {
            for prim in prims {
                match prim {
                    Prim::Line(pts) => if poly_dist(p, pts, false) <= half_stroke { return true; },
                    Prim::Closed(pts) => if poly_dist(p, pts, true) <= half_stroke { return true; },
                    Prim::Disc(c, r) => if ((p.x - c.x).powi(2) + (p.y - c.y).powi(2)).sqrt() <= r.max(half_stroke) { return true; },
                    Prim::Ring(c, r) => {
                        let d = ((p.x - c.x).powi(2) + (p.y - c.y).powi(2)).sqrt();
                        if (d - r).abs() <= half_stroke { return true; }
                    }
                    Prim::Frame(min, max, _) => if frame_dist(p, *min, *max) <= half_stroke { return true; },
                    Prim::Tri(a, b, c) => if tri_inside(p, *a, *b, *c) { return true; },
                }
            }
            false
        }
        // Render every icon at `icon_px` pixels inside `cell` px cells, in a 6x3 grid.
        let render = |icon_px: f32, cell: usize| -> (usize, usize, Vec<u8>) {
            let cols = 6;
            let rows = 3;
            let (w, h) = (cols * cell, rows * cell);
            let mut buf = vec![18u8; w * h * 3];
            for (idx, icon) in Icon::all().into_iter().enumerate() {
                let prims = prims(icon);
                let half_stroke = 16.0 * STROKE_FRACTION * 0.5;
                let (cx0, cy0) = ((idx % cols) * cell, (idx / cols) * cell);
                let px_per_unit = icon_px / 16.0;
                for y in 0..cell {
                    for x in 0..cell {
                        let mut cover = 0.0_f32;
                        const SS: usize = 3;
                        for sy in 0..SS {
                            for sx in 0..SS {
                                let fx = x as f32 + (sx as f32 + 0.5) / SS as f32;
                                let fy = y as f32 + (sy as f32 + 0.5) / SS as f32;
                                let gx = 8.0 + (fx - cell as f32 * 0.5) / px_per_unit;
                                let gy = 8.0 + (fy - cell as f32 * 0.5) / px_per_unit;
                                if ink(&prims, P::new(gx, gy), half_stroke) { cover += 1.0; }
                            }
                        }
                        cover /= (SS * SS) as f32;
                        let v = (18.0 + cover * 220.0).min(255.0) as u8;
                        let o = ((cy0 + y) * w + cx0 + x) * 3;
                        buf[o] = v;
                        buf[o + 1] = v;
                        buf[o + 2] = v;
                    }
                }
            }
            (w, h, buf)
        };
        let write_ppm = |path: &str, w: usize, h: usize, buf: &[u8]| {
            let mut out = format!("P6\n{w} {h}\n255\n").into_bytes();
            out.extend_from_slice(buf);
            std::fs::write(path, out).unwrap();
        };
        let dir = std::env::var("ICON_DUMP_DIR").unwrap_or_else(|_| "/tmp".to_owned());
        let (w, h, buf) = render(88.0, 120);
        write_ppm(&format!("{dir}/icons-big.ppm"), w, h, &buf);
        let (w, h, buf) = render(14.0, 20);
        write_ppm(&format!("{dir}/icons-14.ppm"), w, h, &buf);
        let (w, h, buf) = render(12.0, 18);
        write_ppm(&format!("{dir}/icons-12.ppm"), w, h, &buf);
    }
}
