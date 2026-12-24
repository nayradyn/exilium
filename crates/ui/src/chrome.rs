//! Reusable window chrome for the overlay panels.
//!
//! Every panel (price check, crafting, watchlist, settings) is built out of the
//! same handful of pieces: a 28px title bar with right-aligned icon actions, an
//! underline tab strip, caps section headers, centered empty states and a
//! one-line status footer. Keeping them here means panels stop styling
//! themselves ad-hoc and every surface picks up the same [`Tokens`].
//!
//! Everything is painted against [`Tokens`] and only renders icons through
//! [`crate::icons`] — no emoji, no hard-coded colours, no modal dialogs.

use crate::design::Tokens;
use crate::icons::{icon_button, paint as paint_icon, Icon};

/// Height of the title bar row, in points.
pub const TITLE_BAR_HEIGHT: f32 = 28.0;
/// Fallback side length of a title-bar action slot, in points. The live value
/// is the style's `interact_size.y` (what `icon_button` allocates).
pub const ACTION_SIZE: f32 = TITLE_BAR_HEIGHT - 4.0;
/// Thickness of the accent underline under the selected tab, in points.
pub const TAB_UNDERLINE: f32 = 2.0;
/// Event id returned by [`empty_state`] when its primary action is clicked.
pub const EMPTY_STATE_ACTION_ID: &str = "empty_state_action";

/// Radius of the coloured dot drawn by [`status_line`].
const STATUS_DOT_RADIUS: f32 = 3.0;
/// Side of the decorative glyph drawn by [`empty_state`].
const EMPTY_STATE_ICON_SIZE: f32 = 24.0;

/// One icon button offered by [`title_bar`].
///
/// `id` is the stable, caller-defined identifier returned when the button is
/// clicked; `active` is asked about the same id to render the pressed state.
pub struct ChromeAction {
    /// Icon drawn inside the button.
    pub icon: Icon,
    /// Tooltip / accessible label.
    pub tooltip: &'static str,
    /// Stable id reported back to the caller on click.
    pub id: &'static str,
}

/// Severity of a [`status_line`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusKind {
    /// Neutral information.
    Info,
    /// Completed / healthy.
    Success,
    /// Degraded but usable.
    Warning,
    /// Failed; the message is shown inline, never as a modal.
    Error,
}

// ---------------------------------------------------------------------------
// Pure helpers (unit-testable without a pointer or a GPU)
// ---------------------------------------------------------------------------

/// Step a tab selection by `step` (typically `-1` / `+1`), wrapping around
/// `len`. Returns `0` when there are no tabs, and clamps an out-of-range
/// `current` back into the strip before stepping.
pub fn next_tab(current: usize, len: usize, step: i32) -> usize {
    if len == 0 {
        return 0;
    }
    let start = current.min(len - 1) as i64;
    (start + step as i64).rem_euclid(len as i64) as usize
}

/// Height of the tab strip for these tokens.
pub fn tab_height(t: &Tokens) -> f32 {
    t.text_body + 2.0 * t.space_sm + TAB_UNDERLINE
}

/// Left-to-right rects for a run of tabs.
///
/// `widths` are the measured label widths; each tab adds `pad_x` of horizontal
/// padding on both sides and tabs are separated by `gap`.
pub fn tab_rects(
    origin: egui::Pos2,
    widths: &[f32],
    height: f32,
    pad_x: f32,
    gap: f32,
) -> Vec<egui::Rect> {
    let mut rects = Vec::with_capacity(widths.len());
    let mut x = origin.x;
    for width in widths {
        let rect = egui::Rect::from_min_size(
            egui::pos2(x, origin.y),
            egui::vec2(width + 2.0 * pad_x, height),
        );
        x = rect.right() + gap;
        rects.push(rect);
    }
    rects
}

