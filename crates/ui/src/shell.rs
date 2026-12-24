//! The application frame of the reworked overlay: navigation rail, title slot,
//! two-column surface with a draggable divider, and the status row.
//!
//! Implements the fixed layout from `docs/UI_REWORK.md` §2 using only the
//! published [`crate::design::Tokens`], [`crate::icons`] and [`crate::chrome`]
//! vocabulary. The frame owns navigation state ([`ShellState`]) and translates
//! pointer/keyboard interaction into the existing [`UiAction`] enum; it never
//! invents new actions or edits content views.
//!
//! ```no_run
//! use exilium_ui::design::Tokens;
//! use exilium_ui::shell::{self, ShellState, StatusSpec, TitleSpec, View};
//! use exilium_ui::icons::Icon;
//!
//! let t = Tokens::dark();
//! let mut state = ShellState::new();
//! let actions_off = [("refresh", Icon::Refresh, "Refresh", false)];
//! # let ctx = egui::Context::default();
//! # let _ = ctx.run(Default::default(), |ctx| {
//! egui::CentralPanel::default().show(ctx, |ui| {
//!     let actions = shell::render_shell(
//!         ui,
//!         &t,
//!         &mut state,
//!         TitleSpec {
//!             title: "Storm Crown",
//!             name_color: t.accent,
//!             subtitle: Some("RARE · ILVL 82"),
//!             actions: &actions_off,
//!         },
//!         StatusSpec {
//!             message: "12 listings, cheapest 4 divine",
//!             kind: exilium_ui::StatusKind::Success,
//!             shortcuts: &["Ctrl+D copy", "F5 refresh"],
//!         },
//!         |ui, layout| {
//!             if let Some((_left, _right)) = layout.columns {
//!                 // draw item column and results column
//!             }
//!             ui.label("content");
//!         },
//!     );
//!     let _ = actions;
//! });
//! # });
//! ```

use crate::actions::UiAction;
use crate::chrome::{self, StatusKind};
use crate::design::Tokens;
use crate::icons::{self, Icon};

/// Width of the navigation rail, in points (§2).
pub const RAIL_WIDTH: f32 = 56.0;
/// Height of the title bar, in points (§2).
pub const TITLE_HEIGHT: f32 = 32.0;
/// Height of the status row, in points (§2).
pub const STATUS_HEIGHT: f32 = 20.0;
/// Width of the divider hit area between the two columns, in points (§2).
pub const DIVIDER_WIDTH: f32 = 3.0;
/// Minimum width of either column when split, in points (§2).
pub const MIN_COLUMN: f32 = 240.0;
/// Below this surface width the columns collapse into a single column (§3).
pub const SPLIT_MIN_WIDTH: f32 = 760.0;

/// Side of the painted icon in a rail entry, in points (§2).
const RAIL_ICON: f32 = 24.0;
/// Gap between a rail icon and its label, in points.
const RAIL_LABEL_GAP: f32 = 2.0;
/// Thickness of the accent bar marking the active rail entry, in points.
const RAIL_ACTIVE_BAR: f32 = 2.0;
/// Diameter of the status dot, in points (§2).
const STATUS_DOT: f32 = 6.0;
/// Fallback action button side when the style's `interact_size` is unusable.
const FALLBACK_ACTION_SIDE: f32 = 22.0;

/// The five top-level views of the overlay, in rail order (§3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum View {
    /// Price check: item card + listing table.
    Price,
    /// Full item detail.
    Item,
    /// Crafting requirement editor and odds.
    Craft,
    /// Watchlist table and alert feed.
    Watch,
    /// Settings (league, currency, hotkeys).
    Set,
}

impl View {
    /// Every view in rail order; the index doubles as the `Alt+1..5` slot.
    pub const ALL: [View; 5] = [
        View::Price,
        View::Item,
        View::Craft,
        View::Watch,
        View::Set,
    ];

    /// Short rail label, title case (the rail paints it in caps).
    pub const fn label(self) -> &'static str {
        match self {
            View::Price => "Price",
            View::Item => "Item",
            View::Craft => "Craft",
            View::Watch => "Watch",
            View::Set => "Set",
        }
    }

    /// Rail icon: Price=Search, Item=Book, Craft=Filter, Watch=Bell, Set=Settings.
    pub const fn icon(self) -> Icon {
        match self {
            View::Price => Icon::Search,
            View::Item => Icon::Book,
            View::Craft => Icon::Filter,
            View::Watch => Icon::Bell,
            View::Set => Icon::Settings,
        }
    }

    /// Zero-based position in [`View::ALL`], i.e. the `Alt+<index+1>` slot.
    pub const fn index(self) -> usize {
        match self {
            View::Price => 0,
            View::Item => 1,
            View::Craft => 2,
            View::Watch => 3,
            View::Set => 4,
        }
    }

    /// The existing [`UiAction`] that routes the application to this view.
    ///
    /// `UiAction` has no dedicated item-detail variant, so [`View::Item`]
    /// travels under [`UiAction::ShowPriceCheck`] (item detail lives inside the
    /// price-check window). No new action variants are introduced.
    pub fn action(self) -> UiAction {
        match self {
            View::Price | View::Item => UiAction::ShowPriceCheck,
            View::Craft => UiAction::ShowCrafting,
            View::Watch => UiAction::ShowWatchlist,
            View::Set => UiAction::ShowSettings,
        }
    }
}

/// View at rail position `i`, or `None` when `i` is out of range.
pub fn by_index(i: usize) -> Option<View> {
    View::ALL.get(i).copied()
}

