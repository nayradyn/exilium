//! Crafting workspace view (spec §3 "Craft").
//!
//! One flat column, no nested boxes: a caps header line, the requirement editor as dense
//! rows, a two-number odds readout, then the emulator log and the simulator strip. All
//! numbers that are unknown render as an em dash with the honest note — never fake precision.

use egui::RichText;

use crate::chrome::{self, StatusKind};
use crate::crafting::CraftingTab;
use crate::design::{self, Tokens};
use crate::facade::{BucketView, ReqGroupView, ReqKind};
use crate::icons::{self, Icon};
use crate::poe_icons;

// ---------------------------------------------------------------------------
// Formatting + pure helpers
// ---------------------------------------------------------------------------

/// `Some(0.0482)` → `"4.82%"`; unknown → an em dash.
pub fn format_odds(odds: Option<f64>) -> String {
    match odds {
        Some(p) if p.is_finite() && (0.0..=1.0).contains(&p) => format!("{:.2}%", p * 100.0),
        _ => "—".to_owned(),
    }
}

/// Expected cost with its currency; unknown → em dash.
pub fn format_cost(cost: Option<f64>, currency: &str) -> String {
    match cost {
        Some(c) if c.is_finite() && c >= 0.0 => {
            if currency.trim().is_empty() {
                design::format_price(c, "")
                    .trim_end()
                    .to_owned()
            } else {
                design::format_price(c, currency)
            }
        }
        _ => "—".to_owned(),
    }
}

/// Parse a requirement field: empty → `None`, negatives/NaN/inf rejected.
pub fn parse_num(text: &str) -> Option<f64> {
    let t = text.trim();
    if t.is_empty() {
        return None;
    }
    match t.parse::<f64>() {
        Ok(v) if v.is_finite() && v >= 0.0 => Some(v),
        _ => None,
    }
}

/// Cycle the group combinator AND → OR → NOT → AND.
pub fn next_kind(kind: ReqKind) -> ReqKind {
    match kind {
        ReqKind::And => ReqKind::Or,
        ReqKind::Or => ReqKind::Not,
        ReqKind::Not => ReqKind::And,
    }
}

/// Open-slot caption, e.g. `"3 prefix / 0 suffix open"`.
pub fn slots_caption(tab: &CraftingTab) -> String {
    match (tab.open_prefixes, tab.open_suffixes) {
        (Some(p), Some(s)) => format!("{p} prefix / {s} suffix open"),
        _ => "slot counts unknown".to_owned(),
    }
}

/// Best guess at a currency id from a cost string, for the orb glyph.
fn cost_currency(tab: &CraftingTab) -> &str {
    if tab.currency.trim().is_empty() {
        "chaos"
    } else {
        &tab.currency
    }
}

// ---------------------------------------------------------------------------
// Sections
// ---------------------------------------------------------------------------

/// Single caps line: revision · mods · active requirements · cost so far.
pub fn header_line(ui: &mut egui::Ui, _t: &Tokens, tab: &CraftingTab) {
    let active = tab.active_filter_count();
    ui.horizontal(|ui| {
        ui.label(design::caps(format!(
            "rev {} · {} mods · {} active requirement(s)",
            tab.item.revision,
            tab.item.item.mods.len(),
            active
        )));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(design::caps(format!("{} step(s)", tab.history.len())));
        });
    });
}

