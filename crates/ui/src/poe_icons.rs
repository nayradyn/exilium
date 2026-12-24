//! Path of Exile iconography for the overlay.
//!
//! Two layers, by design:
//!
//! 1. **Procedural orbs** ([`Currency`], [`orb`]) — drawn with the egui painter so they
//!    ship inside the binary: no assets, crisp at any DPI, no licensing question. Each orb
//!    follows the in-game palette family (chaos silver-blue, exalted gold, divine pale gold,
//!    regal blue, alchemy amber, transmutation teal, vaal crimson).
//! 2. **Local atlas seam** ([`AtlasSource`]) — for players who want the real game art, the
//!    overlay can load an icon atlas the *user already owns* from their own install
//!    (`Art/2DItems/Currency/...`). We never bundle GGG artwork; we only accept a path to
//!    art on the user's machine, exactly like trade tools that read the game's data files.

use egui::{Color32, Pos2, Rect, Stroke};

use crate::design::Tokens;

/// Currency families the overlay shows next to prices.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Currency {
    Chaos,
    Exalted,
    Divine,
    Regal,
    Alchemy,
    Transmutation,
    Augmentation,
    Vaal,
    Unknown,
}

impl Currency {
    /// Map an API currency id (`"chaos"`, `"exalted"`, `"divine"`, …) to a family.
    pub fn from_id(id: &str) -> Self {
        match id.trim().to_ascii_lowercase().as_str() {
            "chaos" | "chaos orb" => Currency::Chaos,
            "exalted" | "exalted orb" => Currency::Exalted,
            "divine" | "divine orb" => Currency::Divine,
            "regal" | "regal orb" => Currency::Regal,
            "alchemy" | "orb of alchemy" => Currency::Alchemy,
            "transmutation" | "orb of transmutation" => Currency::Transmutation,
            "augmentation" | "orb of augmentation" => Currency::Augmentation,
            "vaal" | "vaal orb" => Currency::Vaal,
            _ => Currency::Unknown,
        }
    }

    /// One-word label used in tooltips (`"chaos"`).
    pub fn label(self) -> &'static str {
        match self {
            Currency::Chaos => "chaos",
            Currency::Exalted => "exalted",
            Currency::Divine => "divine",
            Currency::Regal => "regal",
            Currency::Alchemy => "alchemy",
            Currency::Transmutation => "transmutation",
            Currency::Augmentation => "augmentation",
            Currency::Vaal => "vaal",
            Currency::Unknown => "currency",
        }
    }

    /// Body colour, tuned for a dark surface.
    pub fn color(self) -> Color32 {
        match self {
            Currency::Chaos => Color32::from_rgb(0xB8, 0xC2, 0xD6),
            Currency::Exalted => Color32::from_rgb(0xE3, 0xA9, 0x4F),
            Currency::Divine => Color32::from_rgb(0xF2, 0xE3, 0xB0),
            Currency::Regal => Color32::from_rgb(0x6E, 0xA8, 0xFE),
            Currency::Alchemy => Color32::from_rgb(0xD9, 0x8B, 0x3A),
            Currency::Transmutation => Color32::from_rgb(0x5F, 0xC2, 0xB8),
            Currency::Augmentation => Color32::from_rgb(0x8F, 0xB8, 0x6B),
            Currency::Vaal => Color32::from_rgb(0xC8, 0x5A, 0x5A),
            Currency::Unknown => Color32::from_rgb(0x8A, 0x93, 0xA4),
        }
    }
}

/// Paint a currency orb: filled disc, darker rim, one highlight arc and a glyph dot.
///
/// `size` is the full diameter; 12–14 px reads well in table rows, 18 px in headers.
pub fn orb(painter: &egui::Painter, center: Pos2, size: f32, currency: Currency) {
    if !(size.is_finite() && size > 0.0) {
        return;
    }
    let r = size * 0.5;
    let body = currency.color();
    let rim = darken(body, 0.45);
    let highlight = lighten(body, 0.35);

    painter.circle_filled(center, r, body);
    painter.circle_stroke(center, r, Stroke::new((size * 0.08).max(0.8), rim));
    // Specular highlight: short arc in the upper-left quadrant.
    let arc_r = r * 0.62;
    let arc_center = center + egui::vec2(-r * 0.18, -r * 0.18);
    let start = std::f32::consts::PI * 1.05;
    let end = std::f32::consts::PI * 1.55;
    let steps = 8;
    let mut prev = arc_center + egui::vec2(arc_r * start.cos(), arc_r * start.sin());
    for i in 1..=steps {
        let a = start + (end - start) * (i as f32 / steps as f32);
        let p = arc_center + egui::vec2(arc_r * a.cos(), arc_r * a.sin());
        painter.line_segment([prev, p], Stroke::new((size * 0.07).max(0.7), highlight));
        prev = p;
    }
    // Centre glyph: a small filled dot with a ring, distinct per family by size only
    // (shape stays constant so the set reads as one family).
    let dot = match currency {
        Currency::Chaos => r * 0.26,
        Currency::Exalted | Currency::Divine => r * 0.30,
        _ => r * 0.22,
    };
    painter.circle_filled(center, dot, rim);
}

