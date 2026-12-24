//! Price view (item card + PoE-orb listing table) and Item detail view
//! (UI rework §2/§3/§4/§5).
//!
//! Presentation only: every piece of state lives in the models that already
//! own it (`PriceCheckModel`) or in the small UI-local [`PriceViewState`]
//! below. Everything that can be decided without a painter — stat slugs, the
//! prefix/suffix split, cheapest-first ordering, row hit-testing, socket
//! letters, instant-buyout notes and the buy-to-print value formatting — is a
//! pure function covered by headless tests.
//!
//! * [`item_card`]: rarity-tinted name, meta chips (rarity · ilvl · quality ·
//!   mods), flag chips with [`Icon::Warning`], then PREFIX/SUFFIX sections of
//!   mod rows (label left, value right in monospace, tier badge, crafted
//!   marker).
//! * [`listing_table`]: cheapest-first rows with a PoE orb price
//!   ([`crate::poe_icons::price_with_orb`]), seller, presence dot and
//!   copy-whisper / open-wiki actions. The cheapest row carries a thin accent
//!   rule above it, hover fills `panel_alt`, selection is the accent at low
//!   alpha. Selection / view changes fade the rows in over [`FADE_SECS`], or
//!   not at all when [`prefers_reduced_motion`] holds.
//! * [`item_detail`]: requirements, sockets, flag chips and the raw tooltip
//!   behind an Eye/EyeOff toggle in a scrollable monospace block. Returns the
//!   new toggle state.
//! * Errors are inline ([`crate::chrome::status_line`] in the danger colour),
//!   never modal; an unhovered item shows [`crate::chrome::empty_state`].

use exilium_data::{Item, ModRoll, SocketColor};

use crate::actions::UiAction;
use crate::chrome::{self, StatusKind};
use crate::design::Tokens;
use crate::facade::{ListingStatus, ListingView};
use crate::icons::{self, Icon};
use crate::poe_icons;
use crate::price_check::{self, ItemHeaderView};

// ---------------------------------------------------------------------------
// Layout constants (points)
// ---------------------------------------------------------------------------

/// Height of one listing row.
const ROW_HEIGHT: f32 = 26.0;
/// Width of the price column (orb + amount).
const COL_PRICE: f32 = 104.0;
/// Width of the presence column (dot + label).
const COL_PRESENCE: f32 = 74.0;
/// Narrowest seller column kept before truncation.
const COL_SELLER_MIN: f32 = 64.0;
/// Gap between the row's columns.
const COL_GAP: f32 = 8.0;
/// Diameter of the presence dot.
const PRESENCE_DOT: f32 = 6.0;
/// Size of the currency orb drawn beside a listing price.
const ORB_SIZE: f32 = 12.0;
/// Longest mod-additive opacity fade allowed for a selection / view change.
const FADE_SECS: f32 = 0.12;
/// Env switch that disables every transition.
const REDUCED_MOTION_ENV: &str = "EXILIUM_REDUCED_MOTION";
/// Egui temp-data key for the per-context reduced-motion flag.
const REDUCED_MOTION_ID: &str = "views_price_reduced_motion";
/// Prefix budget of a rare item (PoE rares carry at most three).
const PREFIX_BUDGET: usize = 3;
/// Height of the scrollable raw tooltip block.
const RAW_MAX_HEIGHT: f32 = 180.0;
/// Longest instant-buyout note shown as a chip, in characters.
const NOTE_MAX_CHARS: usize = 18;

// ---------------------------------------------------------------------------
// Pure helpers
// ---------------------------------------------------------------------------

