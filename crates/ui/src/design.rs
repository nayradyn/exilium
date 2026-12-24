//! Design tokens for the Exilium overlay UI.
//!
//! One module owns the visual language: a quiet, editorial, developer-tool
//! palette (dark by default, light mirror with the same shape), a compact
//! spacing scale, a four-step type scale, and the two corner radii. Chrome
//! should read from [`Tokens`] instead of hard-coding colours or sizes.
//!
//! ```
//! use exilium_ui::design::{self, Tokens};
//!
//! let t = Tokens::dark();
//! let ctx = egui::Context::default();
//! design::apply(&ctx, &t, true);
//! let label = design::caps("price check");
//! let price = design::price_text(&t, 12.5, "divine");
//! ```

use egui::style::WidgetVisuals;
use egui::{Color32, CornerRadius, FontId, RichText, Shadow, Stroke, TextStyle, Theme, Visuals};

/// Opacity (0-255) applied to the accent when used as a selection wash.
const ACCENT_WASH_ALPHA: u8 = 56;

/// Width of hairlines (borders, dividers, selection outlines), in points.
const HAIRLINE: f32 = 1.0;

/// Design tokens: palette, radii, spacing scale and type scale.
///
/// [`Tokens::dark`] is the default look; [`Tokens::light`] mirrors every field
/// with light-mode colours so callers never branch on the theme.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tokens {
    /// Base canvas behind panels (`#0F1218` in dark mode).
    pub surface: Color32,
    /// Raised panel / window fill (`#161A23` in dark mode).
    pub panel: Color32,
    /// Secondary fill: controls at rest, alternate rows (`#141922` in dark mode).
    pub panel_alt: Color32,
    /// Hairline borders, dividers and hover fills (`#242A35` in dark mode).
    pub line: Color32,
    /// Primary text (`#DFE4EE` in dark mode).
    pub text: Color32,
    /// Secondary text, labels, captions (`#8A93A4` in dark mode).
    pub muted: Color32,
    /// PoE gold accent for prices and the primary action (`#E3A94F` in dark mode).
    pub accent: Color32,
    /// Positive / profit / "sold" signal (`#7BD88F` in dark mode).
    pub success: Color32,
    /// Negative / loss / error signal (`#E06C75` in dark mode).
    pub danger: Color32,
    /// Informational / link signal (`#6EA8FE` in dark mode).
    pub info: Color32,
    /// Corner radius of windows and panels, in points (`6.0`).
    pub radius_panel: f32,
    /// Corner radius of buttons and inputs, in points (`4.0`).
    pub radius_control: f32,
    /// Extra-small spacing step (`4.0`).
    pub space_xs: f32,
    /// Small spacing step (`6.0`).
    pub space_sm: f32,
    /// Medium spacing step (`8.0`); also the column gap.
    pub space_md: f32,
    /// Large spacing step (`12.0`).
    pub space_lg: f32,
    /// Extra-large spacing step (`16.0`).
    pub space_xl: f32,
    /// Size of uppercase section labels (`11.0`).
    pub text_caps: f32,
    /// Size of body copy (`12.5`).
    pub text_body: f32,
    /// Size of emphasised values, including prices (`14.0`).
    pub text_strong: f32,
    /// Size of window and section titles (`18.0`).
    pub text_title: f32,
}

impl Tokens {
    /// Dark palette: the default overlay look.
    pub fn dark() -> Self {
        Self {
            surface: Color32::from_rgb(0x10, 0x11, 0x13),
            panel: Color32::from_rgb(0x13, 0x14, 0x17),
            panel_alt: Color32::from_rgb(0x17, 0x19, 0x1C),
            line: Color32::from_rgb(0x26, 0x28, 0x2C),
            text: Color32::from_rgb(0xE9, 0xE6, 0xDF),
            muted: Color32::from_rgb(0x8B, 0x88, 0x80),
            accent: Color32::from_rgb(0xC9, 0xA3, 0x5A),
            success: Color32::from_rgb(0x6F, 0xA3, 0x6B),
            danger: Color32::from_rgb(0xC9, 0x55, 0x3D),
            info: Color32::from_rgb(0x8B, 0x88, 0x80),
            radius_panel: 6.0,
            radius_control: 4.0,
            space_xs: 4.0,
            space_sm: 6.0,
            space_md: 8.0,
            space_lg: 12.0,
            space_xl: 16.0,
            text_caps: 11.0,
            text_body: 12.5,
            text_strong: 14.0,
            text_title: 18.0,
        }
    }