/// Step a selection by `step` through `len` items, wrapping at both ends.
///
/// Returns `0` for an empty strip and clamps an out-of-range `cur` back into
/// range before stepping, so keyboard navigation never leaves the strip.
pub fn next(cur: usize, len: usize, step: i32) -> usize {
    if len == 0 {
        return 0;
    }
    let start = cur.min(len - 1) as i64;
    (start + step as i64).rem_euclid(len as i64) as usize
}

/// [`View`] for an `Alt+1..5` press this frame, if any.
pub fn alt_digit_view(input: &egui::InputState) -> Option<View> {
    if !input.modifiers.alt {
        return None;
    }
    let digits = [
        (egui::Key::Num1, 0usize),
        (egui::Key::Num2, 1),
        (egui::Key::Num3, 2),
        (egui::Key::Num4, 3),
        (egui::Key::Num5, 4),
    ];
    let idx = digits
        .iter()
        .find(|(key, _)| input.key_pressed(*key))
        .map(|(_, i)| *i)?;
    by_index(idx)
}

/// Map a title-slot action id to the [`UiAction`] it raises.
///
/// The canonical ids are `"refresh"`, `"pin"`, `"bell"`, `"gear"` and
/// `"close"`; unknown ids are ignored rather than guessed.
pub fn action_for_id(id: &str) -> Option<UiAction> {
    match id {
        "refresh" => Some(UiAction::Refresh),
        "pin" => Some(UiAction::ToggleSticky),
        "bell" => Some(UiAction::ShowWatchlist),
        "gear" => Some(UiAction::ShowSettings),
        "close" => Some(UiAction::Close),
        _ => None,
    }
}

/// Rect of the `i`-th rail row inside `rail` (equal-height rows).
pub fn rail_row(rail: egui::Rect, i: usize) -> egui::Rect {
    let row_h = rail.height() / View::ALL.len() as f32;
    egui::Rect::from_min_max(
        egui::pos2(rail.left(), rail.top() + row_h * i as f32),
        egui::pos2(rail.right(), rail.top() + row_h * (i + 1) as f32),
    )
}

/// Hit-test a pointer position against the rail: `Some(view)` for the row
/// under `pos`, `None` outside the rail or in a degenerate rect.
///
/// Pure so it can be tested (and reused for tooltips) without a window.
pub fn rail_hit(rail: egui::Rect, pos: egui::Pos2) -> Option<View> {
    if !(rail.width() > 0.0) || !(rail.height() > 0.0) {
        return None;
    }
    if pos.x < rail.left() || pos.x >= rail.right() {
        return None;
    }
    if pos.y < rail.top() || pos.y >= rail.bottom() {
        return None;
    }
    let row_h = rail.height() / View::ALL.len() as f32;
    let idx = ((pos.y - rail.top()) / row_h).floor();
    let idx = if idx.is_finite() && idx >= 0.0 { idx as usize } else { 0 };
    by_index(idx.min(View::ALL.len() - 1))
}

/// Clamp a divider position to `[min, max]`.
///
/// A `NaN` `x` or an inverted range (`max <= min`) falls back to `min` so
/// dragging can never collapse a column; infinities clamp to `max`/`min`.
pub fn clamp_divider(x: f32, min: f32, max: f32) -> f32 {
    if !min.is_finite() || !max.is_finite() || max <= min {
        return if min.is_finite() { min } else { 0.0 };
    }
    if x.is_nan() {
        return min;
    }
    x.clamp(min, max)
}

/// Default two-column split of a surface `width`: `None` under 760 px,
/// otherwise `Some((left, right))` with the 3 px divider excluded from both
/// widths (so `left + DIVIDER_WIDTH + right == width`).
pub fn two_column(width: f32) -> Option<(f32, f32)> {
    if !width.is_finite() || width < SPLIT_MIN_WIDTH {
        return None;
    }
    let usable = width - DIVIDER_WIDTH;
    let left = (usable * 0.4).clamp(MIN_COLUMN, usable - MIN_COLUMN);
    Some((left, usable - left))
}

/// Rectangles of the two columns and the divider inside `surface`.
///
/// `divider_x` is the divider's offset from `surface.left()`. Returns `None`
/// when [`two_column`] says the surface is too narrow to split. The clamp
/// reserves the divider width so the right column is also at least
/// [`MIN_COLUMN`] wide.
pub fn column_rects(
    surface: egui::Rect,
    divider_x: f32,
) -> Option<(egui::Rect, egui::Rect, egui::Rect)> {
    two_column(surface.width())?;
    let max_left = surface.width() - MIN_COLUMN - DIVIDER_WIDTH;
    let left_w = clamp_divider(divider_x, MIN_COLUMN, max_left);
    let left = egui::Rect::from_min_max(
        surface.min,
        egui::pos2(surface.left() + left_w, surface.bottom()),
    );
    let divider = egui::Rect::from_min_max(
        egui::pos2(left.right(), surface.top()),
        egui::pos2(left.right() + DIVIDER_WIDTH, surface.bottom()),
    );
    let right = egui::Rect::from_min_max(
        egui::pos2(divider.right(), surface.top()),
        surface.max,
    );
    Some((left, divider, right))
}

/// Navigation and divider state owned by the shell.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShellState {
    /// Currently selected view.
    pub view: View,
    /// Divider offset from the content surface's left edge, in points.
    pub divider_x: f32,
    /// Rail width in points; defaults to [`RAIL_WIDTH`] (56).
    pub rail_width: f32,
    /// Pointer grab offset (pointer x minus divider centre x) while dragging.
    dragging: Option<f32>,
}

impl Default for ShellState {
    fn default() -> Self {
        Self {
            view: View::Price,
            divider_x: 320.0,
            rail_width: RAIL_WIDTH,
            dragging: None,
        }
    }
}