/// Rects for `count` right-aligned square actions of side `size`, returned in
/// slice order (left to right) and ending at `right`.
pub fn action_rects(right: f32, top: f32, count: usize, size: f32, gap: f32) -> Vec<egui::Rect> {
    if count == 0 {
        return Vec::new();
    }
    let total = count as f32 * size + (count - 1) as f32 * gap;
    let mut x = right - total;
    let mut rects = Vec::with_capacity(count);
    for _ in 0..count {
        rects.push(egui::Rect::from_min_size(
            egui::pos2(x, top),
            egui::vec2(size, size),
        ));
        x += size + gap;
    }
    rects
}

/// Hit-test: index of the first rect containing `pos`.
pub fn hit_index(rects: &[egui::Rect], pos: egui::Pos2) -> Option<usize> {
    rects.iter().position(|rect| rect.contains(pos))
}

/// Colour of the title: text pulled slightly towards the accent so an item
/// name reads as the header of the panel without turning into a badge.
pub fn title_color(t: &Tokens) -> egui::Color32 {
    t.text.lerp_to_gamma(t.accent, 0.35)
}

/// Dot colour for a status line.
pub fn status_color(t: &Tokens, kind: StatusKind) -> egui::Color32 {
    match kind {
        StatusKind::Info => t.muted,
        StatusKind::Success => t.success,
        StatusKind::Warning => t.accent,
        StatusKind::Error => t.danger,
    }
}

/// Text colour for a status line. Errors are called out inline; every other
/// kind stays muted so the dot carries the meaning.
pub fn status_text_color(t: &Tokens, kind: StatusKind) -> egui::Color32 {
    match kind {
        StatusKind::Error => t.danger,
        StatusKind::Info | StatusKind::Success | StatusKind::Warning => t.muted,
    }
}

// ---------------------------------------------------------------------------
// Chrome widgets
// ---------------------------------------------------------------------------

/// One 28px row: optional title (accent-tinted, `text_title`), muted subtitle,
/// spacer, then right-aligned icon buttons.
///
/// Returns the `id` of the action that was clicked this frame, if any.
pub fn title_bar(
    ui: &mut egui::Ui,
    t: &Tokens,
    title: &str,
    subtitle: Option<&str>,
    actions: &[ChromeAction],
    active: impl Fn(&str) -> bool,
) -> Option<&'static str> {
    let width = ui.available_width().max(0.0);
    let (rect, _) =
        ui.allocate_exact_size(egui::vec2(width, TITLE_BAR_HEIGHT), egui::Sense::hover());

    {
        let painter = ui.painter().clone();
        painter.rect_filled(rect, 0.0, t.panel);
        let hairline = egui::Rect::from_min_max(
            egui::pos2(rect.left(), rect.bottom() - 1.0),
            rect.max,
        );
        painter.rect_filled(hairline, 0.0, t.line);
    }

    let pad = t.space_sm;
    let side = action_side(ui);
    let slots = action_rects(
        rect.right() - pad,
        rect.top() + (TITLE_BAR_HEIGHT - side) * 0.5,
        actions.len(),
        side,
        t.space_xs,
    );
    let actions_left = slots
        .first()
        .map_or(rect.right() - pad, |slot| slot.left());

    let mut clicked = None;

    let has_subtitle = subtitle.is_some_and(|s| !s.is_empty());
    if !title.is_empty() || has_subtitle {
        let title_rect = egui::Rect::from_min_max(
            egui::pos2(rect.left() + pad, rect.top()),
            egui::pos2(
                (actions_left - t.space_sm).max(rect.left() + pad),
                rect.bottom() - 1.0,
            ),
        );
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
                                .color(title_color(t)),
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

    for (slot, action) in slots.iter().zip(actions) {
        let is_active = active(action.id);
        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(*slot)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
            |ui| {
                if icon_button(ui, action.icon, action.tooltip, is_active).clicked() {
                    clicked = Some(action.id);
                }
            },
        );
    }

    clicked
}