    /// Light palette: same scale, mirrored for a light background.
    pub fn light() -> Self {
        Self {
            surface: Color32::from_rgb(0xF7, 0xF5, 0xF0),
            panel: Color32::from_rgb(0xFB, 0xFA, 0xF7),
            panel_alt: Color32::from_rgb(0xEF, 0xEC, 0xE5),
            line: Color32::from_rgb(0xE2, 0xDF, 0xD8),
            text: Color32::from_rgb(0x14, 0x16, 0x1A),
            muted: Color32::from_rgb(0x6E, 0x6B, 0x64),
            accent: Color32::from_rgb(0xB4, 0x76, 0x1A),
            success: Color32::from_rgb(0x2E, 0x9E, 0x4F),
            danger: Color32::from_rgb(0xC4, 0x3B, 0x45),
            info: Color32::from_rgb(0x2F, 0x6F, 0xD0),
            radius_panel: 6.0,
            radius_control: 4.0,
            space_xs: 4.0,
            space_sm: 6.0,
            space_md: 8.0,
            space_lg: 12.0,
            space_xl: 16.0,
            text_caps: 11.0,
            text_body: 12.5,
            text_strong: 14.0,
            text_title: 18.0,
        }
    }
}

impl Default for Tokens {
    /// Dark tokens.
    fn default() -> Self {
        Self::dark()
    }
}

/// Semantic role of a label; selects one step of the token type scale.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextRole {
    /// Secondary body copy: [`Tokens::text_body`] in [`Tokens::muted`].
    Muted,
    /// Uppercase section label (letter spacing is not available in egui, so
    /// only the case is applied): [`Tokens::text_caps`] in [`Tokens::muted`].
    Caps,
    /// Emphasised value: [`Tokens::text_strong`] in [`Tokens::text`].
    Strong,
    /// Window or section heading: [`Tokens::text_title`] in [`Tokens::text`].
    Title,
}

/// Apply the token palette and spacing to an egui context.
///
/// Sets the context theme to `dark` (or light), writes a full [`Visuals`]
/// derived from `t` for that theme, and installs the spacing rhythm:
/// `item_spacing = (space_md, space_sm)`, `button_padding = (space_md, space_xs)`
/// and `interact_size = (20, 18)`. Also seeds egui's named text styles from the
/// token type scale (`Body`/`Button`/`Monospace` = `text_body`,
/// `Small` = `text_caps`, `Heading` = `text_title`).
///
/// Cheap enough to call on theme change; not meant to run every frame.
pub fn apply(ctx: &egui::Context, t: &Tokens, dark: bool) {
    let theme = if dark { Theme::Dark } else { Theme::Light };
    ctx.set_theme(theme);
    ctx.set_visuals_of(theme, visuals(t, dark));
    ctx.style_mut_of(theme, |style| {
        style.spacing.item_spacing = egui::vec2(t.space_md, t.space_sm);
        style.spacing.button_padding = egui::vec2(t.space_md, t.space_xs);
        style.spacing.interact_size = egui::vec2(20.0, 18.0);

        style
            .text_styles
            .insert(TextStyle::Body, FontId::proportional(t.text_body));
        style
            .text_styles
            .insert(TextStyle::Button, FontId::proportional(t.text_body));
        style
            .text_styles
            .insert(TextStyle::Small, FontId::proportional(t.text_caps));
        style
            .text_styles
            .insert(TextStyle::Heading, FontId::proportional(t.text_title));
        style
            .text_styles
            .insert(TextStyle::Monospace, FontId::monospace(t.text_body));
    });
}