impl ShellState {
    /// Fresh shell state: Price view, 320 px divider, 56 px rail.
    pub fn new() -> Self {
        Self::default()
    }

    /// True while the divider is being dragged.
    pub fn is_dragging(&self) -> bool {
        self.dragging.is_some()
    }

    /// Select `view` without raising an action (used for programmatic routing).
    pub fn set_view(&mut self, view: View) {
        self.view = view;
    }
}

/// Data painted into the title slot.
pub struct TitleSpec<'a> {
    /// Item/view name, painted in `text_title` using `name_color`.
    pub title: &'a str,
    /// Rarity colour (or `t.text` when there is no item).
    pub name_color: egui::Color32,
    /// Muted chip/meta line beside the name (rarity chip, ilvl, mods).
    pub subtitle: Option<&'a str>,
    /// Right-aligned icon actions: `(id, icon, tooltip, active)`.
    pub actions: &'a [(&'static str, Icon, &'static str, bool)],
}

/// Data painted into the status row.
pub struct StatusSpec<'a> {
    /// One-sentence status message.
    pub message: &'a str,
    /// Severity, selecting the dot and text colours.
    pub kind: StatusKind,
    /// Right-aligned caps shortcut hints (e.g. `"Ctrl+D copy"`).
    pub shortcuts: &'a [&'a str],
}

/// Rects handed to the content closure of [`render_shell`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ContentLayout {
    /// Full content surface (between the title bar and the status row).
    pub surface: egui::Rect,
    /// Left and right column rects when the surface is at least 760 px wide.
    pub columns: Option<(egui::Rect, egui::Rect)>,
    /// Divider hit area (3 px), present exactly when `columns` is `Some`.
    pub divider: Option<egui::Rect>,
}

/// Usable side of a title-slot icon button: the style's `interact_size.y`,
/// kept inside the 32 px row.
fn action_side(ui: &egui::Ui, row_height: f32) -> f32 {
    let side = ui.spacing().interact_size.y;
    let side = if side.is_finite() && side > 0.0 {
        side
    } else {
        FALLBACK_ACTION_SIDE
    };
    side.min((row_height - 4.0).max(12.0)).max(12.0)
}

/// One 32 px title slot: name in `name_color` (`text_title`), muted
/// chip/subtitle beside it, a spacer, then right-aligned icon-only actions.
///
/// `actions` entries are `(id, icon, tooltip, active)`; `active` paints the
/// pressed state (e.g. pinned). Returns the `id` of the action clicked this
/// frame, if any. Icon buttons carry `tooltip` as both hover text and
/// accessible label (§5).
pub fn render_title_slot(
    ui: &mut egui::Ui,
    t: &Tokens,
    title: &str,
    name_color: egui::Color32,
    subtitle: Option<&str>,
    actions: &[(&'static str, Icon, &'static str, bool)],
) -> Option<String> {
    let width = ui.available_width().max(0.0);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, TITLE_HEIGHT), egui::Sense::hover());

    {
        let painter = ui.painter().clone();
        painter.rect_filled(rect, 0.0, t.panel_alt);
        let hairline = egui::Rect::from_min_max(
            egui::pos2(rect.left(), rect.bottom() - 1.0),
            rect.max,
        );
        painter.rect_filled(hairline, 0.0, t.line);
    }

    let pad = t.space_md;
    let side = action_side(ui, rect.height());
    let slots = chrome::action_rects(
        rect.right() - pad,
        rect.center().y - side * 0.5,
        actions.len(),
        side,
        t.space_xs,
    );
    let actions_left = slots
        .first()
        .map_or(rect.right() - pad, |slot| slot.left());

    let mut clicked = None;

    let title_rect = egui::Rect::from_min_max(
        egui::pos2(rect.left() + pad, rect.top()),
        egui::pos2(
            (actions_left - t.space_sm).max(rect.left() + pad),
            rect.bottom() - 1.0,
        ),
    );
    if title_rect.width() > 0.0 {
        let has_subtitle = subtitle.is_some_and(|s| !s.is_empty());
        if !title.is_empty() || has_subtitle {
            ui.scope_builder(
                egui::UiBuilder::new()
                    .max_rect(title_rect)
                    .layout(egui::Layout::left_to_right(egui::Align::Center)),
                |ui| {
                    ui.set_clip_rect(title_rect.intersect(ui.clip_rect()));
                    ui.spacing_mut().item_spacing.x = t.space_sm;
                    if !title.is_empty() {
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(title)
                                    .size(t.text_title)
                                    .color(name_color),
                            )
                            .selectable(false)
                            .truncate(),
                        );
                    }
                    if let Some(sub) = subtitle.filter(|s| !s.is_empty()) {
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(sub).size(t.text_body).color(t.muted),
                            )
                            .selectable(false)
                            .truncate(),
                        );
                    }
                },
            );
        }
    }

    for (slot, (id, icon, tooltip, active)) in slots.iter().zip(actions) {
        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(*slot)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
            |ui| {
                if icons::icon_button(ui, *icon, tooltip, *active).clicked() {
                    clicked = Some((*id).to_owned());
                }
            },
        );
    }

    clicked
}

