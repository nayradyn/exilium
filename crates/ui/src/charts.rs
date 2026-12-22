//! Tiny egui-painter charts (no extra charting crate): the simulator's outcome
//! distribution bars and helpers that are pure enough to unit-test.

use crate::facade::BucketView;

/// Heights normalized to the largest bucket, in `[0, 1]`. An all-zero (or
/// empty) distribution yields all zeros.
pub fn normalized_heights(buckets: &[BucketView]) -> Vec<f32> {
    let max = buckets.iter().map(|b| b.count).max().unwrap_or(0);
    if max == 0 {
        return vec![0.0; buckets.len()];
    }
    buckets
        .iter()
        .map(|b| b.count as f32 / max as f32)
        .collect()
}

/// Draw the simulator distribution as a horizontal row of bars.
pub fn distribution_chart(ui: &mut egui::Ui, buckets: &[BucketView]) {
    if buckets.is_empty() {
        ui.label(egui::RichText::new("no distribution data").small().weak());
        return;
    }
    let heights = normalized_heights(buckets);
    let width = ui.available_width().clamp(180.0, 560.0);
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 104.0), egui::Sense::hover());

    let text_color = ui.visuals().text_color();
    let weak_color = ui.visuals().weak_text_color();
    let background = ui.visuals().extreme_bg_color;
    let bar_color = ui.visuals().selection.bg_fill;

    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 4.0, background);

    let label_h = 16.0;
    let chart_bottom = rect.bottom() - label_h;
    let bar_area_top = rect.top() + 12.0;
    let n = buckets.len() as f32;
    let gap = 4.0;
    let bar_w = ((rect.width() - gap * (n + 1.0)) / n).max(1.0);
    let usable_h = (chart_bottom - bar_area_top).max(1.0);

    for (i, (bucket, height)) in buckets.iter().zip(heights.iter()).enumerate() {
        let x = rect.left() + gap + i as f32 * (bar_w + gap);
        let bar_h = (usable_h * height).max(if bucket.count > 0 { 2.0 } else { 0.0 });
        let bar_rect = egui::Rect::from_min_max(
            egui::pos2(x, chart_bottom - bar_h),
            egui::pos2(x + bar_w, chart_bottom),
        );
        if bucket.count > 0 {
            painter.rect_filled(bar_rect, 2.0, bar_color);
            painter.text(
                egui::pos2(x + bar_w / 2.0, bar_rect.top() - 1.0),
                egui::Align2::CENTER_BOTTOM,
                bucket.count.to_string(),
                egui::FontId::proportional(9.0),
                weak_color,
            );
        }
        painter.text(
            egui::pos2(x + bar_w / 2.0, rect.bottom() - 1.0),
            egui::Align2::CENTER_BOTTOM,
            &bucket.label,
            egui::FontId::proportional(9.0),
            text_color,
        );
    }

    response.on_hover_ui(|ui| {
        ui.label("Outcome distribution");
        for bucket in buckets {
            ui.label(format!("{}: {}", bucket.label, bucket.count));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bucket(label: &str, count: u32) -> BucketView {
        BucketView {
            label: label.to_owned(),
            count,
        }
    }

    #[test]
    fn normalized_heights_scales_to_max() {
        let buckets = vec![bucket("a", 10), bucket("b", 5), bucket("c", 0), bucket("d", 20)];
        let heights = normalized_heights(&buckets);
        assert_eq!(heights, vec![0.5, 0.25, 0.0, 1.0]);
    }

    #[test]
    fn normalized_heights_handles_empty_and_zero() {
        assert_eq!(normalized_heights(&[]), Vec::<f32>::new());
        let zeros = vec![bucket("a", 0), bucket("b", 0)];
        assert_eq!(normalized_heights(&zeros), vec![0.0, 0.0]);
    }

    #[test]
    fn chart_draws_headlessly_for_empty_and_populated_buckets() {
        let ctx = egui::Context::default();
        let input = || egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(800.0, 600.0),
            )),
            ..Default::default()
        };
        let _ = ctx.run(input(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                distribution_chart(ui, &[]);
                distribution_chart(
                    ui,
                    &[bucket("≤10", 4), bucket("11–20", 8), bucket(">20", 0)],
                );
            });
        });
    }
}