/// Style `text` for `role` using the colours and sizes in `t`.
///
/// Prefer this over the bare helpers when the palette is not the dark one.
pub fn role_text(t: &Tokens, role: TextRole, text: impl Into<String>) -> RichText {
    let text = text.into();
    match role {
        TextRole::Muted => RichText::new(text).size(t.text_body).color(t.muted),
        TextRole::Caps => RichText::new(text.to_uppercase())
            .size(t.text_caps)
            .color(t.muted),
        TextRole::Strong => RichText::new(text).size(t.text_strong).color(t.text),
        TextRole::Title => RichText::new(text).size(t.text_title).color(t.text),
    }
}

/// Secondary body copy at [`Tokens::text_body`] in the dark muted colour.
pub fn muted(text: impl Into<String>) -> RichText {
    role_text(&Tokens::dark(), TextRole::Muted, text)
}

/// Uppercase label at [`Tokens::text_caps`] in the dark muted colour.
pub fn caps(text: impl Into<String>) -> RichText {
    role_text(&Tokens::dark(), TextRole::Caps, text)
}

/// Emphasised value at [`Tokens::text_strong`] in the dark text colour.
pub fn strong(text: impl Into<String>) -> RichText {
    role_text(&Tokens::dark(), TextRole::Strong, text)
}

/// Heading at [`Tokens::text_title`] in the dark text colour.
pub fn title(text: impl Into<String>) -> RichText {
    role_text(&Tokens::dark(), TextRole::Title, text)
}

/// Format `value` with `currency` for display in a price column.
///
/// Precision steps with magnitude (`>= 1000` whole, `>= 1` one decimal,
/// otherwise two), integer parts are grouped with commas, and non-finite
/// values render as `n/a`. An empty `currency` omits the suffix.
pub fn format_price(value: f64, currency: &str) -> String {
    if !value.is_finite() {
        return "n/a".to_owned();
    }

    let abs = value.abs();
    let decimals = if abs >= 1000.0 {
        0
    } else if abs >= 1.0 {
        1
    } else {
        2
    };
    let number = group_thousands(&format!("{value:.decimals$}"));

    if currency.is_empty() {
        number
    } else {
        format!("{number} {currency}")
    }
}

/// Tabular monospace price label at [`Tokens::text_strong`] in the accent colour.
///
/// Alignment (right alignment for price columns) is the caller's job.
pub fn price_text(t: &Tokens, value: f64, currency: &str) -> RichText {
    RichText::new(format_price(value, currency))
        .font(FontId::monospace(t.text_strong))
        .color(t.accent)
}