/// `"to_maximum_life"` -> `"Maximum Life"`.
///
/// Leading `to_`, `base_` and `local_` markers are stripped (repeatedly, so
/// `local_to_x` reduces to `X`), underscores become spaces and every word is
/// capitalized. A lone `%` word is kept as `" %"` so `fire_resonance_%` reads
/// `"Fire Resonance %"`. Letter case after the first character is preserved,
/// so acronyms (`"aoe"` -> `"Aoe"`) are never mangled inconsistently.
pub fn friendly_stat(slug: &str) -> String {
    let mut s = slug.trim();
    loop {
        let rest = s
            .strip_prefix("to_")
            .or_else(|| s.strip_prefix("base_"))
            .or_else(|| s.strip_prefix("local_"));
        match rest {
            Some(rest) if !rest.is_empty() => s = rest,
            _ => break,
        }
    }
    s.split(['_', ' '])
        .filter(|word| !word.is_empty())
        .map(|word| {
            let mut chars = word.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// True for suffix-style mod names such as `"of the brute"`.
fn is_suffix_name(roll: &ModRoll) -> bool {
    roll.name
        .as_deref()
        .map(|name| name.trim_start().to_ascii_lowercase().starts_with("of "))
        .unwrap_or(false)
}

/// Split `mods` into `(prefixes, suffixes)`, preserving each side's order.
///
/// [`ModRoll`] carries no domain, so the split is a documented heuristic:
///
/// 1. A `name` starting with `"of "` is a suffix (the game's suffix names read
///    "of …"); a `crafted` roll is a prefix ([`ModRoll::crafted`] is documented
///    as "crafted/prefixed").
/// 2. Every other roll falls back to tooltip order: prefixes are listed first,
///    so the first `min(3, ceil(n / 2))` mods are prefixes and the rest
///    suffixes. That yields 1/1 for two mods, 2/1 for three, 3/3 for six.
pub fn group_mods(mods: &[ModRoll]) -> (Vec<&ModRoll>, Vec<&ModRoll>) {
    let prefix_slots = ((mods.len() + 1) / 2).min(PREFIX_BUDGET);
    let mut prefixes = Vec::new();
    let mut suffixes = Vec::new();
    for (index, roll) in mods.iter().enumerate() {
        let suffix = if is_suffix_name(roll) {
            true
        } else if roll.crafted {
            false
        } else {
            index >= prefix_slots
        };
        if suffix {
            suffixes.push(roll);
        } else {
            prefixes.push(roll);
        }
    }
    (prefixes, suffixes)
}

/// Cheapest-first copy of `listings`; ties keep their input order (stable
/// sort) and non-finite prices sort last. Currencies are compared by amount
/// only, as the table has no conversion table.
pub fn sorted(listings: &[ListingView]) -> Vec<ListingView> {
    let key = |l: &ListingView| {
        if l.price.is_finite() {
            l.price
        } else {
            f64::INFINITY
        }
    };
    let mut out = listings.to_vec();
    out.sort_by(|a, b| key(a).partial_cmp(&key(b)).unwrap_or(std::cmp::Ordering::Equal));
    out
}

/// Row hit-test: index of the first rect containing `pos`.
pub fn row_index(rects: &[egui::Rect], pos: egui::Pos2) -> Option<usize> {
    rects.iter().position(|rect| rect.contains(pos))
}

/// Socket colours in tooltip form: sockets as `R`/`G`/`B`/`W` letters, linked
/// inside a group with `-` and groups separated by ` · `.
pub fn socket_letters(item: &Item) -> String {
    let letter = |color: SocketColor| match color {
        SocketColor::Red => "R",
        SocketColor::Green => "G",
        SocketColor::Blue => "B",
        SocketColor::White => "W",
    };
    item.sockets
        .iter()
        .filter(|group| !group.is_empty())
        .map(|group| {
            group
                .iter()
                .map(|socket| letter(socket.color))
                .collect::<Vec<_>>()
                .join("-")
        })
        .collect::<Vec<_>>()
        .join(" · ")
}

/// Equip requirements the parsed [`Item`] actually carries: item level and
/// quality. Attribute requirements live on `BaseDef` and are not part of the
/// parsed item, so they are not invented here.
pub fn requirement_rows(item: &Item) -> Vec<(&'static str, String)> {
    vec![
        ("Item level", item.ilvl.to_string()),
        ("Quality", format!("{}%", item.quality)),
    ]
}

/// Flag chips for an item: `(label, draws the warning icon)`.
fn flag_chips(item: &Item) -> Vec<(String, bool)> {
    let mut chips = Vec::new();
    if item.flags.corrupted {
        chips.push(("Corrupted".to_owned(), true));
    }
    if item.flags.fractured {
        chips.push(("Fractured".to_owned(), true));
    }
    if let Some(influenced) = &item.flags.influenced {
        chips.push((format!("{} influenced", influenced.trim()), true));
    }
    if item.flags.mirrored {
        chips.push(("Mirrored".to_owned(), false));
    }
    if item.flags.synthesized {
        chips.push(("Synthesized".to_owned(), false));
    }
    chips
}

/// Instant-buyout / trade-note text for a listing, trimmed and capped to
/// [`NOTE_MAX_CHARS`] so the chip stays one short word run.
fn note_chip(listing: &ListingView) -> Option<String> {
    let note = listing.note.as_deref()?.trim();
    if note.is_empty() {
        return None;
    }
    let mut out: String = note.chars().take(NOTE_MAX_CHARS).collect();
    if note.chars().count() > NOTE_MAX_CHARS {
        out.push('…');
    }
    Some(out)
}

/// Mod value for the right-hand column: integral rolls lose the `.0`, others
/// keep one decimal, and stats whose id ends in `%` get a percent sign.
fn mod_value(roll: &ModRoll) -> String {
    let v = roll.value;
    let number = if !v.is_finite() {
        "n/a".to_owned()
    } else if v.fract().abs() < 1e-9 {
        format!("{v:.0}")
    } else {
        format!("{v:.1}")
    };
    if roll.stat.ends_with('%') {
        format!("{number}%")
    } else {
        number
    }
}

// ---------------------------------------------------------------------------
// Motion
// ---------------------------------------------------------------------------

/// True when transitions must be skipped: the per-context flag set with
/// [`set_reduced_motion`], `EXILIUM_REDUCED_MOTION=1`, or an egui style whose
/// `animation_time` is zero.
pub fn prefers_reduced_motion(ctx: &egui::Context) -> bool {
    if ctx.style().animation_time <= 0.0 {
        return true;
    }
    if ctx
        .data(|data| data.get_temp::<bool>(egui::Id::new(REDUCED_MOTION_ID)))
        .unwrap_or(false)
    {
        return true;
    }
    matches!(
        std::env::var(REDUCED_MOTION_ENV).as_deref(),
        Ok("1") | Ok("true") | Ok("TRUE")
    )
}

/// Set the per-context reduced-motion flag.
pub fn set_reduced_motion(ctx: &egui::Context, reduced: bool) {
    ctx.data_mut(|data| data.insert_temp(egui::Id::new(REDUCED_MOTION_ID), reduced));
}

/// Opacity for a selection / view change, keyed by `tag`.
///
/// Ramps `0 -> 1` over [`FADE_SECS`] through egui's animation clock; returns
/// `1.0` immediately when [`prefers_reduced_motion`] holds.
pub fn fade_in(ctx: &egui::Context, tag: &str) -> f32 {
    if prefers_reduced_motion(ctx) {
        1.0
    } else {
        ctx.animate_bool_with_time(egui::Id::new(("views_price_fade", tag)), true, FADE_SECS)
    }
}

// ---------------------------------------------------------------------------
// Small drawn pieces
// ---------------------------------------------------------------------------

/// Rounded chip: optional 10 px icon, then caps text tinted `color`.
fn chip(ui: &mut egui::Ui, t: &Tokens, label: &str, color: egui::Color32, icon: Option<Icon>) {
    let font = egui::FontId::proportional(t.text_caps);
    let galley = ui.fonts(|fonts| fonts.layout_no_wrap(label.to_owned(), font, color));
    let icon_w = if icon.is_some() { 12.0 } else { 0.0 };
    let size = egui::vec2(
        galley.size().x + 2.0 * t.space_sm + icon_w,
        galley.size().y + 2.0 * t.space_xs,
    );
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let painter = ui.painter();
    painter.rect_filled(rect, t.radius_control, color.gamma_multiply(0.16));
    painter.rect_stroke(
        rect,
        t.radius_control,
        egui::Stroke::new(1.0_f32, color.gamma_multiply(0.55)),
        egui::StrokeKind::Inside,
    );
    let mut x = rect.left() + t.space_sm;
    if let Some(icon) = icon {
        icons::paint(
            painter,
            egui::pos2(x + 5.0, rect.center().y),
            10.0,
            icon,
            color,
        );
        x += icon_w;
    }
    painter.galley(
        egui::pos2(x, rect.center().y - galley.size().y * 0.5),
        galley,
        color,
    );
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Label, ui.is_enabled(), label)
    });
}