/// Underline tabs: selected label in text colour with a 2px accent underline,
/// others muted, hovered ones in text colour.
///
/// Clicking a tab focuses the strip; while focused, Left/Right move the
/// selection (`step` of ±1, wrapping). Returns the clicked index, or the newly
/// selected index after a keyboard step.
pub fn tab_strip(
    ui: &mut egui::Ui,
    t: &Tokens,
    tabs: &[&str],
    selected: usize,
) -> Option<usize> {
    if tabs.is_empty() {
        return None;
    }

    let font = egui::FontId::proportional(t.text_body);
    let widths: Vec<f32> = tabs
        .iter()
        .map(|label| {
            ui.fonts(|fonts| {
                fonts
                    .layout_no_wrap((*label).to_owned(), font.clone(), t.muted)
                    .size()
                    .x
            })
        })
        .collect();

    let gap = t.space_sm;
    let pad_x = t.space_md;
    let height = tab_height(t);
    let base = tab_rects(egui::pos2(0.0, 0.0), &widths, height, pad_x, gap);
    let strip_width = base.last().map_or(0.0, |rect| rect.right()).max(0.0);

    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(strip_width, height),
        egui::Sense::click(),
    );
    let rects: Vec<egui::Rect> = base
        .iter()
        .map(|tab| tab.translate(rect.min.to_vec2()))
        .collect();

    let hovered = response
        .hover_pos()
        .and_then(|pos| hit_index(&rects, pos));

    let mut clicked = None;
    if response.clicked() {
        response.request_focus();
        clicked = response
            .interact_pointer_pos()
            .and_then(|pos| hit_index(&rects, pos));
    }

    let mut stepped = None;
    if response.has_focus() {
        let (left, right) = ui.input(|input| {
            (
                input.key_pressed(egui::Key::ArrowLeft),
                input.key_pressed(egui::Key::ArrowRight),
            )
        });
        if left {
            stepped = Some(next_tab(selected, tabs.len(), -1));
        } else if right {
            stepped = Some(next_tab(selected, tabs.len(), 1));
        }
        if left || right {
            // Keep the strip focused while stepping through it.
            response.request_focus();
        }
    }

    {
        let painter = ui.painter().clone();
        for (index, (label, tab_rect)) in tabs.iter().zip(&rects).enumerate() {
            let is_selected = index == selected;
            let color = if is_selected || hovered == Some(index) {
                t.text
            } else {
                t.muted
            };
            let galley = ui.fonts(|fonts| {
                fonts.layout_no_wrap((*label).to_owned(), font.clone(), color)
            });
            let text_pos = egui::pos2(
                tab_rect.center().x - galley.size().x * 0.5,
                tab_rect.center().y - galley.size().y * 0.5 - TAB_UNDERLINE * 0.5,
            );
            painter.galley(text_pos, galley, color);
            if is_selected {
                let underline = egui::Rect::from_min_max(
                    egui::pos2(tab_rect.left(), tab_rect.bottom() - TAB_UNDERLINE),
                    tab_rect.max,
                );
                painter.rect_filled(underline, 0.0, t.accent);
            }
        }
    }

    clicked.or(stepped)
}

/// Caps section header, a 1px divider, then the body — one vertical rhythm for
/// every group of controls.
pub fn section(
    ui: &mut egui::Ui,
    t: &Tokens,
    label: &str,
    body: impl FnOnce(&mut egui::Ui),
) {
    ui.vertical(|ui| {
        ui.add_space(t.space_md);
        if !label.is_empty() {
            ui.add(
                egui::Label::new(
                    egui::RichText::new(label.to_uppercase())
                        .size(t.text_caps)
                        .color(t.muted),
                )
                .selectable(false),
            );
            ui.add_space(t.space_xs);
        }
        let (line_rect, _) = ui.allocate_exact_size(
            egui::vec2(ui.available_width().max(0.0), 1.0),
            egui::Sense::hover(),
        );
        ui.painter().rect_filled(line_rect, 0.0, t.line);
        ui.add_space(t.space_sm);
        body(ui);
        ui.add_space(t.space_md);
    });
}

/// Side of a title-bar action slot: the style's `interact_size.y`, which is
/// exactly the square `icon_button` allocates, falling back to [`ACTION_SIZE`]
/// when the style is unusable or too tall for the bar.
fn action_side(ui: &egui::Ui) -> f32 {
    let side = ui.spacing().interact_size.y;
    if side.is_finite() && side > 0.0 && side <= TITLE_BAR_HEIGHT {
        side
    } else {
        ACTION_SIZE
    }
}