/// Build the egui visuals for one theme from `t`.
fn visuals(t: &Tokens, dark: bool) -> Visuals {
    let mut v = if dark {
        Visuals::dark()
    } else {
        Visuals::light()
    };
    v.dark_mode = dark;

    v.window_fill = t.panel;
    v.panel_fill = t.panel;
    v.extreme_bg_color = t.surface;
    v.text_edit_bg_color = Some(t.surface);
    v.faint_bg_color = t.panel_alt;
    v.code_bg_color = t.surface;
    v.override_text_color = Some(t.text);
    v.weak_text_color = Some(t.muted);
    v.hyperlink_color = t.info;
    v.warn_fg_color = t.accent;
    v.error_fg_color = t.danger;
    v.window_stroke = Stroke::new(HAIRLINE, t.line);
    v.window_corner_radius = CornerRadius::same(px(t.radius_panel));
    v.menu_corner_radius = CornerRadius::same(px(t.radius_control));
    v.window_shadow = Shadow {
        offset: [0, 4],
        blur: 16,
        spread: 0,
        color: Color32::from_black_alpha(if dark { 120 } else { 32 }),
    };
    v.selection.bg_fill = accent_wash(t);
    v.selection.stroke = Stroke::new(HAIRLINE, t.accent);

    let control = CornerRadius::same(px(t.radius_control));
    let line = Stroke::new(HAIRLINE, t.line);
    let text = Stroke::new(HAIRLINE, t.text);
    let accent = Stroke::new(HAIRLINE, t.accent);

    v.widgets.noninteractive = WidgetVisuals {
        bg_fill: t.panel,
        weak_bg_fill: t.panel,
        bg_stroke: line,
        corner_radius: control,
        fg_stroke: text,
        expansion: 0.0,
    };
    v.widgets.inactive = WidgetVisuals {
        bg_fill: t.panel_alt,
        weak_bg_fill: t.panel_alt,
        bg_stroke: line,
        corner_radius: control,
        fg_stroke: text,
        expansion: 0.0,
    };
    v.widgets.hovered = WidgetVisuals {
        bg_fill: t.line,
        weak_bg_fill: t.line,
        bg_stroke: line,
        corner_radius: control,
        fg_stroke: text,
        expansion: 0.0,
    };
    v.widgets.active = WidgetVisuals {
        bg_fill: t.line,
        weak_bg_fill: t.line,
        bg_stroke: accent,
        corner_radius: control,
        fg_stroke: accent,
        expansion: 0.0,
    };
    v.widgets.open = v.widgets.active;

    v
}

/// The accent at low opacity, used for text selection and row highlight washes.
fn accent_wash(t: &Tokens) -> Color32 {
    let c = t.accent;
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), ACCENT_WASH_ALPHA)
}

/// Round a point radius to the integer pixels [`CornerRadius`] stores.
fn px(radius: f32) -> u8 {
    radius.round().clamp(0.0, 255.0) as u8
}