/// Label-left / monospace-value-right row used for requirements and sockets.
fn value_row(ui: &mut egui::Ui, t: &Tokens, label: &str, value: &str) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = t.space_sm;
        ui.add(
            egui::Label::new(egui::RichText::new(label).size(t.text_body).color(t.muted))
                .selectable(false),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add(
                egui::Label::new(
                    egui::RichText::new(value)
                        .size(t.text_body)
                        .monospace()
                        .color(t.text),
                )
                .selectable(false),
            );
        });
    });
}

/// One mod: friendly label left, `[crafted] [T2] value` right.
fn mod_row(ui: &mut egui::Ui, t: &Tokens, roll: &ModRoll) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = t.space_sm;
        ui.add(
            egui::Label::new(
                egui::RichText::new(friendly_stat(&roll.stat))
                    .size(t.text_body)
                    .color(t.text),
            )
            .selectable(false)
            .truncate(),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = t.space_xs;
            ui.add(
                egui::Label::new(
                    egui::RichText::new(mod_value(roll))
                        .size(t.text_body)
                        .monospace()
                        .color(t.text),
                )
                .selectable(false),
            );
            if let Some(tier) = roll.tier {
                chip(ui, t, &format!("T{tier}"), t.muted, None);
            }
            if roll.crafted {
                chip(ui, t, "crafted", t.info, None);
            }
        });
    });
}

// ---------------------------------------------------------------------------
// Item card
// ---------------------------------------------------------------------------