/// One 20 px status row: 6 px coloured dot, one sentence, right-aligned muted
/// caps shortcut hints.
///
/// The row is painted directly (dot + clipped single-line message + hints)
/// because [`chrome::status_line`] has no slot for the right-aligned hints; it
/// reuses [`chrome::status_color`] and [`chrome::status_text_color`] so the
/// severity colours match the rest of the chrome.
pub fn render_status(
    ui: &mut egui::Ui,
    t: &Tokens,
    message: &str,
    kind: StatusKind,
    shortcuts: &[&str],
) {
    let width = ui.available_width().max(0.0);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, STATUS_HEIGHT), egui::Sense::hover());
    let painter = ui.painter().clone();

    painter.rect_filled(rect, 0.0, t.surface);
    let hairline = egui::Rect::from_min_max(
        rect.min,
        egui::pos2(rect.right(), rect.top() + 1.0),
    );
    painter.rect_filled(hairline, 0.0, t.line);

    let pad = t.space_md;
    let dot_radius = STATUS_DOT * 0.5;
    let dot_x = rect.left() + pad + dot_radius;
    if rect.width() > 0.0 {
        painter.circle_filled(
            egui::pos2(dot_x, rect.center().y),
            dot_radius,
            chrome::status_color(t, kind),
        );
    }

    let hints = shortcuts
        .iter()
        .filter(|s| !s.is_empty())
        .map(|s| s.to_uppercase())
        .collect::<Vec<_>>()
        .join("  ");
    let mut text_right = rect.right() - pad;
    if !hints.is_empty() && rect.width() > 0.0 {
        let font = egui::FontId::proportional(t.text_caps);
        let hint_width = ui.fonts(|fonts| {
            fonts
                .layout_no_wrap(hints.clone(), font.clone(), t.muted)
                .size()
                .x
        });
        let hint_left = text_right - hint_width;
        if hint_left > dot_x + dot_radius + t.space_md {
            painter.text(
                egui::pos2(text_right, rect.center().y),
                egui::Align2::RIGHT_CENTER,
                &hints,
                font,
                t.muted,
            );
            text_right = hint_left - t.space_md;
        }
    }

    let text_left = dot_x + dot_radius + t.space_md;
    if !message.is_empty() && text_right > text_left && rect.width() > 0.0 {
        let text_rect = egui::Rect::from_min_max(
            egui::pos2(text_left, rect.top()),
            egui::pos2(text_right, rect.bottom()),
        );
        let color = chrome::status_text_color(t, kind);
        painter
            .with_clip_rect(text_rect.intersect(ui.clip_rect()))
            .text(
                egui::pos2(text_left, rect.center().y),
                egui::Align2::LEFT_CENTER,
                message,
                egui::FontId::proportional(t.text_body),
                color,
            );
    }
}