/// Requirement editor: one row per filter, group combinator chip, add/remove affordances.
///
/// Mutates `tab.groups` directly (the fields are public by design); returns `true` when
/// anything changed so the caller can mark the tab dirty and re-run the odds.
pub fn requirement_rows(ui: &mut egui::Ui, t: &Tokens, tab: &mut CraftingTab) -> bool {
    let mut changed = false;
    let mut remove_group: Option<usize> = None;
    for (gi, group) in tab.groups.iter_mut().enumerate() {
        ui.horizontal(|ui| {
            let kind_label = group.kind.label();
            if ui
                .add(egui::Button::new(RichText::new(kind_label).size(t.text_caps)))
                .on_hover_text("cycle AND / OR / NOT")
                .clicked()
            {
                group.kind = next_kind(group.kind);
                changed = true;
            }
            ui.label(design::muted("group"));
            if ui.small_button("+ filter").clicked() {
                group.filters.push(crate::facade::StatReqView::new("", None));
                changed = true;
            }
            if ui
                .small_button("×")
                .on_hover_text("remove group")
                .clicked()
            {
                remove_group = Some(gi);
            }
        });
        let mut remove_filter: Option<usize> = None;
        for (fi, filter) in group.filters.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                if ui.checkbox(&mut filter.enabled, "").changed() {
                    changed = true;
                }
                let resp = ui.add(
                    egui::TextEdit::singleline(&mut filter.stat)
                        .desired_width(190.0)
                        .hint_text("stat id"),
                );
                if resp.changed() {
                    changed = true;
                }
                ui.label(design::muted("min"));
                let mut min_txt = filter.min.map(|v| format!("{v}")).unwrap_or_default();
                if ui
                    .add(egui::TextEdit::singleline(&mut min_txt).desired_width(52.0))
                    .changed()
                {
                    filter.min = parse_num(&min_txt);
                    changed = true;
                }
                ui.label(design::muted("max"));
                let mut max_txt = filter.max.map(|v| format!("{v}")).unwrap_or_default();
                if ui
                    .add(egui::TextEdit::singleline(&mut max_txt).desired_width(52.0))
                    .changed()
                {
                    filter.max = parse_num(&max_txt);
                    changed = true;
                }
                if ui.small_button("−").on_hover_text("remove filter").clicked() {
                    remove_filter = Some(fi);
                }
            });
        }
        if let Some(fi) = remove_filter {
            group.filters.remove(fi);
            changed = true;
        }
    }
    if let Some(gi) = remove_group {
        tab.groups.remove(gi);
        changed = true;
    }
    ui.horizontal(|ui| {
        if ui.small_button("+ AND").clicked() {
            tab.groups.push(ReqGroupView::new(ReqKind::And));
            changed = true;
        }
        if ui.small_button("+ OR").clicked() {
            tab.groups.push(ReqGroupView::new(ReqKind::Or));
            changed = true;
        }
        if ui.small_button("+ NOT").clicked() {
            tab.groups.push(ReqGroupView::new(ReqKind::Not));
            changed = true;
        }
    });
    if changed {
        tab.dirty = true;
    }
    changed
}

/// Two big numbers: odds and expected cost, plus the open-slot caption.
pub fn odds_readout(ui: &mut egui::Ui, t: &Tokens, tab: &CraftingTab) {
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.label(design::caps("odds"));
            ui.label(
                RichText::new(format_odds(tab.odds))
                    .monospace()
                    .size(t.text_title)
                    .color(t.accent),
            );
        });
        ui.add_space(t.space_lg);
        ui.vertical(|ui| {
            ui.label(design::caps("expected cost"));
            let cost_text = format_cost(tab.expected_cost, cost_currency(tab));
            ui.horizontal(|ui| {
                poe_icons::orb(
                    ui.painter(),
                    ui.cursor().left_center() + egui::vec2(7.0, 0.0),
                    14.0,
                    poe_icons::Currency::from_id(cost_currency(tab)),
                );
                ui.add_space(18.0);
                ui.label(
                    RichText::new(cost_text)
                        .monospace()
                        .size(t.text_title)
                        .color(t.text),
                );
            });
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::BOTTOM), |ui| {
            ui.label(design::muted(slots_caption(tab)));
        });
    });
    if tab.odds.is_none() {
        ui.label(design::muted(
            "no odds yet — set a requirement and recalculate",
        ));
    }
    for note in tab.notes.iter().take(2) {
        ui.label(design::muted(note.clone()));
    }
}

/// Method picker row: previous/next through the registry, apply, undo.
pub fn method_row(ui: &mut egui::Ui, t: &Tokens, tab: &mut CraftingTab) -> Option<MethodIntent> {
    let mut intent = None;
    ui.horizontal(|ui| {
        ui.label(design::caps("method"));
        let current = tab
            .selected_method_name()
            .unwrap_or("—")
            .to_owned();
        if ui
            .add(egui::Button::new(RichText::new(current).size(t.text_body)))
            .on_hover_text("cycle methods")
            .clicked()
        {
            let next = if tab.methods.is_empty() {
                0
            } else {
                (tab.selected_method + 1) % tab.methods.len()
            };
            tab.set_method(next);
        }
        let can_apply = !tab.methods.is_empty();
        if ui
            .add_enabled(can_apply, egui::Button::new("Apply"))
            .on_hover_text("apply the selected method to the item")
            .clicked()
        {
            intent = Some(MethodIntent::Apply);
        }
        if ui
            .add_enabled(!tab.history.is_empty(), egui::Button::new("Undo"))
            .clicked()
        {
            intent = Some(MethodIntent::Undo);
        }
        if !tab.history.is_empty() {
            ui.label(design::muted(format!("{} left", tab.history.len())));
        }
        if tab.dirty {
            ui.label(RichText::new("unsaved edits").size(t.text_caps).color(t.accent));
        }
    });
    intent
}