/// Insert comma thousands separators into the integer part of a formatted number.
fn group_thousands(number: &str) -> String {
    let (sign, rest) = match number.strip_prefix('-') {
        Some(rest) => ("-", rest),
        None => ("", number),
    };
    let (int_part, frac_part) = match rest.split_once('.') {
        Some((int_part, frac_part)) => (int_part, Some(frac_part)),
        None => (rest, None),
    };

    let mut out = String::with_capacity(number.len() + number.len() / 3 + 1);
    out.push_str(sign);
    let len = int_part.len();
    for (idx, ch) in int_part.chars().enumerate() {
        if idx > 0 && (len - idx) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    if let Some(frac_part) = frac_part {
        out.push('.');
        out.push_str(frac_part);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::text::{LayoutJob, TextFormat};

    /// Resolve a [`RichText`] into the [`TextFormat`] egui would paint it with.
    fn format_of(rich: RichText) -> TextFormat {
        let style = egui::Style::default();
        let mut job = LayoutJob::default();
        rich.append_to(
            &mut job,
            &style,
            egui::FontSelection::Default,
            egui::Align::LEFT,
        );
        assert_eq!(job.sections.len(), 1, "expected a single text section");
        job.sections[0].format.clone()
    }

    #[test]
    fn dark_palette_matches_the_design_language() {
        let t = Tokens::dark();
        assert_eq!(t.surface, Color32::from_rgb(0x10, 0x11, 0x13));
        assert_eq!(t.panel, Color32::from_rgb(0x13, 0x14, 0x17));
        assert_eq!(t.panel_alt, Color32::from_rgb(0x17, 0x19, 0x1C));
        assert_eq!(t.line, Color32::from_rgb(0x26, 0x28, 0x2C));
        assert_eq!(t.text, Color32::from_rgb(0xE9, 0xE6, 0xDF));
        assert_eq!(t.muted, Color32::from_rgb(0x8B, 0x88, 0x80));
        assert_eq!(t.accent, Color32::from_rgb(0xC9, 0xA3, 0x5A));
        assert_eq!(t.success, Color32::from_rgb(0x6F, 0xA3, 0x6B));
        assert_eq!(t.danger, Color32::from_rgb(0xC9, 0x55, 0x3D));
        assert_eq!(t.info, Color32::from_rgb(0x8B, 0x88, 0x80));
    }

    #[test]
    fn dark_and_light_differ_only_in_colour() {
        let dark = Tokens::dark();
        let light = Tokens::light();
        assert_ne!(dark.surface, light.surface);
        assert_ne!(dark.panel, light.panel);
        assert_ne!(dark.panel_alt, light.panel_alt);
        assert_ne!(dark.line, light.line);
        assert_ne!(dark.text, light.text);
        assert_ne!(dark.muted, light.muted);
        assert_ne!(dark.accent, light.accent);
        assert_ne!(dark.success, light.success);
        assert_ne!(dark.danger, light.danger);
        assert_ne!(dark.info, light.info);

        assert_eq!(dark.radius_panel, light.radius_panel);
        assert_eq!(dark.radius_control, light.radius_control);
        assert_eq!(dark.space_xs, light.space_xs);
        assert_eq!(dark.space_sm, light.space_sm);
        assert_eq!(dark.space_md, light.space_md);
        assert_eq!(dark.space_lg, light.space_lg);
        assert_eq!(dark.space_xl, light.space_xl);
        assert_eq!(dark.text_caps, light.text_caps);
        assert_eq!(dark.text_body, light.text_body);
        assert_eq!(dark.text_strong, light.text_strong);
        assert_eq!(dark.text_title, light.text_title);
    }

    #[test]
    fn default_is_dark() {
        assert_eq!(Tokens::default(), Tokens::dark());
    }

    #[test]
    fn radii_spacing_and_type_scale_match_the_contract() {
        let t = Tokens::dark();
        assert_eq!(t.radius_panel, 6.0);
        assert_eq!(t.radius_control, 4.0);
        assert_eq!(
            (
                t.space_xs, t.space_sm, t.space_md, t.space_lg, t.space_xl
            ),
            (4.0, 6.0, 8.0, 12.0, 16.0)
        );
        assert_eq!(
            (t.text_caps, t.text_body, t.text_strong, t.text_title),
            (11.0, 12.5, 14.0, 18.0)
        );
    }

    #[test]
    fn apply_sets_panel_fill_and_spacing() {
        let ctx = egui::Context::default();
        let t = Tokens::dark();
        apply(&ctx, &t, true);

        let style = ctx.style();
        assert_eq!(style.visuals.panel_fill, t.panel);
        assert_eq!(style.visuals.window_fill, t.panel);
        assert_eq!(style.spacing.item_spacing, egui::vec2(8.0, 6.0));
        assert_eq!(style.spacing.button_padding, egui::vec2(8.0, 4.0));
        assert_eq!(style.spacing.interact_size, egui::vec2(20.0, 18.0));
        assert_eq!(
            style.text_styles.get(&TextStyle::Heading),
            Some(&FontId::proportional(t.text_title))
        );
        assert_eq!(
            style.text_styles.get(&TextStyle::Body),
            Some(&FontId::proportional(t.text_body))
        );
    }

    #[test]
    fn apply_wires_the_visuals_from_the_tokens() {
        let ctx = egui::Context::default();
        let t = Tokens::dark();
        apply(&ctx, &t, true);

        let v = ctx.style().visuals.clone();
        assert_eq!(v.extreme_bg_color, t.surface);
        assert_eq!(v.faint_bg_color, t.panel_alt);
        assert_eq!(v.override_text_color, Some(t.text));
        assert_eq!(v.weak_text_color, Some(t.muted));
        assert_eq!(v.window_stroke, Stroke::new(HAIRLINE, t.line));
        assert_eq!(v.window_corner_radius, CornerRadius::same(6));
        assert_eq!(v.menu_corner_radius, CornerRadius::same(4));

        assert_eq!(v.widgets.inactive.bg_fill, t.panel_alt);
        assert_eq!(v.widgets.hovered.bg_fill, t.line);
        assert_eq!(v.widgets.active.bg_fill, t.line);
        assert_eq!(v.widgets.inactive.corner_radius, CornerRadius::same(4));
        assert_eq!(v.widgets.active.fg_stroke.color, t.accent);

        // Selection is the accent at low opacity, not the opaque accent.
        assert_ne!(v.selection.bg_fill, t.accent);
        assert_eq!(v.selection.bg_fill.a(), ACCENT_WASH_ALPHA);
        assert_eq!(v.selection.stroke, Stroke::new(HAIRLINE, t.accent));

        // Subtle single shadow, no glow spread.
        assert_eq!(v.window_shadow.spread, 0);
        assert_eq!(v.window_shadow.offset, [0, 4]);
        assert_eq!(v.window_shadow.color, Color32::from_black_alpha(120));
    }

    #[test]
    fn apply_light_switches_theme_and_palette() {
        let ctx = egui::Context::default();
        let t = Tokens::light();
        apply(&ctx, &t, false);

        assert_eq!(ctx.theme(), Theme::Light);
        let style = ctx.style();
        assert_eq!(style.visuals.panel_fill, t.panel);
        assert_eq!(style.visuals.extreme_bg_color, t.surface);
        assert_eq!(style.visuals.override_text_color, Some(t.text));
        assert!(!style.visuals.dark_mode);
        assert_eq!(style.spacing.item_spacing, egui::vec2(8.0, 6.0));
    }

    #[test]
    fn helpers_match_the_type_scale() {
        let t = Tokens::dark();

        let f = format_of(muted("quiet"));
        assert_eq!(f.font_id.size, t.text_body);
        assert_eq!(f.color, t.muted);

        let c = caps("price check");
        assert_eq!(c.text(), "PRICE CHECK");
        let f = format_of(c);
        assert_eq!(f.font_id.size, t.text_caps);
        assert_eq!(f.color, t.muted);

        let f = format_of(strong("12.5 divine"));
        assert_eq!(f.font_id.size, t.text_strong);
        assert_eq!(f.color, t.text);

        let f = format_of(title("Exalted Orb"));
        assert_eq!(f.font_id.size, t.text_title);
        assert_eq!(f.color, t.text);
    }

    #[test]
    fn role_text_follows_the_given_palette() {
        let light = Tokens::light();
        let f = format_of(role_text(&light, TextRole::Caps, "settings"));
        assert_eq!(f.font_id.size, light.text_caps);
        assert_eq!(f.color, light.muted);

        let f = format_of(role_text(&light, TextRole::Strong, "42"));
        assert_eq!(f.font_id.size, light.text_strong);
        assert_eq!(f.color, light.text);
    }

    #[test]
    fn price_text_is_monospace_accent() {
        let t = Tokens::dark();
        assert_eq!(price_text(&t, 12.5, "divine").text(), "12.5 divine");

        let f = format_of(price_text(&t, 12.5, "divine"));
        assert_eq!(f.font_id, FontId::monospace(t.text_strong));
        assert_eq!(f.color, t.accent);
    }

    #[test]
    fn format_price_scales_precision_and_groups_thousands() {
        assert_eq!(format_price(12.5, "divine"), "12.5 divine");
        assert_eq!(format_price(0.333, "divine"), "0.33 divine");
        assert_eq!(format_price(7.0, "exalted"), "7.0 exalted");
        assert_eq!(format_price(999.94, "exalted"), "999.9 exalted");
        assert_eq!(format_price(1234.6, "exalted"), "1,235 exalted");
        assert_eq!(format_price(12345.0, ""), "12,345");
        assert_eq!(format_price(-1234.6, "exalted"), "-1,235 exalted");
        assert_eq!(format_price(f64::NAN, "divine"), "n/a");
        assert_eq!(format_price(f64::INFINITY, "divine"), "n/a");
    }
}