/// Draw the whole overlay frame and return the [`UiAction`]s it raised.
///
/// Fills `ui`'s available rect with: a 56 px navigation rail on the left
/// (active entry = 2 px accent bar + text-coloured icon/label, hover =
/// `panel_alt` wash), a 32 px [`render_title_slot`] across the top of the
/// remaining area, a [`render_status`] row at the bottom, and the content
/// surface in between. When that surface is at least 760 px wide it is split
/// into two columns by a 3 px draggable divider (`state.divider_x`, clamped so
/// each column keeps 240 px); otherwise the content closure gets `columns:
/// None`.
///
/// Interaction:
/// * clicking a rail entry selects it and emits `view.action()`;
/// * `Alt+1..5` selects a view; `ArrowUp`/`ArrowDown` step while the rail has
///   keyboard focus;
/// * dragging the divider updates `state.divider_x`;
/// * a title-slot action click emits [`action_for_id`]'s mapping.
///
/// No pointer/keyboard input yields an empty `Vec`, so two idle frames are
/// inert.
pub fn render_shell(
    ui: &mut egui::Ui,
    t: &Tokens,
    state: &mut ShellState,
    title: TitleSpec<'_>,
    status: StatusSpec<'_>,
    content: impl FnOnce(&mut egui::Ui, ContentLayout),
) -> Vec<UiAction> {
    let mut actions = Vec::new();
    let area = ui.available_rect_before_wrap();
    let _ = ui.allocate_rect(area, egui::Sense::hover());
    ui.painter().rect_filled(area, 0.0, t.surface);

    if !(area.width() > 0.0) || !(area.height() > 0.0) {
        return actions;
    }

    let rail_w = if state.rail_width.is_finite() && state.rail_width > 0.0 {
        state.rail_width
    } else {
        RAIL_WIDTH
    };
    let rail_rect = egui::Rect::from_min_max(area.min, egui::pos2(area.left() + rail_w, area.bottom()));
    let right_rect = egui::Rect::from_min_max(
        egui::pos2(rail_rect.right(), area.top()),
        area.max,
    );

    // -- rail ---------------------------------------------------------------
    {
        let painter = ui.painter().clone();
        painter.rect_filled(rail_rect, 0.0, t.surface);
        let border = egui::Rect::from_min_max(
            egui::pos2(rail_rect.right() - 1.0, rail_rect.top()),
            rail_rect.max,
        );
        painter.rect_filled(border, 0.0, t.line);
    }

    let mut hovered: Option<View> = None;
    let rail_id = ui.id().with("shell_rail");
    let rail_response = ui.interact(rail_rect, rail_id, egui::Sense::click());
    if let Some(pos) = ui.ctx().pointer_hover_pos() {
        hovered = rail_hit(rail_rect, pos);
    }

    {
        let painter = ui.painter().clone();
        for (i, view) in View::ALL.iter().enumerate() {
            let row = rail_row(rail_rect, i);
            let active = *view == state.view;
            let hovered_row = hovered == Some(*view);

            if hovered_row {
                painter.rect_filled(row, 0.0, t.panel_alt);
            }
            if active {
                let bar = egui::Rect::from_min_size(
                    row.min,
                    egui::vec2(RAIL_ACTIVE_BAR, row.height()),
                );
                painter.rect_filled(bar, 0.0, t.accent);
            }

            let color = if active { t.text } else { t.muted };
            let group_h = RAIL_ICON + RAIL_LABEL_GAP + t.text_caps;
            let top = row.center().y - group_h * 0.5;
            icons::paint(
                &painter,
                egui::pos2(row.center().x, top + RAIL_ICON * 0.5),
                RAIL_ICON,
                view.icon(),
                color,
            );
            painter.text(
                egui::pos2(row.center().x, top + RAIL_ICON + RAIL_LABEL_GAP),
                egui::Align2::CENTER_TOP,
                view.label().to_uppercase(),
                egui::FontId::proportional(t.text_caps),
                color,
            );
        }
    }

    let mut nav: Option<View> = None;
    if rail_response.clicked() {
        if let Some(pos) = rail_response.interact_pointer_pos() {
            nav = rail_hit(rail_rect, pos);
        }
    }
    if let Some(view) = ui.input(alt_digit_view) {
        nav = Some(view);
    }
    if rail_response.has_focus() {
        let step = ui.input(|i| {
            if i.key_pressed(egui::Key::ArrowDown) {
                Some(1)
            } else if i.key_pressed(egui::Key::ArrowUp) {
                Some(-1)
            } else {
                None
            }
        });
        if let Some(step) = step {
            nav = by_index(next(state.view.index(), View::ALL.len(), step));
        }
    }
    if let Some(view) = nav {
        if view != state.view {
            state.view = view;
        }
        actions.push(view.action());
    }

    // -- title, content, status (right of the rail) ---------------------------
    if !(right_rect.width() > 0.0) || !(right_rect.height() > 0.0) {
        return actions;
    }

    let title_h = TITLE_HEIGHT.min(right_rect.height());
    let title_rect = egui::Rect::from_min_max(
        right_rect.min,
        egui::pos2(right_rect.right(), right_rect.top() + title_h),
    );
    let status_h = STATUS_HEIGHT.min((right_rect.height() - title_h).max(0.0));
    let status_rect = egui::Rect::from_min_max(
        egui::pos2(right_rect.left(), right_rect.bottom() - status_h),
        right_rect.max,
    );
    let content_rect = egui::Rect::from_min_max(
        egui::pos2(right_rect.left(), title_rect.bottom()),
        egui::pos2(right_rect.right(), status_rect.top()),
    );

    // Title slot.
    {
        let mut clicked_id = None;
        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(title_rect)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
            |ui| {
                ui.set_clip_rect(title_rect.intersect(ui.clip_rect()));
                clicked_id = render_title_slot(
                    ui,
                    t,
                    title.title,
                    title.name_color,
                    title.subtitle,
                    title.actions,
                );
            },
        );
        if let Some(id) = clicked_id {
            if let Some(action) = action_for_id(&id) {
                actions.push(action);
            }
        }
    }

    // Content surface + divider.
    let mut layout = ContentLayout {
        surface: content_rect,
        columns: None,
        divider: None,
    };
    if content_rect.width() > 0.0 && content_rect.height() > 0.0 {
        if column_rects(content_rect, state.divider_x).is_some() {
            let max_left = content_rect.width() - MIN_COLUMN - DIVIDER_WIDTH;
            let left_w = clamp_divider(state.divider_x, MIN_COLUMN, max_left);
            let hit_rect = egui::Rect::from_min_max(
                egui::pos2(content_rect.left() + left_w, content_rect.top()),
                egui::pos2(
                    content_rect.left() + left_w + DIVIDER_WIDTH,
                    content_rect.bottom(),
                ),
            );
            let divider_id = ui.id().with("shell_divider");
            let response = ui
                .interact(hit_rect, divider_id, egui::Sense::click_and_drag())
                .on_hover_cursor(egui::CursorIcon::ResizeHorizontal);

            if response.drag_started() {
                if let Some(pos) = response.interact_pointer_pos() {
                    state.dragging = Some(pos.x - hit_rect.center().x);
                }
            }
            if response.dragged() {
                if let Some(pos) = ui.ctx().pointer_interact_pos() {
                    let offset = state.dragging.unwrap_or(0.0);
                    let raw = pos.x - offset - content_rect.left();
                    state.divider_x = clamp_divider(raw, MIN_COLUMN, max_left);
                }
            }
            if response.drag_stopped() {
                state.dragging = None;
            }

            if let Some((left, divider, right)) = column_rects(content_rect, state.divider_x) {
                let painter = ui.painter().clone();
                let line_color = if response.hovered() || response.dragged() {
                    t.accent
                } else {
                    t.line
                };
                let center_x = divider.center().x;
                painter.rect_filled(
                    egui::Rect::from_min_max(
                        egui::pos2(center_x - 0.5, divider.top()),
                        egui::pos2(center_x + 0.5, divider.bottom()),
                    ),
                    0.0,
                    line_color,
                );
                layout.columns = Some((left, right));
                layout.divider = Some(divider);
            }
        }

        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(content_rect)
                .layout(egui::Layout::top_down(egui::Align::Min)),
            |ui| {
                ui.set_clip_rect(content_rect.intersect(ui.clip_rect()));
                content(ui, layout);
            },
        );
    }

    // Status row.
    if status_h > 0.0 {
        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(status_rect)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
            |ui| {
                ui.set_clip_rect(status_rect.intersect(ui.clip_rect()));
                render_status(ui, t, status.message, status.kind, status.shortcuts);
            },
        );
    }

    actions
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{pos2, vec2};

    fn tokens() -> Tokens {
        Tokens::dark()
    }

    fn input_with(events: Vec<egui::Event>) -> egui::RawInput {
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                vec2(900.0, 600.0),
            )),
            events,
            ..Default::default()
        }
    }

    fn input() -> egui::RawInput {
        input_with(Vec::new())
    }

    fn title_actions() -> [(&'static str, Icon, &'static str, bool); 5] {
        [
            ("refresh", Icon::Refresh, "Refresh", false),
            ("pin", Icon::Pin, "Pin", false),
            ("bell", Icon::Bell, "Watchlist", false),
            ("gear", Icon::Settings, "Settings", false),
            ("close", Icon::Close, "Close", false),
        ]
    }

    /// Run one frame of `render_shell` inside a bare central panel.
    #[allow(dead_code)]
    fn frame(
        ctx: &egui::Context,
        state: &mut ShellState,
        raw: egui::RawInput,
        actions: &[(&'static str, Icon, &'static str, bool)],
    ) -> (Vec<UiAction>, Option<ContentLayout>) {
        let t = tokens();
        let mut out = Vec::new();
        let mut layout = None;
        let _ = ctx.run(raw, |ctx| {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ctx, |ui| {
                    out = render_shell(
                        ui,
                        &t,
                        state,
                        TitleSpec {
                            title: "Storm Crown",
                            name_color: t.accent,
                            subtitle: Some("RARE · ILVL 82"),
                            actions,
                        },
                        StatusSpec {
                            message: "12 listings, cheapest 4 divine",
                            kind: StatusKind::Success,
                            shortcuts: &["Ctrl+D copy", "F5 refresh"],
                        },
                        |_ui, l| layout = Some(l),
                    );
                });
        });
        (out, layout)
    }


    // -- view enum and routing ----------------------------------------------

    #[test]
    fn view_all_is_in_rail_order_with_unique_labels_and_icons() {
        assert_eq!(View::ALL.len(), 5);
        for (i, view) in View::ALL.iter().enumerate() {
            assert_eq!(view.index(), i);
            assert_eq!(by_index(i), Some(*view));
        }
        assert_eq!(by_index(5), None);
        assert_eq!(by_index(usize::MAX), None);

        assert_eq!(View::Price.label(), "Price");
        assert_eq!(View::Item.label(), "Item");
        assert_eq!(View::Craft.label(), "Craft");
        assert_eq!(View::Watch.label(), "Watch");
        assert_eq!(View::Set.label(), "Set");

        assert_eq!(View::Price.icon(), Icon::Search);
        assert_eq!(View::Item.icon(), Icon::Book);
        assert_eq!(View::Craft.icon(), Icon::Filter);
        assert_eq!(View::Watch.icon(), Icon::Bell);
        assert_eq!(View::Set.icon(), Icon::Settings);
    }

    #[test]
    fn view_action_reuses_existing_ui_actions() {
        assert_eq!(View::Price.action(), UiAction::ShowPriceCheck);
        assert_eq!(View::Item.action(), UiAction::ShowPriceCheck);
        assert_eq!(View::Craft.action(), UiAction::ShowCrafting);
        assert_eq!(View::Watch.action(), UiAction::ShowWatchlist);
        assert_eq!(View::Set.action(), UiAction::ShowSettings);
    }

    #[test]
    fn next_wraps_and_clamps() {
        assert_eq!(next(0, 5, 1), 1);
        assert_eq!(next(4, 5, 1), 0);
        assert_eq!(next(0, 5, -1), 4);
        assert_eq!(next(2, 5, 0), 2);
        assert_eq!(next(0, 1, 1), 0);
        // Degenerate inputs never panic.
        assert_eq!(next(0, 0, 1), 0);
        assert_eq!(next(0, 0, -1), 0);
        assert_eq!(next(9, 5, 1), 0);
        assert_eq!(next(9, 5, -1), 3);
    }

    #[test]
    fn action_ids_map_to_existing_actions() {
        assert_eq!(action_for_id("refresh"), Some(UiAction::Refresh));
        assert_eq!(action_for_id("pin"), Some(UiAction::ToggleSticky));
        assert_eq!(action_for_id("bell"), Some(UiAction::ShowWatchlist));
        assert_eq!(action_for_id("gear"), Some(UiAction::ShowSettings));
        assert_eq!(action_for_id("close"), Some(UiAction::Close));
        assert_eq!(action_for_id("nope"), None);
    }

    // -- rail geometry --------------------------------------------------------

    #[test]
    fn rail_hit_maps_rows_and_rejects_outside_points() {
        let rail = egui::Rect::from_min_max(pos2(0.0, 0.0), pos2(56.0, 500.0));
        // 5 rows of 100 px.
        assert_eq!(rail_hit(rail, pos2(28.0, 0.0)), Some(View::Price));
        assert_eq!(rail_hit(rail, pos2(28.0, 99.9)), Some(View::Price));
        assert_eq!(rail_hit(rail, pos2(28.0, 100.0)), Some(View::Item));
        assert_eq!(rail_hit(rail, pos2(0.0, 250.0)), Some(View::Craft));
        assert_eq!(rail_hit(rail, pos2(55.9, 399.0)), Some(View::Watch));
        assert_eq!(rail_hit(rail, pos2(28.0, 499.9)), Some(View::Set));
        // Boundaries and outside points.
        assert_eq!(rail_hit(rail, pos2(28.0, 500.0)), None);
        assert_eq!(rail_hit(rail, pos2(28.0, -1.0)), None);
        assert_eq!(rail_hit(rail, pos2(56.0, 10.0)), None);
        assert_eq!(rail_hit(rail, pos2(-0.5, 10.0)), None);
        // Degenerate rect.
        let empty = egui::Rect::from_min_size(pos2(0.0, 0.0), vec2(0.0, 0.0));
        assert_eq!(rail_hit(empty, pos2(0.0, 0.0)), None);
    }

    #[test]
    fn rail_rows_tile_the_rail_without_overlap() {
        let rail = egui::Rect::from_min_max(pos2(10.0, 20.0), pos2(66.0, 520.0));
        let rows: Vec<_> = (0..View::ALL.len()).map(|i| rail_row(rail, i)).collect();
        assert_eq!(rows[0].min, pos2(10.0, 20.0));
        assert_eq!(rows[4].max, pos2(66.0, 520.0));
        for (i, row) in rows.iter().enumerate() {
            assert_eq!(rail_hit(rail, row.center()), Some(View::ALL[i]));
            if i > 0 {
                assert_eq!(rows[i - 1].bottom(), row.top());
            }
        }
    }

    // -- divider helpers ------------------------------------------------------

    #[test]
    fn clamp_divider_holds_edges_and_recovers_from_bad_input() {
        assert_eq!(clamp_divider(100.0, 240.0, 500.0), 240.0);
        assert_eq!(clamp_divider(240.0, 240.0, 500.0), 240.0);
        assert_eq!(clamp_divider(300.0, 240.0, 500.0), 300.0);
        assert_eq!(clamp_divider(500.0, 240.0, 500.0), 500.0);
        assert_eq!(clamp_divider(900.0, 240.0, 500.0), 500.0);
        assert_eq!(clamp_divider(f32::NAN, 240.0, 500.0), 240.0);
        assert_eq!(clamp_divider(f32::INFINITY, 240.0, 500.0), 500.0);
        // Inverted range collapses to `min`, never below it.
        assert_eq!(clamp_divider(300.0, 500.0, 400.0), 500.0);
        assert_eq!(clamp_divider(300.0, 240.0, 240.0), 240.0);
    }

    #[test]
    fn two_column_starts_at_760_px() {
        assert_eq!(two_column(0.0), None);
        assert_eq!(two_column(560.0), None);
        assert_eq!(two_column(759.99), None);
        assert_eq!(two_column(f32::NAN), None);

        assert!(two_column(760.0).is_some());
        for width in [760.0, 844.0, 1200.0, 2000.0] {
            let (left, right) = two_column(width).expect("splits");
            assert!(left >= MIN_COLUMN, "left {left} for width {width}");
            assert!(right >= MIN_COLUMN, "right {right} for width {width}");
            assert!((left + DIVIDER_WIDTH + right - width).abs() < 1e-3);
        }
    }

    #[test]
    fn column_rects_split_and_clamp_inside_the_surface() {
        let surface = egui::Rect::from_min_max(pos2(56.0, 32.0), pos2(956.0, 580.0));
        let (left, divider, right) = column_rects(surface, 200.0).expect("splits at 900px");
        // 200 clamps up to the 240 px minimum.
        assert_eq!(left.left(), surface.left());
        assert_eq!(left.width(), MIN_COLUMN);
        assert_eq!(divider.left(), left.right());
        assert_eq!(divider.width(), DIVIDER_WIDTH);
        assert_eq!(right.left(), divider.right());
        assert_eq!(right.right(), surface.right());
        assert_eq!(right.width(), surface.width() - MIN_COLUMN - DIVIDER_WIDTH);

        // Dragging past the right limit keeps the right column at 240 px.
        let (left, _, right) = column_rects(surface, 5000.0).unwrap();
        assert_eq!(right.width(), MIN_COLUMN);
        assert_eq!(left.width(), surface.width() - MIN_COLUMN - DIVIDER_WIDTH);

        // Under 760 px there is no split and no divider.
        let narrow = egui::Rect::from_min_max(pos2(0.0, 0.0), pos2(759.0, 400.0));
        assert!(column_rects(narrow, 300.0).is_none());
    }

    // -- drawing (headless) ---------------------------------------------------

    #[test]
    fn two_idle_passes_return_no_actions_and_call_content_once_per_frame() {
        let ctx = egui::Context::default();
        let t = tokens();
        let mut state = ShellState::new();
        let actions = title_actions();

        for pass in 0..2 {
            let mut out = Vec::new();
            let mut calls = 0;
            let mut seen: Option<ContentLayout> = None;
            let _ = ctx.run(input(), |ctx| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ctx, |ui| {
                        out = render_shell(
                            ui,
                            &t,
                            &mut state,
                            TitleSpec {
                                title: "Storm Crown",
                                name_color: t.accent,
                                subtitle: Some("RARE · ILVL 82"),
                                actions: &actions,
                            },
                            StatusSpec {
                                message: "12 listings, cheapest 4 divine",
                                kind: StatusKind::Success,
                                shortcuts: &["Ctrl+D copy", "F5 refresh"],
                            },
                            |_ui, layout| {
                                calls += 1;
                                seen = Some(layout);
                            },
                        );
                    });
            });
            assert!(out.is_empty(), "pass {pass} raised {out:?}");
            assert_eq!(calls, 1, "content drawn once on pass {pass}");
            let layout = seen.expect("content layout");
            assert_eq!(layout.surface.left(), RAIL_WIDTH);
            assert_eq!(layout.surface.top(), TITLE_HEIGHT);
            assert_eq!(layout.surface.bottom(), 600.0 - STATUS_HEIGHT);
            // 900 - 56 = 844 px surface: wide enough to split.
            let (left, right) = layout.columns.expect("columns at 844 px");
            assert!(layout.divider.is_some());
            assert_eq!(left.top(), layout.surface.top());
            assert_eq!(right.bottom(), layout.surface.bottom());
            assert!(left.width() >= MIN_COLUMN && right.width() >= MIN_COLUMN);
        }
        assert_eq!(state.view, View::Price);
        assert!(!state.is_dragging());
    }

    #[test]
    fn narrow_window_collapses_to_a_single_column() {
        let ctx = egui::Context::default();
        let t = tokens();
        let mut state = ShellState::new();
        let actions = title_actions();
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(600.0, 420.0))),
            ..Default::default()
        };
        let mut out = Vec::new();
        let mut seen = None;
        let _ = ctx.run(raw, |ctx| {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ctx, |ui| {
                    out = render_shell(
                        ui,
                        &t,
                        &mut state,
                        TitleSpec {
                            title: "Storm Crown",
                            name_color: t.accent,
                            subtitle: None,
                            actions: &actions,
                        },
                        StatusSpec {
                            message: "Nothing hovered",
                            kind: StatusKind::Info,
                            shortcuts: &[],
                        },
                        |_ui, layout| seen = Some(layout),
                    );
                });
        });
        assert!(out.is_empty());
        let layout = seen.expect("content layout");
        // 600 - 56 = 544 px < 760 px.
        assert!(layout.columns.is_none());
        assert!(layout.divider.is_none());
    }

    #[test]
    fn clicking_a_title_action_returns_its_id() {
        let ctx = egui::Context::default();
        let t = tokens();
        let mut state = ShellState::new();
        let actions = [("refresh", Icon::Refresh, "Refresh", false)];
        // 32 px title row starts at x = 56; the single 18 px slot is right
        // aligned at 900 - 8 = 892, centred on y = 16.
        let click_pos = pos2(900.0 - 8.0 - 9.0, TITLE_HEIGHT * 0.5);
        let pointer = |pressed: bool| {
            input_with(vec![
                egui::Event::PointerMoved(click_pos),
                egui::Event::PointerButton {
                    pos: click_pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::default(),
                },
            ])
        };

        let run = |raw: egui::RawInput, state: &mut ShellState| -> Vec<UiAction> {
            let mut out = Vec::new();
            let _ = ctx.run(raw, |ctx| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ctx, |ui| {
                        out = render_shell(
                            ui,
                            &t,
                            state,
                            TitleSpec {
                                title: "Storm Crown",
                                name_color: t.accent,
                                subtitle: None,
                                actions: &actions,
                            },
                            StatusSpec {
                                message: "Ready",
                                kind: StatusKind::Info,
                                shortcuts: &[],
                            },
                            |_ui, _layout| {},
                        );
                    });
            });
            out
        };

        // Hover frame, press frame, release frame.
        assert!(run(input_with(vec![egui::Event::PointerMoved(click_pos)]), &mut state).is_empty());
        assert!(run(pointer(true), &mut state).is_empty());
        let out = run(pointer(false), &mut state);
        assert_eq!(out, vec![UiAction::Refresh]);
        // Idle frame afterwards is silent again.
        assert!(run(input(), &mut state).is_empty());
    }

    #[test]
    fn clicking_a_rail_row_switches_view_and_emits_its_action() {
        let ctx = egui::Context::default();
        let t = tokens();
        let mut state = ShellState::new();
        let actions = title_actions();
        // Rail is 56 x 600: 5 rows of 120 px; row 2 (Craft) centre is (28, 300).
        let click_pos = pos2(28.0, 300.0);
        let pressed = |pressed: bool| {
            input_with(vec![
                egui::Event::PointerMoved(click_pos),
                egui::Event::PointerButton {
                    pos: click_pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::default(),
                },
            ])
        };

        let run = |raw: egui::RawInput, state: &mut ShellState| -> Vec<UiAction> {
            let mut out = Vec::new();
            let _ = ctx.run(raw, |ctx| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ctx, |ui| {
                        out = render_shell(
                            ui,
                            &t,
                            state,
                            TitleSpec {
                                title: "Storm Crown",
                                name_color: t.accent,
                                subtitle: None,
                                actions: &actions,
                            },
                            StatusSpec {
                                message: "Ready",
                                kind: StatusKind::Info,
                                shortcuts: &[],
                            },
                            |_ui, _layout| {},
                        );
                    });
            });
            out
        };

        assert!(run(input_with(vec![egui::Event::PointerMoved(click_pos)]), &mut state).is_empty());
        assert!(run(pressed(true), &mut state).is_empty());
        let out = run(pressed(false), &mut state);
        assert_eq!(out, vec![UiAction::ShowCrafting]);
        assert_eq!(state.view, View::Craft);
    }

    #[test]
    fn title_slot_renders_without_actions_or_subtitle() {
        let ctx = egui::Context::default();
        let t = tokens();
        let mut clicked = Some("stale".to_owned());
        let mut rendered = false;
        let _ = ctx.run(input(), |ctx| {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ctx, |ui| {
                    clicked = render_title_slot(ui, &t, "Storm Crown", t.accent, None, &[]);
                    rendered = true;
                });
        });
        assert!(rendered);
        assert_eq!(clicked, None);
    }

    #[test]
    fn status_row_renders_with_and_without_shortcuts() {
        let ctx = egui::Context::default();
        let t = tokens();
        let mut rendered = 0;
        let _ = ctx.run(input(), |ctx| {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ctx, |ui| {
                    ui.vertical(|ui| {
                        render_status(ui, &t, "Ready", StatusKind::Info, &[]);
                        render_status(
                            ui,
                            &t,
                            "12 listings, cheapest 4 divine",
                            StatusKind::Success,
                            &["Ctrl+D copy", "F5 refresh"],
                        );
                        render_status(ui, &t, "", StatusKind::Error, &["Alt+1..5 views"]);
                        rendered += 1;
                    });
                });
        });
        assert_eq!(rendered, 1);
    }
}