/// Draw an icon without offering an action for it.
///
/// The empty state's glyph is decorative, so it goes through
/// [`crate::icons::paint`] in the muted colour rather than `icon_button`.
fn decorative_icon(ui: &mut egui::Ui, t: &Tokens, icon: Icon) {
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(EMPTY_STATE_ICON_SIZE, EMPTY_STATE_ICON_SIZE),
        egui::Sense::hover(),
    );
    paint_icon(
        ui.painter(),
        rect.center(),
        EMPTY_STATE_ICON_SIZE,
        icon,
        t.muted,
    );
}

/// Centered muted icon / title / hint with at most one primary action.
///
/// Returns `Some(EMPTY_STATE_ACTION_ID)` (see [`EMPTY_STATE_ACTION_ID`]) when
/// the primary action was clicked this frame.
pub fn empty_state(
    ui: &mut egui::Ui,
    t: &Tokens,
    icon: Icon,
    title: &str,
    hint: &str,
    action: Option<&str>,
) -> Option<&'static str> {
    let mut clicked = false;
    ui.vertical_centered(|ui| {
        ui.add_space(t.space_lg);
        decorative_icon(ui, t, icon);
        ui.add_space(t.space_sm);
        if !title.is_empty() {
            ui.add(
                egui::Label::new(egui::RichText::new(title).size(t.text_strong).color(t.text))
                    .selectable(false),
            );
        }
        if !hint.is_empty() {
            ui.add(
                egui::Label::new(
                    egui::RichText::new(hint).size(t.text_body).color(t.muted),
                )
                .selectable(false),
            );
        }
        if let Some(label) = action {
            ui.add_space(t.space_md);
            let button = egui::Button::new(
                egui::RichText::new(label).size(t.text_body).color(t.surface),
            )
            .fill(t.accent)
            .corner_radius(t.radius_control);
            if ui.add(button).clicked() {
                clicked = true;
            }
        }
        ui.add_space(t.space_lg);
    });
    clicked.then_some(EMPTY_STATE_ACTION_ID)
}