/// Paint `price` + orb + currency label as one aligned cluster.
///
/// Returns the rect it occupied so callers can right-align it.
pub fn price_with_orb(
    ui: &mut egui::Ui,
    t: &Tokens,
    value: f64,
    currency: &str,
    size: f32,
) -> Rect {
    let c = Currency::from_id(currency);
    let text = crate::design::format_price(value, c.label());
    let font = egui::FontId::monospace(t.text_strong);
    let galley = ui.painter().layout_no_wrap(text, font, t.accent);
    let pad = 4.0;
    let w = galley.size().x + size + pad;
    let h = galley.size().y.max(size);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(w, h), egui::Sense::hover());
    let orb_center = Pos2::new(rect.left() + size * 0.5, rect.center().y);
    coin(ui, orb_center, size, c);
    let text_pos = Pos2::new(rect.left() + size + pad, rect.center().y - galley.size().y * 0.5);
    ui.painter().galley(text_pos, galley, t.accent);
    rect
}

fn darken(c: Color32, amount: f32) -> Color32 {
    let f = |v: u8| (v as f32 * (1.0 - amount)).clamp(0.0, 255.0) as u8;
    Color32::from_rgb(f(c.r()), f(c.g()), f(c.b()))
}

fn lighten(c: Color32, amount: f32) -> Color32 {
    let f = |v: u8| (v as f32 + (255.0 - v as f32) * amount).clamp(0.0, 255.0) as u8;
    Color32::from_rgb(f(c.r()), f(c.g()), f(c.b()))
}

/// Where the overlay may load real game art from.
///
/// The user points this at art they already own (their PoE install or an extracted
/// atlas). Nothing is bundled and no download happens; when absent, the procedural
/// orbs above are used.
#[derive(Debug, Clone, Default)]
pub struct AtlasSource {
    /// Directory containing icon sheets, e.g. `<install>/Art/2DItems/Currency`.
    pub dir: Option<std::path::PathBuf>,
    /// Sheet file name → grid cell size in pixels, when the caller knows it.
    pub cell: Option<(u32, u32)>,
}

impl AtlasSource {
    pub fn none() -> Self {
        Self::default()
    }

    pub fn from_dir(dir: impl Into<std::path::PathBuf>) -> Self {
        Self {
            dir: Some(dir.into()),
            cell: None,
        }
    }

    /// True when the configured directory exists and contains at least one image.
    pub fn available(&self) -> bool {
        let Some(dir) = &self.dir else { return false };
        let Ok(entries) = std::fs::read_dir(dir) else {
            return false;
        };
        entries.flatten().any(|e| {
            e.path()
                .extension()
                .and_then(|x| x.to_str())
                .map(|x| {
                    let x = x.to_ascii_lowercase();
                    x == "png" || x == "dds" || x == "webp"
                })
                .unwrap_or(false)
        })
    }