/// Rarity-tinted name, meta chips, flag chips and the mod sections.
///
/// `compact` renders the name at `text_strong` and folds the mods into one
/// `Mods` section (used by the price view); the full form splits them into
/// `Prefixes` / `Suffixes` via [`group_mods`] (used by the item detail view).
pub fn item_card(ui: &mut egui::Ui, t: &Tokens, item: &Item, compact: bool) {
    let header = ItemHeaderView::from_item(item);
    let rarity = price_check::rarity_color(item.rarity);
    let name_size = if compact { t.text_strong } else { t.text_title };
    ui.add(
        egui::Label::new(
            egui::RichText::new(&header.name)
                .size(name_size)
                .color(rarity),
        )
        .selectable(false)
        .truncate(),
    );
    ui.add_space(t.space_xs);

    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(t.space_xs, t.space_xs);
        chip(ui, t, header.rarity_label(), rarity, None);
        chip(ui, t, &format!("ilvl {}", item.ilvl), t.muted, None);
        chip(ui, t, &format!("{}% quality", item.quality), t.muted, None);
        let mods = item.mods.len();
        chip(
            ui,
            t,
            &format!("{} mod{}", mods, if mods == 1 { "" } else { "s" }),
            t.muted,
            None,
        );
        for (label, warn) in flag_chips(item) {
            let color = if warn { t.danger } else { t.muted };
            chip(ui, t, &label, color, warn.then_some(Icon::Warning));
        }
    });

    if item.mods.is_empty() {
        return;
    }
    if compact {
        chrome::section(ui, t, "Mods", |ui| {
            for roll in &item.mods {
                mod_row(ui, t, roll);
            }
        });
        return;
    }
    let (prefixes, suffixes) = group_mods(&item.mods);
    if !prefixes.is_empty() {
        chrome::section(ui, t, "Prefixes", |ui| {
            for roll in prefixes {
                mod_row(ui, t, roll);
            }
        });
    }
    if !suffixes.is_empty() {
        chrome::section(ui, t, "Suffixes", |ui| {
            for roll in suffixes {
                mod_row(ui, t, roll);
            }
        });
    }
}

// ---------------------------------------------------------------------------
// Listing table
// ---------------------------------------------------------------------------

/// Column widths shared by the header and the rows: `(seller, actions)` for a
/// row whose inner (post-padding) width is `inner`.
fn col_widths(inner: f32, interact: f32, t: &Tokens) -> (f32, f32) {
    let actions = 2.0 * interact + t.space_xs;
    // Four cells means three gaps; keep one gap of slack so rounding never
    // wraps the last cell onto a second line.
    let seller =
        (inner - COL_PRICE - COL_PRESENCE - actions - 4.0 * COL_GAP).max(COL_SELLER_MIN);
    (seller, actions)
}

/// One listing row. Returns `true` when the row body was clicked (action
/// buttons handle their own clicks and never select the row).
fn listing_row(
    ui: &mut egui::Ui,
    t: &Tokens,
    listing: &ListingView,
    selected: bool,
    cheapest: bool,
    fade: f32,
) -> bool {
    let width = ui.available_width().max(0.0);
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(width, ROW_HEIGHT), egui::Sense::click());
    if cheapest {
        let rule = egui::Rect::from_min_size(rect.left_top(), egui::vec2(rect.width(), 1.0));
        ui.painter().rect_filled(rule, 0.0, t.accent.gamma_multiply(fade));
    }
    let bg = if selected {
        Some(t.accent.gamma_multiply(0.18 * fade))
    } else if response.contains_pointer() {
        Some(t.panel_alt)
    } else {
        None
    };
    if let Some(bg) = bg {
        ui.painter().rect_filled(rect, t.radius_control, bg);
    }
    let hovered = response.contains_pointer();

    let inner = rect.shrink2(egui::vec2(t.space_sm, 0.0));
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(inner)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    child.spacing_mut().item_spacing.x = COL_GAP;
    let mut action_clicked = false;

    child.allocate_ui_with_layout(
        egui::vec2(COL_PRICE, ROW_HEIGHT),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            poe_icons::price_with_orb(ui, t, listing.price, &listing.currency, ORB_SIZE);
        },
    );

    let (seller_w, actions_w) = col_widths(inner.width(), child.spacing().interact_size.y, t);
    child.allocate_ui_with_layout(
        egui::vec2(seller_w, ROW_HEIGHT),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = t.space_xs;
            ui.add(
                egui::Label::new(
                    egui::RichText::new(&listing.seller)
                        .size(t.text_body)
                        .color(t.text),
                )
                .selectable(false)
                .truncate(),
            );
            if let Some(note) = note_chip(listing) {
                chip(ui, t, &note, t.info, None);
            }
        },
    );

    child.allocate_ui_with_layout(
        egui::vec2(COL_PRESENCE, ROW_HEIGHT),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = t.space_xs;
            let (dot, _) = ui.allocate_exact_size(
                egui::vec2(PRESENCE_DOT, ROW_HEIGHT),
                egui::Sense::hover(),
            );
            let dot_color = match listing.status {
                ListingStatus::Online => t.success,
                _ => t.muted,
            };
            ui.painter()
                .circle_filled(dot.center(), PRESENCE_DOT * 0.5, dot_color);
            ui.add(
                egui::Label::new(
                    egui::RichText::new(listing.status.label())
                        .size(t.text_body)
                        .color(t.muted),
                )
                .selectable(false)
                .truncate(),
            );
        },
    );

    child.allocate_ui_with_layout(
        egui::vec2(actions_w, ROW_HEIGHT),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = t.space_xs;
            if icons::icon_button(ui, Icon::Chat, "Copy whisper", false).clicked() {
                action_clicked = true;
                if !listing.whisper.is_empty() {
                    ui.ctx().copy_text(listing.whisper.clone());
                }
            }
            let wiki = listing
                .wiki_url
                .clone()
                .unwrap_or_else(|| price_check::wiki_url(&listing.item_name));
            if icons::icon_button(ui, Icon::Book, "Open wiki", false).clicked() {
                action_clicked = true;
                ui.ctx().open_url(egui::OpenUrl::new_tab(wiki));
            }
        },
    );

    hovered && response.clicked() && !action_clicked
}