/// Small single-line status message with a coloured dot on the left.
///
/// Errors are shown inline in the danger colour — the overlay never opens a
/// modal for them.
pub fn status_line(ui: &mut egui::Ui, t: &Tokens, text: &str, kind: StatusKind) {
    let dot_color = status_color(t, kind);
    let text_color = status_text_color(t, kind);
    // Match the row height to the actual label so the dot sits on its centre.
    let row_height = ui.fonts(|fonts| {
        fonts
            .layout_no_wrap(
                text.to_owned(),
                egui::FontId::proportional(t.text_body),
                t.muted,
            )
            .size()
            .y
    });
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = t.space_xs * 1.5;
        let (dot_rect, _) = ui.allocate_exact_size(
            egui::vec2(
                STATUS_DOT_RADIUS * 2.0,
                row_height.max(STATUS_DOT_RADIUS * 2.0),
            ),
            egui::Sense::hover(),
        );
        ui.painter()
            .circle_filled(dot_rect.center(), STATUS_DOT_RADIUS, dot_color);
        ui.add(
            egui::Label::new(egui::RichText::new(text).size(t.text_body).color(text_color))
                .selectable(false)
                .truncate(),
        );
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tokens() -> Tokens {
        Tokens::dark()
    }

    fn input() -> egui::RawInput {
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(900.0, 640.0),
            )),
            ..Default::default()
        }
    }

    /// Run one headless frame inside a central panel and return what the
    /// closure produced.
    fn headless<R>(run: impl FnOnce(&mut egui::Ui) -> R) -> R {
        let ctx = egui::Context::default();
        let mut run = Some(run);
        let mut out = None;
        let _ = ctx.run(input(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                if let Some(run) = run.take() {
                    out = Some(run(ui));
                }
            });
        });
        out.expect("closure ran")
    }

    const ACTIONS: [ChromeAction; 3] = [
        ChromeAction {
            icon: Icon::Pin,
            tooltip: "Pin",
            id: "pin",
        },
        ChromeAction {
            icon: Icon::Refresh,
            tooltip: "Refresh",
            id: "refresh",
        },
        ChromeAction {
            icon: Icon::Close,
            tooltip: "Close",
            id: "close",
        },
    ];

    // -- pure helpers -------------------------------------------------------

    #[test]
    fn next_tab_wraps_both_ways() {
        assert_eq!(next_tab(0, 3, 1), 1);
        assert_eq!(next_tab(2, 3, 1), 0);
        assert_eq!(next_tab(0, 3, -1), 2);
        assert_eq!(next_tab(1, 3, 0), 1);
        assert_eq!(next_tab(0, 1, 1), 0);
        // Degenerate inputs stay in range instead of panicking: an out-of-range
        // selection is clamped into the strip before stepping.
        assert_eq!(next_tab(0, 0, 1), 0);
        assert_eq!(next_tab(9, 3, 1), 0);
        assert_eq!(next_tab(9, 3, -1), 1);
    }

    #[test]
    fn tab_rects_are_left_to_right_with_padding_and_gap() {
        let rects = tab_rects(
            egui::pos2(10.0, 4.0),
            &[30.0, 50.0, 20.0],
            24.0,
            6.0,
            8.0,
        );
        assert_eq!(rects.len(), 3);
        assert_eq!(rects[0].min, egui::pos2(10.0, 4.0));
        assert_eq!(rects[0].width(), 42.0);
        assert_eq!(rects[0].height(), 24.0);
        assert_eq!(rects[1].min.x, 10.0 + 42.0 + 8.0);
        assert_eq!(rects[1].width(), 62.0);
        assert_eq!(rects[2].min.x, rects[1].right() + 8.0);
        assert_eq!(rects[2].width(), 32.0);
        // Rects never overlap.
        for pair in rects.windows(2) {
            assert!(pair[0].right() < pair[1].left());
        }
    }

    #[test]
    fn hit_index_picks_the_tab_under_the_pointer() {
        let rects = tab_rects(egui::Pos2::ZERO, &[40.0, 60.0], 24.0, 8.0, 8.0);
        assert_eq!(hit_index(&rects, rects[0].center()), Some(0));
        assert_eq!(hit_index(&rects, rects[1].center()), Some(1));
        // Inside the gap between tabs.
        let gap_point = egui::pos2(rects[0].right() + 4.0, rects[0].center().y);
        assert_eq!(hit_index(&rects, gap_point), None);
        // Below the strip.
        assert_eq!(
            hit_index(&rects, egui::pos2(rects[0].center().x, 40.0)),
            None
        );
    }

    #[test]
    fn action_rects_are_right_aligned_in_slice_order() {
        let rects = action_rects(200.0, 10.0, 3, 24.0, 4.0);
        assert_eq!(rects.len(), 3);
        assert_eq!(rects[2].right(), 200.0);
        assert_eq!(rects[2].min.x, 176.0);
        assert_eq!(rects[1].min.x, 148.0);
        assert_eq!(rects[0].min.x, 120.0);
        assert_eq!(rects[0].min.y, 10.0);
        assert_eq!(rects[0].height(), 24.0);
        assert_eq!(hit_index(&rects, rects[1].center()), Some(1));
        assert_eq!(hit_index(&rects, egui::pos2(10.0, 10.0)), None);
        assert!(action_rects(100.0, 0.0, 0, 24.0, 4.0).is_empty());
    }

    #[test]
    fn status_colors_separate_the_four_kinds() {
        let t = tokens();
        assert_eq!(status_color(&t, StatusKind::Info), t.muted);
        assert_eq!(status_color(&t, StatusKind::Success), t.success);
        assert_eq!(status_color(&t, StatusKind::Warning), t.accent);
        assert_eq!(status_color(&t, StatusKind::Error), t.danger);
        assert_eq!(status_text_color(&t, StatusKind::Error), t.danger);
        assert_eq!(status_text_color(&t, StatusKind::Info), t.muted);
        // A title leans towards the accent but stays readable as body text.
        assert_ne!(title_color(&t), t.muted);
    }

    // -- title bar ----------------------------------------------------------

    #[test]
    fn title_bar_renders_with_and_without_subtitle_and_returns_none() {
        let t = tokens();
        let with_sub = headless(|ui| title_bar(ui, &t, "Ornate Belt", Some("Rare"), &ACTIONS, |_| false));
        assert_eq!(with_sub, None);

        let without_sub = headless(|ui| title_bar(ui, &t, "Ornate Belt", None, &ACTIONS, |_| false));
        assert_eq!(without_sub, None);

        let bare = headless(|ui| title_bar(ui, &t, "", None, &[], |_| false));
        assert_eq!(bare, None);
    }

    #[test]
    fn title_bar_active_state_does_not_click_on_its_own() {
        let t = tokens();
        let result = headless(|ui| {
            title_bar(ui, &t, "Crafting", Some("3 mods"), &ACTIONS, |id| id == "pin")
        });
        assert_eq!(result, None);
    }

    /// Draw the bar in a fixed area, click the middle action ("refresh") and
    /// expect its id back.
    #[test]
    fn title_bar_click_returns_the_clicked_action_id() {
        let t = tokens();
        let ctx = egui::Context::default();

        let mut bar_rect = egui::Rect::NOTHING;
        let draw = |ctx: &egui::Context,
                    events: Vec<egui::Event>,
                    bar_rect: &mut egui::Rect|
         -> Option<&'static str> {
            let mut raw = input();
            raw.events = events;
            let mut output_slot = None;
            let _ = ctx.run(raw, |ctx| {
                egui::Area::new(egui::Id::new("chrome_title_bar_test"))
                    .fixed_pos(egui::Pos2::ZERO)
                    .show(ctx, |ui| {
                        *bar_rect = ui.available_rect_before_wrap();
                        output_slot = title_bar(ui, &t, "Ornate Belt", Some("Rare"), &ACTIONS, |_| {
                            false
                        });
                    });
            });
            output_slot
        };

        assert_eq!(draw(&ctx, Vec::new(), &mut bar_rect), None);
        assert_eq!(draw(&ctx, Vec::new(), &mut bar_rect), None);

        let side = ctx.style().spacing.interact_size.y;
        let slots = action_rects(
            bar_rect.right() - t.space_sm,
            bar_rect.top() + (TITLE_BAR_HEIGHT - side) * 0.5,
            ACTIONS.len(),
            side,
            t.space_xs,
        );
        let target = slots[1].center();

        assert_eq!(
            draw(&ctx, vec![egui::Event::PointerMoved(target)], &mut bar_rect),
            None
        );
        let pressed = draw(
            &ctx,
            vec![egui::Event::PointerButton {
                pos: target,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }],
            &mut bar_rect,
        );
        assert_eq!(pressed, None);
        let released = draw(
            &ctx,
            vec![egui::Event::PointerButton {
                pos: target,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
            &mut bar_rect,
        );
        assert_eq!(released, Some("refresh"));
    }

    // -- tab strip ----------------------------------------------------------

    #[test]
    fn tab_strip_renders_without_tabs() {
        let t = tokens();
        let result = headless(|ui| tab_strip(ui, &t, &[], 0));
        assert_eq!(result, None);
    }

    #[test]
    fn tab_strip_renders_an_out_of_range_selection() {
        let t = tokens();
        let tabs = ["Price", "Crafting", "History"];
        let result = headless(|ui| tab_strip(ui, &t, &tabs, 7));
        assert_eq!(result, None);
    }

    /// End-to-end pointer + keyboard flow: draw the strip in a fixed area,
    /// click the middle tab, then step with the right arrow key.
    #[test]
    fn tab_strip_click_selects_and_keeps_keyboard_focus() {
        let t = tokens();
        let tabs = ["Price", "Crafting", "History"];
        let ctx = egui::Context::default();

        let draw = |ctx: &egui::Context,
                    events: Vec<egui::Event>,
                    selected: usize,
                    origin: &mut egui::Pos2|
         -> Option<usize> {
            let mut raw = input();
            raw.events = events;
            let mut output_slot = None;
            let _ = ctx.run(raw, |ctx| {
                egui::Area::new(egui::Id::new("chrome_tab_strip_test"))
                    .fixed_pos(egui::Pos2::ZERO)
                    .show(ctx, |ui| {
                        *origin = ui.available_rect_before_wrap().min;
                        output_slot = tab_strip(ui, &t, &tabs, selected);
                    });
            });
            output_slot
        };

        let mut origin = egui::Pos2::ZERO;
        // Two warm-up frames so the area's position settles.
        assert_eq!(draw(&ctx, Vec::new(), 0, &mut origin), None);
        assert_eq!(draw(&ctx, Vec::new(), 0, &mut origin), None);

        // Same math the widget uses, anchored at the area's content origin.
        let widths: Vec<f32> = ctx.fonts(|fonts| {
            tabs.iter()
                .map(|label| {
                    fonts
                        .layout_no_wrap(
                            (*label).to_owned(),
                            egui::FontId::proportional(t.text_body),
                            t.muted,
                        )
                        .size()
                        .x
                })
                .collect()
        });
        let rects = tab_rects(origin, &widths, tab_height(&t), t.space_md, t.space_sm);
        let target = rects[1].center();

        // Hover, press, release.
        assert_eq!(draw(&ctx, vec![egui::Event::PointerMoved(target)], 0, &mut origin), None);
        assert_eq!(
            draw(
                &ctx,
                vec![egui::Event::PointerButton {
                    pos: target,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                }],
                0,
                &mut origin,
            ),
            None
        );
        let clicked = draw(
            &ctx,
            vec![egui::Event::PointerButton {
                pos: target,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
            0,
            &mut origin,
        );
        assert_eq!(clicked, Some(1), "clicking the middle tab must select it");

        // The strip asked for focus on click, so the arrow key steps from it.
        let arrow_right = vec![egui::Event::Key {
            key: egui::Key::ArrowRight,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }];
        let stepped = draw(&ctx, arrow_right.clone(), 1, &mut origin);
        assert_eq!(stepped, Some(2), "arrow right steps past the last tab");

        // And again: wrapping back to the first tab.
        let wrapped = draw(&ctx, arrow_right, 2, &mut origin);
        assert_eq!(wrapped, Some(0));
    }

    // -- section ------------------------------------------------------------

    #[test]
    fn section_renders_a_header_and_body() {
        let t = tokens();
        let mut body_ran = false;
        let (): () = headless(|ui| {
            section(ui, &t, "Mods", |ui| {
                body_ran = true;
                ui.label("fire_resonance_%");
            });
        });
        assert!(body_ran);
        // Empty label is allowed too (line + body only).
        let (): () = headless(|ui| section(ui, &t, "", |ui| {
            ui.label("body");
        }));
    }

    // -- empty state --------------------------------------------------------

    #[test]
    fn empty_state_renders_with_and_without_action() {
        let t = tokens();
        let without = headless(|ui| {
            empty_state(ui, &t, Icon::Search, "No listings", "Try a wider search", None)
        });
        assert_eq!(without, None);

        let with = headless(|ui| {
            empty_state(
                ui,
                &t,
                Icon::Search,
                "No listings",
                "Try a wider search",
                Some("Retry"),
            )
        });
        assert_eq!(with, None);
    }

    // -- status line --------------------------------------------------------

    #[test]
    fn status_line_renders_for_all_four_kinds() {
        let t = tokens();
        for kind in [
            StatusKind::Info,
            StatusKind::Success,
            StatusKind::Warning,
            StatusKind::Error,
        ] {
            let (): () = headless(|ui| status_line(ui, &t, "trade api timed out", kind));
        }
        // Also inside a horizontal toolbar, where the available height is tight.
        let (): () = headless(|ui| {
            ui.horizontal(|ui| status_line(ui, &t, "synced 2m ago", StatusKind::Success));
        });
    }
}