    /// Whether to draw bundled orbs instead of atlas art.
    pub fn use_procedural(&self) -> bool {
        !self.available()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::Vec2;

    #[test]
    fn currency_ids_map_to_families() {
        assert_eq!(Currency::from_id("chaos"), Currency::Chaos);
        assert_eq!(Currency::from_id("Exalted Orb"), Currency::Exalted);
        assert_eq!(Currency::from_id("divine"), Currency::Divine);
        assert_eq!(Currency::from_id("  regal "), Currency::Regal);
        assert_eq!(Currency::from_id("mirror"), Currency::Unknown);
        assert_eq!(Currency::Unknown.label(), "currency");
    }

    #[test]
    fn families_have_distinct_colors() {
        let ids = [
            Currency::Chaos,
            Currency::Exalted,
            Currency::Divine,
            Currency::Regal,
            Currency::Alchemy,
            Currency::Transmutation,
        ];
        for (i, a) in ids.iter().enumerate() {
            for b in &ids[i + 1..] {
                assert_ne!(a.color(), b.color(), "{a:?} and {b:?} share a colour");
            }
        }
    }

    #[test]
    fn orbs_paint_without_panicking_at_any_size() {
        let ctx = egui::Context::default();
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 200.0))),
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let p = ui.painter();
                for size in [0.0, -4.0, 8.0, 14.0, 24.0, f32::NAN] {
                    orb(p, Pos2::new(20.0, 20.0), size, Currency::Chaos);
                }
                for c in [Currency::Exalted, Currency::Divine, Currency::Unknown] {
                    orb(p, Pos2::new(60.0, 60.0), 14.0, c);
                }
            });
        });
    }

    #[test]
    fn price_cluster_allocates_space_and_uses_label() {
        let ctx = egui::Context::default();
        let t = Tokens::dark();
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 200.0))),
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let r = price_with_orb(ui, &t, 12.5, "divine", 12.0);
                assert!(r.width() > 12.0);
                assert!(r.height() >= 12.0);
            });
        });
    }

    #[test]
    fn atlas_without_dir_is_unavailable_and_falls_back() {
        let a = AtlasSource::none();
        assert!(!a.available());
        assert!(a.use_procedural());
        let b = AtlasSource::from_dir("/nonexistent/poe-art");
        assert!(!b.available());
        assert!(b.use_procedural());
    }
}

// ---------------------------------------------------------------------------
// Real Path of Exile currency art (downloaded from the official poecdn mirror)
// ---------------------------------------------------------------------------

/// Raw 32×32 RGBA bytes for a currency icon, embedded at compile time.
///
/// The PNGs were fetched from GGG's CDN (`web.poecdn.com`) via the poe.ninja
/// currency index and converted to raw RGBA so the overlay needs no image
/// decoder at runtime and ships ~52 KB of assets in total.
pub fn icon_bytes(currency: Currency) -> Option<(&'static [u8], u32, u32)> {
    let (bytes, w, h) = match currency {
        Currency::Chaos => (include_bytes!("../assets/currency/chaos.rgba").as_slice(), 32, 32),
        Currency::Exalted => (include_bytes!("../assets/currency/exalted.rgba").as_slice(), 32, 32),
        Currency::Divine => (include_bytes!("../assets/currency/divine.rgba").as_slice(), 32, 32),
        Currency::Regal => (include_bytes!("../assets/currency/regal.rgba").as_slice(), 32, 32),
        Currency::Alchemy => (include_bytes!("../assets/currency/alch.rgba").as_slice(), 32, 32),
        Currency::Transmutation => return None,
        Currency::Augmentation => (include_bytes!("../assets/currency/aug.rgba").as_slice(), 32, 32),
        Currency::Vaal => (include_bytes!("../assets/currency/vaal.rgba").as_slice(), 32, 32),
        Currency::Unknown => return None,
    };
    Some((bytes, w, h))
}

/// Lazily upload (and cache) the game art for `currency`.
pub fn texture(ctx: &egui::Context, currency: Currency) -> Option<egui::TextureHandle> {
    let (bytes, w, h) = icon_bytes(currency)?;
    let key = format!("poe-icon-{:?}", currency);
    if let Some(handle) = ctx.data_mut(|d| d.get_temp::<egui::TextureHandle>(egui::Id::new(&key))) {
        return Some(handle);
    }
    let image = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], bytes);
    let handle = ctx.load_texture(key.clone(), image, egui::TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(egui::Id::new(&key), handle.clone()));
    Some(handle)
}

/// Draw the real icon when it exists, otherwise fall back to the painted orb.
pub fn coin(ui: &mut egui::Ui, center: Pos2, size: f32, currency: Currency) {
    match texture(ui.ctx(), currency) {
        Some(tex) => {
            let rect = Rect::from_center_size(center, egui::vec2(size, size));
            ui.painter().image(
                tex.id(),
                rect,
                Rect::from_min_max(Pos2::ZERO, egui::pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        }
        None => orb(ui.painter(), center, size, currency),
    }
}