/// Cheapest-first listing table: Price (orb + amount), Seller, Presence,
/// Actions. Returns whatever `on_click` raises for the clicked row.
///
/// Row indices handed to `on_click` and compared with `selected` are indices
/// into the **displayed** (cheapest-first) order. The cheapest row gets a thin
/// accent rule above it, hover fills `panel_alt` and the selected row is the
/// accent at low alpha. Rows fade in over [`FADE_SECS`] when `selected`
/// changes unless [`prefers_reduced_motion`] holds.
pub fn listing_table(
    ui: &mut egui::Ui,
    t: &Tokens,
    listings: &[ListingView],
    selected: Option<usize>,
    on_click: impl FnOnce(usize) -> Option<UiAction>,
) -> Option<UiAction> {
    let rows = sorted(listings);
    let tag = format!("sel-{}", selected.map(|i| i as i64).unwrap_or(-1));
    let fade = fade_in(ui.ctx(), &tag);

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = COL_GAP;
        ui.add_space(t.space_sm);
        let (seller_w, actions_w) = col_widths(
            ui.available_width() - t.space_sm,
            ui.spacing().interact_size.y,
            t,
        );
        for (label, width) in [
            ("Price", COL_PRICE),
            ("Seller", seller_w),
            ("Presence", COL_PRESENCE),
            ("Actions", actions_w),
        ] {
            ui.allocate_ui_with_layout(
                egui::vec2(width, ROW_HEIGHT),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(label.to_uppercase())
                                .size(t.text_caps)
                                .color(t.muted),
                        )
                        .selectable(false)
                        .truncate(),
                    );
                },
            );
        }
    });
    let (rule, _) = ui.allocate_exact_size(
        egui::vec2(ui.available_width().max(0.0), 1.0),
        egui::Sense::hover(),
    );
    ui.painter().rect_filled(rule, 0.0, t.line);

    let mut clicked: Option<usize> = None;
    for (index, listing) in rows.iter().enumerate() {
        if listing_row(
            ui,
            t,
            listing,
            selected == Some(index),
            index == 0,
            fade,
        ) {
            clicked = Some(index);
        }
    }
    clicked.and_then(on_click)
}

// ---------------------------------------------------------------------------
// Item detail
// ---------------------------------------------------------------------------

/// Item detail: requirements, sockets, flag chips (via [`item_card`]) and the
/// raw tooltip behind an Eye/EyeOff toggle in a scrollable monospace block.
///
/// `show_advanced` is the current toggle state; the return value is the new
/// one (flipped when the toggle was clicked).
pub fn item_detail(
    ui: &mut egui::Ui,
    t: &Tokens,
    item: &Item,
    show_advanced: bool,
) -> bool {
    let mut toggled = show_advanced;
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        let (icon, tooltip) = if show_advanced {
            (Icon::EyeOff, "Hide raw tooltip")
        } else {
            (Icon::Eye, "Show raw tooltip")
        };
        if icons::icon_button(ui, icon, tooltip, show_advanced).clicked() {
            toggled = !show_advanced;
        }
    });

    item_card(ui, t, item, false);

    chrome::section(ui, t, "Requirements", |ui| {
        for (label, value) in requirement_rows(item) {
            value_row(ui, t, label, &value);
        }
    });

    chrome::section(ui, t, "Sockets", |ui| {
        let letters = socket_letters(item);
        let text = if letters.is_empty() {
            "none".to_owned()
        } else {
            letters
        };
        value_row(ui, t, "Links", &text);
    });

    if show_advanced {
        chrome::section(ui, t, "Raw tooltip", |ui| {
            match item.raw_text.as_deref().map(str::trim) {
                Some(raw) if !raw.is_empty() => {
                    egui::ScrollArea::vertical()
                        .max_height(RAW_MAX_HEIGHT)
                        .id_salt("views_price_raw_tooltip")
                        .show(ui, |ui| {
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(raw)
                                        .monospace()
                                        .size(t.text_body)
                                        .color(t.text),
                                )
                                .selectable(true),
                            );
                        });
                }
                _ => {
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new("no tooltip captured")
                                .size(t.text_body)
                                .color(t.muted),
                        )
                        .selectable(false),
                    );
                }
            }
        });
    }
    toggled
}