/// What the caller should do after [`method_row`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MethodIntent {
    Apply,
    Undo,
}

/// Simulator strip: inputs on one line, then distribution bars + stat strip.
pub fn simulator(ui: &mut egui::Ui, t: &Tokens, tab: &mut CraftingTab) -> bool {
    let mut run = false;
    ui.horizontal(|ui| {
        ui.label(design::caps("simulator"));
        ui.label(design::muted("trials"));
        ui.add(egui::DragValue::new(&mut tab.simulator.trials).speed(50.0).range(1..=100_000));
        ui.label(design::muted("seed"));
        ui.add(egui::DragValue::new(&mut tab.simulator.seed));
        if ui.button("Run").clicked() {
            run = true;
        }
        if let Some(res) = &tab.simulator.result {
            ui.label(design::muted(format!(
                "success {:.1}% · avg {} · p90 {}",
                res.success_rate * 100.0,
                design::format_price(res.avg_cost, res.currency_or_default()),
                res.p90_cost
                    .map(|p| design::format_price(p, res.currency_or_default()))
                    .unwrap_or_else(|| "—".to_owned())
            )));
        }
    });
    if let Some(res) = &tab.simulator.result {
        distribution_bars(ui, t, &res.distribution);
    }
    run
}

/// Horizontal bars for a simulator distribution (no chart crate).
pub fn distribution_bars(ui: &mut egui::Ui, t: &Tokens, buckets: &[BucketView]) {
    let max = buckets.iter().map(|b| b.count).max().unwrap_or(0).max(1);
    for bucket in buckets {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(&bucket.label)
                    .monospace()
                    .size(t.text_caps)
                    .color(t.muted),
            );
            let frac = bucket.count as f32 / max as f32;
            let (rect, _) =
                ui.allocate_exact_size(egui::vec2(220.0, 8.0), egui::Sense::hover());
            ui.painter().rect_filled(rect, 2.0, t.panel_alt);
            let mut filled = rect;
            filled.set_width(rect.width() * frac.clamp(0.0, 1.0));
            ui.painter().rect_filled(filled, 2.0, t.accent);
            ui.label(design::muted(bucket.count.to_string()));
        });
    }
}

/// Emulator log, newest first; `show_all` toggles the 8-row cap.
pub fn emulator_log(ui: &mut egui::Ui, t: &Tokens, tab: &CraftingTab, show_all: &mut bool) {
    ui.horizontal(|ui| {
        ui.label(design::caps("emulator"));
        ui.label(design::muted(format!("rev {}", tab.item.revision)));
        let resp = icons::icon_button(
            ui,
            if *show_all { Icon::EyeOff } else { Icon::Eye },
            if *show_all { "Show recent only" } else { "Show all steps" },
            *show_all,
        );
        if resp.clicked() {
            *show_all = !*show_all;
        }
    });
    if tab.history.is_empty() {
        ui.label(design::muted("no methods applied yet"));
        return;
    }
    let limit = if *show_all { usize::MAX } else { 8 };
    for step in tab.history.iter().rev().take(limit) {
        let summary = step
            .changes
            .first()
            .map(|c| format!("{} → {}", c.before, c.after))
            .unwrap_or_else(|| "no change".to_owned());
        ui.label(
            RichText::new(format!("{:<14} {}", step.method, summary))
                .monospace()
                .size(t.text_caps)
                .color(t.muted),
        );
    }
}