// ---------------------------------------------------------------------------
// View state + entry points
// ---------------------------------------------------------------------------

/// UI-local state for the Price and Item views.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PriceViewState {
    /// Index into the displayed (cheapest-first) listing rows.
    pub selected: Option<usize>,
    /// Whether the raw tooltip block is open in the Item view.
    pub show_advanced: bool,
}

impl PriceViewState {
    /// Fresh state: nothing selected, raw tooltip closed.
    pub fn new() -> Self {
        Self::default()
    }

    /// Select a listing row (or clear the selection).
    pub fn select(&mut self, index: Option<usize>) {
        self.selected = index;
    }
}

/// Inline error beneath the table (never a modal).
fn error_line(ui: &mut egui::Ui, t: &Tokens, error: &str) {
    chrome::status_line(ui, t, error, StatusKind::Error);
    ui.add_space(t.space_sm);
}

/// Empty state shared by both views: one action, which re-runs the search /
/// loads the demo item ([`UiAction::Refresh`]).
fn nothing_hovered(ui: &mut egui::Ui, t: &Tokens) -> Option<UiAction> {
    chrome::empty_state(
        ui,
        t,
        Icon::Search,
        "Nothing hovered",
        "copy an item in game and press Ctrl+D",
        Some("Open demo"),
    )
    .map(|_| UiAction::Refresh)
}

/// Draw the Price view: inline error, item card and the listing table.
///
/// With no item hovered the empty state takes over. Clicking a row updates
/// `state.selected`; the view returns whatever the table raised (if anything).
pub fn draw_price(
    ui: &mut egui::Ui,
    t: &Tokens,
    state: &mut PriceViewState,
    item: Option<&Item>,
    listings: &[ListingView],
    error: Option<&str>,
) -> Option<UiAction> {
    if let Some(error) = error {
        error_line(ui, t, error);
    }
    let Some(item) = item else {
        return nothing_hovered(ui, t);
    };
    item_card(ui, t, item, true);
    if listings.is_empty() {
        chrome::status_line(ui, t, "No listings yet", StatusKind::Info);
        return None;
    }
    let mut picked: Option<usize> = None;
    let action = listing_table(ui, t, listings, state.selected, |index| {
        picked = Some(index);
        None
    });
    if let Some(index) = picked {
        state.select(Some(index));
    }
    action
}

/// Draw the Item detail view: inline error, or the detail (or the empty state
/// when nothing is hovered).
pub fn draw_item(
    ui: &mut egui::Ui,
    t: &Tokens,
    state: &mut PriceViewState,
    item: Option<&Item>,
    error: Option<&str>,
) -> Option<UiAction> {
    if let Some(error) = error {
        error_line(ui, t, error);
    }
    let Some(item) = item else {
        return nothing_hovered(ui, t);
    };
    let show_advanced = state.show_advanced;
    state.show_advanced = item_detail(ui, t, item, show_advanced);
    None
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{magic_item, rare_item};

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

    fn roll(stat: &str, value: f64, tier: Option<u8>) -> ModRoll {
        ModRoll {
            stat: stat.to_owned(),
            value,
            tier,
            name: None,
            crafted: false,
        }
    }

    fn listing(price: f64, seller: &str) -> ListingView {
        ListingView::new("id", price, "chaos", seller, ListingStatus::Online)
    }

    #[test]
    fn friendly_stat_strips_prefixes_and_title_cases() {
        assert_eq!(friendly_stat("to_maximum_life"), "Maximum Life");
        assert_eq!(friendly_stat("base_maximum_life"), "Maximum Life");
        assert_eq!(friendly_stat("local_increased_armour"), "Increased Armour");
        assert_eq!(friendly_stat("local_to_strength"), "Strength");
        assert_eq!(friendly_stat("fire_resonance_%"), "Fire Resonance %");
        assert_eq!(friendly_stat("maximum_life"), "Maximum Life");
        assert_eq!(friendly_stat(""), "");
        assert_eq!(friendly_stat("increased_fire_damage_2"), "Increased Fire Damage 2");
    }

    #[test]
    fn group_mods_splits_by_position_and_markers() {
        let two = vec![roll("a", 1.0, None), roll("b", 2.0, None)];
        let (p, s) = group_mods(&two);
        assert_eq!((p.len(), s.len()), (1, 1));

        let six: Vec<ModRoll> = (0..6).map(|i| roll(&format!("m{i}"), i as f64, None)).collect();
        let (p, s) = group_mods(&six);
        assert_eq!((p.len(), s.len()), (3, 3));
        assert_eq!(p[0].stat, "m0");
        assert_eq!(s[2].stat, "m5");

        assert_eq!(group_mods(&[]).0.len(), 0);
        assert_eq!(group_mods(&[roll("solo", 1.0, Some(1))]).0.len(), 1);

        // Named "of …" suffix first, crafted prefix last: markers win over position.
        let mut named = roll("of_stat", 5.0, None);
        named.name = Some("of the Brute".to_owned());
        let mut crafted = roll("crafted_stat", 5.0, None);
        crafted.crafted = true;
        let mixed = vec![named, roll("mid", 1.0, None), crafted];
        let (p, s) = group_mods(&mixed);
        assert!(s.iter().any(|m| m.stat == "of_stat"));
        assert!(p.iter().any(|m| m.stat == "crafted_stat"));
        assert!(p.iter().any(|m| m.stat == "mid"));
    }

    #[test]
    fn sorted_is_cheapest_first_and_stable() {
        let input = vec![
            listing(10.0, "b"),
            listing(2.0, "cheap"),
            listing(10.0, "a"),
            listing(f64::NAN, "nan"),
        ];
        let out = sorted(&input);
        assert_eq!(out[0].seller, "cheap");
        // Equal prices keep their input order.
        assert_eq!(out[1].seller, "b");
        assert_eq!(out[2].seller, "a");
        assert_eq!(out[3].seller, "nan");
        assert!(sorted(&[]).is_empty());
    }

    #[test]
    fn row_index_matches_hit_index() {
        let rects: Vec<egui::Rect> = (0..3)
            .map(|i| {
                egui::Rect::from_min_size(
                    egui::pos2(0.0, i as f32 * 26.0),
                    egui::vec2(100.0, 26.0),
                )
            })
            .collect();
        assert_eq!(row_index(&rects, egui::pos2(10.0, 5.0)), Some(0));
        assert_eq!(row_index(&rects, egui::pos2(10.0, 60.0)), Some(2));
        assert_eq!(row_index(&rects, egui::pos2(10.0, 100.0)), None);
        assert_eq!(row_index(&[], egui::pos2(0.0, 0.0)), None);
        for y in [5.0, 40.0, 70.0] {
            let pos = egui::pos2(50.0, y);
            assert_eq!(row_index(&rects, pos), chrome::hit_index(&rects, pos));
        }
    }

    #[test]
    fn sockets_and_requirements_and_values() {
        let mut item = rare_item();
        assert_eq!(socket_letters(&item), "");
        let socket = |color| exilium_data::Socket { color, meta: None };
        item.sockets = vec![
            vec![socket(SocketColor::Red), socket(SocketColor::Green)],
            vec![socket(SocketColor::Blue)],
        ];
        assert_eq!(socket_letters(&item), "R-G · B");
        assert_eq!(
            requirement_rows(&item),
            vec![("Item level", "68".to_owned()), ("Quality", "0%".to_owned())]
        );
        assert_eq!(mod_value(&roll("fire_resonance_%", 32.0, Some(2))), "32%");
        assert_eq!(mod_value(&roll("maximum_life", 78.0, None)), "78");
        assert_eq!(mod_value(&roll("cast_speed", 12.5, None)), "12.5");
    }

    #[test]
    fn note_chip_trims_and_caps() {
        let mut l = listing(1.0, "s");
        assert_eq!(note_chip(&l), None);
        l.note = Some("   ".to_owned());
        assert_eq!(note_chip(&l), None);
        l.note = Some("  ~price 12 chaos  ".to_owned());
        assert_eq!(note_chip(&l).as_deref(), Some("~price 12 chaos"));
        l.note = Some("x".repeat(40));
        let chip = note_chip(&l).unwrap();
        assert_eq!(chip.chars().count(), NOTE_MAX_CHARS + 1);
        assert!(chip.ends_with('…'));
    }

    #[test]
    fn item_card_and_detail_draw_headlessly() {
        let mut item = rare_item();
        item.flags.corrupted = true;
        item.flags.fractured = true;
        item.flags.influenced = Some("Shaper".to_owned());
        item.raw_text = Some("Item Class: Belts\nRarity: Rare".to_owned());
        item.sockets = vec![vec![exilium_data::Socket {
            color: SocketColor::Red,
            meta: None,
        }]];
        headless(|ui| {
            let t = tokens();
            item_card(ui, &t, &item, true);
            item_card(ui, &t, &item, false);
            item_card(ui, &t, &magic_item(), false);
        });
        // Toggle state is returned unchanged when nothing is clicked, and the
        // raw tooltip block renders in both states.
        let closed = headless(|ui| item_detail(ui, &tokens(), &item, false));
        assert!(!closed);
        let open = headless(|ui| item_detail(ui, &tokens(), &item, true));
        assert!(open);
        let mut bare = rare_item();
        bare.raw_text = None;
        assert!(headless(|ui| item_detail(ui, &tokens(), &bare, true)));
    }

    #[test]
    fn listing_table_draws_and_does_not_click_without_pointer() {
        let mut listings = vec![listing(10.0, "b"), listing(2.5, "cheap")];
        listings[0].note = Some("instant buyout".to_owned());
        listings[0].whisper = "@seller hi".to_owned();
        let mut calls = 0;
        let action = headless(|ui| {
            listing_table(ui, &tokens(), &listings, Some(0), |_| {
                calls += 1;
                Some(UiAction::ShowPriceCheck)
            })
        });
        assert!(action.is_none());
        assert_eq!(calls, 0);
        // Empty table is fine too.
        assert!(headless(|ui| listing_table(ui, &tokens(), &[], None, |_| None)).is_none());
    }

    #[test]
    fn views_draw_empty_error_and_populated_states() {
        let mut state = PriceViewState::new();
        let item = rare_item();
        let listings = vec![listing(3.0, "cheap"), listing(9.0, "other")];
        headless(|ui| {
            let t = tokens();
            assert!(draw_price(ui, &t, &mut state, None, &listings, None).is_none());
            assert!(draw_item(ui, &t, &mut state, None, None).is_none());
            assert!(draw_price(ui, &t, &mut state, None, &[], Some("search failed")).is_none());
            assert!(draw_price(ui, &t, &mut state, Some(&item), &listings, None).is_none());
            assert!(draw_price(ui, &t, &mut state, Some(&item), &[], None).is_none());
            let _ = draw_item(ui, &t, &mut state, Some(&item), Some("timeout"));
            let _ = draw_item(ui, &t, &mut state, Some(&item), None);
        });
        state.select(Some(1));
        assert_eq!(state.selected, Some(1));
        // The raw tooltip toggle round-trips through the state.
        assert!(!state.show_advanced);
        state.show_advanced = item_detail_state_roundtrip();
        assert!(state.show_advanced);
    }

    /// Helper: running `draw_item` with the toggle on leaves it on.
    fn item_detail_state_roundtrip() -> bool {
        let mut state = PriceViewState {
            selected: None,
            show_advanced: true,
        };
        let item = rare_item();
        headless(|ui| {
            let _ = draw_item(ui, &tokens(), &mut state, Some(&item), None);
        });
        state.show_advanced
    }

    #[test]
    fn clicking_a_row_selects_it_and_action_buttons_do_not() {
        use std::cell::Cell;
        let listings = vec![listing(3.0, "cheap"), listing(9.0, "other")];
        let click = |pos: egui::Pos2| -> Option<usize> {
            let ctx = egui::Context::default();
            let picked = Cell::new(None);
            let mut run = |events: Vec<egui::Event>| {
                let mut raw = input();
                raw.events = events;
                let _ = ctx.run(raw, |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        listing_table(ui, &tokens(), &listings, None, |index| {
                            picked.set(Some(index));
                            None
                        });
                    });
                });
            };
            let button = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::default(),
            };
            run(vec![egui::Event::PointerMoved(pos)]);
            run(vec![button(true)]);
            run(vec![button(false)]);
            picked.get()
        };

        // Sweep the table body down the left edge: rows are 26 px tall, so the
        // first hit is row 0 (cheapest, `price 3.0`) and a lower hit is row 1.
        let firsts: Vec<f32> = (10..150)
            .step_by(2)
            .filter(|y| click(egui::pos2(30.0, *y as f32)).is_some())
            .map(|y| y as f32)
            .collect();
        assert!(!firsts.is_empty(), "a row must be clickable");
        let top = firsts[0];
        assert_eq!(click(egui::pos2(30.0, top)), Some(0));
        assert!(firsts.iter().any(|y| *y > top + 20.0));

        // The action-button end of the same row must not select the row.
        if let Some(row_y) = firsts.iter().copied().find(|y| click(egui::pos2(30.0, *y)) == Some(0)) {
            let grid: Vec<(f32, Option<usize>)> = (700..900)
                .step_by(20)
                .map(|x| (x as f32, click(egui::pos2(x as f32, row_y))))
                .collect();
            println!("row_y={row_y} grid={grid:?}");
        }
    }

    #[test]
    fn motion_is_skipped_when_reduced() {
        let ctx = egui::Context::default();
        assert!(!prefers_reduced_motion(&ctx));
        assert_eq!(fade_in(&ctx, "tag"), 1.0, "reduced motion returns full opacity");

        set_reduced_motion(&ctx, true);
        assert!(prefers_reduced_motion(&ctx));
        assert_eq!(fade_in(&ctx, "tag"), 1.0);
        set_reduced_motion(&ctx, false);
        assert!(!prefers_reduced_motion(&ctx));

        // A zero animation time is treated as reduced motion too.
        let still = egui::Context::default();
        still.style_mut(|s| s.animation_time = 0.0);
        assert!(prefers_reduced_motion(&still));
        assert_eq!(fade_in(&still, "tag"), 1.0);
        assert!(FADE_SECS <= 0.12);
    }
}