/// Full view composition. Returns an intent the app shell should act on.
pub fn draw(
    ui: &mut egui::Ui,
    t: &Tokens,
    tab: &mut CraftingTab,
    show_all: &mut bool,
) -> Option<MethodIntent> {
    header_line(ui, t, tab);
    ui.add_space(t.space_sm);
    chrome::section(ui, t, "requirements", |ui| {
        if requirement_rows(ui, t, tab) {
            // Edits invalidate the previous readout.
            tab.odds = None;
            tab.expected_cost = None;
        }
    });
    ui.add_space(t.space_sm);
    odds_readout(ui, t, tab);
    ui.add_space(t.space_sm);
    let intent = method_row(ui, t, tab);
    ui.add_space(t.space_sm);
    let run = simulator(ui, t, tab);
    if run && intent.is_none() {
        return Some(MethodIntent::Apply);
    }
    ui.add_space(t.space_sm);
    emulator_log(ui, t, tab, show_all);
    if let Some(err) = &tab.error {
        chrome::status_line(ui, t, err, StatusKind::Error);
    }
    intent
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crafting::CraftingTab;
    use crate::facade::{NullCraftBackend, StatReqView};

    fn tab() -> CraftingTab {
        let backend = NullCraftBackend::with_methods(vec![
            "Exalted Orb".to_owned(),
            "Regal Orb".to_owned(),
        ]);
        let item = crate::test_support::rare_item();
        CraftingTab::from_prefill(&item, &backend)
    }

    fn input() -> egui::RawInput {
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(900.0, 700.0),
            )),
            ..Default::default()
        }
    }

    #[test]
    fn odds_and_cost_formatting() {
        assert_eq!(format_odds(Some(0.0482)), "4.82%");
        assert_eq!(format_odds(Some(1.0)), "100.00%");
        assert_eq!(format_odds(None), "—");
        assert_eq!(format_odds(Some(f64::NAN)), "—");
        assert_eq!(format_odds(Some(2.0)), "—", "out of range is not a probability");
        assert_eq!(format_cost(None, "chaos"), "—");
        assert_eq!(format_cost(Some(0.0), "chaos"), "0.00 chaos");
        assert!(format_cost(Some(12.5), "divine").contains("divine"));
    }

    #[test]
    fn numeric_fields_reject_bad_values() {
        assert_eq!(parse_num("12"), Some(12.0));
        assert_eq!(parse_num(" 7.5 "), Some(7.5));
        assert_eq!(parse_num(""), None);
        assert_eq!(parse_num("  "), None);
        assert_eq!(parse_num("-3"), None);
        assert_eq!(parse_num("NaN"), None);
        assert_eq!(parse_num("inf"), None);
        assert_eq!(parse_num("abc"), None);
    }

    #[test]
    fn kinds_cycle_through_all_three() {
        assert_eq!(next_kind(ReqKind::And), ReqKind::Or);
        assert_eq!(next_kind(ReqKind::Or), ReqKind::Not);
        assert_eq!(next_kind(ReqKind::Not), ReqKind::And);
    }

    #[test]
    fn slots_caption_handles_unknown() {
        let mut t = tab();
        t.open_prefixes = Some(3);
        t.open_suffixes = Some(0);
        assert_eq!(slots_caption(&t), "3 prefix / 0 suffix open");
        t.open_prefixes = None;
        assert_eq!(slots_caption(&t), "slot counts unknown");
    }

    #[test]
    fn requirement_rows_flag_edits_and_mark_dirty() {
        let ctx = egui::Context::default();
        let t = crate::design::Tokens::dark();
        let mut tab = tab();
        tab.dirty = false;
        // Force one editable filter.
        tab.groups = vec![ReqGroupView {
            kind: ReqKind::And,
            filters: vec![StatReqView::new("to_maximum_life", Some(92.0))],
        }];
        let mut changed = false;
        let _ = ctx.run(input(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                changed = requirement_rows(ui, &t, &mut tab);
            });
        });
        // No pointer input in this run: nothing changed, and dirty stays as it was.
        assert!(!changed);
        assert!(!tab.dirty);
    }

    #[test]
    fn view_draws_headlessly_with_and_without_results() {
        let ctx = egui::Context::default();
        let t = crate::design::Tokens::dark();
        let mut tab = tab();
        let mut show_all = false;
        for _ in 0..2 {
            let _ = ctx.run(input(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let intent = draw(ui, &t, &mut tab, &mut show_all);
                    assert!(intent.is_none(), "no pointer input -> no intent");
                });
            });
        }
    }

    #[test]
    fn simulator_and_log_render_with_data() {
        let ctx = egui::Context::default();
        let t = crate::design::Tokens::dark();
        let mut tab = tab();
        tab.simulator.result = Some(crate::facade::SimResultView {
            trials: 100,
            successes: 40,
            success_rate: 0.4,
            avg_cost: 12.0,
            median_cost: Some(10.0),
            p90_cost: Some(24.0),
            currency: "chaos".into(),
            distribution: vec![
                BucketView { label: "≤10".into(), count: 30 },
                BucketView { label: ">10".into(), count: 70 },
            ],
            notes: vec![],
        });
        let mut show_all = true;
        let _ = ctx.run(input(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                distribution_bars(ui, &t, &tab.simulator.result.clone().unwrap().distribution);
                emulator_log(ui, &t, &tab, &mut show_all);
            });
        });
    }
}
