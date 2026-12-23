//! Crafting tab (compiled only with `--features crafting`).
//!
//! A single tab opened from the price-check window for Magic/Rare items:
//!
//! * **Calculator** — requirement group editor (AND / OR / NOT rows, each with
//!   stat filters and min/max bounds), odds + expected-cost readout.
//! * **Emulator** — method picker (dropdown of method names), apply a method to
//!   the [`ItemState`], flat list of applied changes with undo (last step or
//!   roll back to any step).
//! * **Simulator** — trial count + seed, run button, summary (trials, success
//!   rate, average cost, median/p90) and distribution bar chart.
//!
//! All model logic lives on [`CraftingTab`] and is unit-tested headlessly with
//! the facade's null/stub backends; [`CraftingTab::draw`] renders widgets and
//! defers mutations that would conflict with egui borrows until after the
//! window closure.

use exilium_data::Item;

use crate::actions::UiAction;
use crate::facade::{
    format_price, BucketView, CalcRequest, CalcResultView, ChangeView, CraftBackend, ItemState,
    MethodParams, ReqGroupView, ReqKind, SimResultView, SimSpec, UiError,
};

/// Crafting tab eligibility (when the feature is on): Magic and Rare only.
pub fn is_eligible(item: &Item) -> bool {
    item.is_craftable()
}

/// Format odds (probability in `[0, 1]`) as a percentage readout.
pub fn format_odds(odds: Option<f64>) -> String {
    match odds {
        Some(o) => format!("{:.2}%", o * 100.0),
        None => "—".to_owned(),
    }
}

/// Format an expected cost with its currency.
pub fn format_cost(cost: Option<f64>, currency: &str) -> String {
    match cost {
        Some(c) => {
            let currency = if currency.is_empty() { "chaos" } else { currency };
            format!("{} {currency}", format_price(c))
        }
        None => "—".to_owned(),
    }
}

/// One emulator history entry: the method, its changes and a snapshot of the
/// state *before* it was applied (used for undo).
#[derive(Debug, Clone)]
pub struct AppliedStep {
    pub method: String,
    pub params: MethodParams,
    pub changes: Vec<ChangeView>,
    pub before: ItemState,
}

/// Simulator inputs + latest result.
#[derive(Debug, Clone)]
pub struct SimulatorState {
    pub trials: u32,
    pub seed: u64,
    pub max_steps: u32,
    pub result: Option<SimResultView>,
    pub status: String,
}

impl Default for SimulatorState {
    fn default() -> Self {
        Self {
            trials: 1_000,
            seed: 1,
            max_steps: 100,
            result: None,
            status: String::new(),
        }
    }
}

/// View-model for the crafting tab.
#[derive(Debug, Clone)]
pub struct CraftingTab {
    /// Initial emulator state (for Reset).
    pub origin: ItemState,
    /// Current emulator state (methods mutate this through the backend).
    pub item: ItemState,
    /// Calculator requirement groups (editable).
    pub groups: Vec<ReqGroupView>,
    /// Method names for the picker dropdown.
    pub methods: Vec<String>,
    pub selected_method: usize,
    pub odds: Option<f64>,
    pub expected_cost: Option<f64>,
    pub currency: String,
    pub base_cost: Option<f64>,
    pub open_prefixes: Option<u8>,
    pub open_suffixes: Option<u8>,
    pub notes: Vec<String>,
    pub history: Vec<AppliedStep>,
    pub simulator: SimulatorState,
    pub status: String,
    pub error: Option<String>,
    /// Set by any requirement/method edit; cleared by a successful recalculate.
    pub dirty: bool,
}

impl CraftingTab {
    /// Build the tab from the item and the backend's calculator prefill.
    pub fn from_prefill(item: &Item, backend: &dyn CraftBackend) -> Self {
        let calc = backend.calculator_prefill(item);
        let state = ItemState::new(item.clone());
        Self {
            origin: state.clone(),
            item: state,
            groups: calc.groups,
            methods: calc.methods,
            selected_method: 0,
            odds: calc.odds,
            expected_cost: calc.expected_cost,
            currency: if calc.currency.is_empty() {
                "chaos".to_owned()
            } else {
                calc.currency
            },
            base_cost: calc.base_cost,
            open_prefixes: calc.open_prefixes,
            open_suffixes: calc.open_suffixes,
            notes: calc.notes,
            history: Vec::new(),
            simulator: SimulatorState::default(),
            status: String::new(),
            error: None,
            dirty: false,
        }
    }

    /// Apply the simulator defaults from the settings window.
    pub fn with_sim_defaults(mut self, trials: u32, seed: u64) -> Self {
        self.simulator.trials = trials.max(1);
        self.simulator.seed = seed;
        self
    }

    // -- requirement editing -------------------------------------------------

    /// Append a new requirement group. Always succeeds (returns `true` so it
    /// mirrors the other edit helpers' bool result).
    pub fn add_group(&mut self, kind: ReqKind) -> bool {
        self.groups.push(ReqGroupView::new(kind));
        self.dirty = true;
        true
    }

    pub fn remove_group(&mut self, group: usize) -> bool {
        if group < self.groups.len() {
            self.groups.remove(group);
            self.dirty = true;
            true
        } else {
            false
        }
    }

    pub fn set_group_kind(&mut self, group: usize, kind: ReqKind) -> bool {
        match self.groups.get_mut(group) {
            Some(g) if g.kind != kind => {
                g.kind = kind;
                self.dirty = true;
                true
            }
            Some(_) => false,
            None => false,
        }
    }

    pub fn add_filter(&mut self, group: usize, stat: impl Into<String>) -> bool {
        if let Some(g) = self.groups.get_mut(group) {
            g.filters.push(crate::facade::StatReqView::new(stat, None));
            self.dirty = true;
            true
        } else {
            false
        }
    }

    pub fn remove_filter(&mut self, group: usize, filter: usize) -> bool {
        if let Some(g) = self.groups.get_mut(group) {
            if filter < g.filters.len() {
                g.filters.remove(filter);
                self.dirty = true;
                return true;
            }
        }
        false
    }

    pub fn set_filter_enabled(&mut self, group: usize, filter: usize, enabled: bool) -> bool {
        if let Some(f) = self.filter_mut(group, filter) {
            f.enabled = enabled;
            self.dirty = true;
            true
        } else {
            false
        }
    }

    pub fn set_filter_stat(&mut self, group: usize, filter: usize, stat: impl Into<String>) -> bool {
        if let Some(f) = self.filter_mut(group, filter) {
            f.stat = stat.into();
            self.dirty = true;
            true
        } else {
            false
        }
    }

    pub fn set_filter_min(&mut self, group: usize, filter: usize, min: Option<f64>) -> bool {
        if let Some(f) = self.filter_mut(group, filter) {
            f.min = min;
            self.dirty = true;
            true
        } else {
            false
        }
    }

    pub fn set_filter_max(&mut self, group: usize, filter: usize, max: Option<f64>) -> bool {
        if let Some(f) = self.filter_mut(group, filter) {
            f.max = max;
            self.dirty = true;
            true
        } else {
            false
        }
    }

    fn filter_mut(
        &mut self,
        group: usize,
        filter: usize,
    ) -> Option<&mut crate::facade::StatReqView> {
        self.groups.get_mut(group)?.filters.get_mut(filter)
    }

    pub fn active_filter_count(&self) -> usize {
        self.groups.iter().map(ReqGroupView::active_count).sum()
    }

    // -- method picker + calculator -----------------------------------------

    pub fn selected_method_name(&self) -> Option<&str> {
        self.methods.get(self.selected_method).map(String::as_str)
    }

    pub fn set_method(&mut self, index: usize) -> bool {
        if index < self.methods.len() {
            if self.selected_method != index {
                self.selected_method = index;
                self.dirty = true;
            }
            true
        } else {
            false
        }
    }

    /// Send the edited requirements + selected method to the calculator and
    /// store the readout. Errors are stored on the tab and returned.
    pub fn recalculate(&mut self, backend: &dyn CraftBackend) -> Result<CalcResultView, UiError> {
        let request = CalcRequest {
            groups: self.groups.clone(),
            method: self.selected_method_name().map(str::to_owned),
        };
        match backend.recalculate(&self.item.item, &request) {
            Ok(result) => {
                self.odds = result.odds;
                self.expected_cost = result.expected_cost;
                if !result.currency.is_empty() {
                    self.currency = result.currency.clone();
                }
                self.notes = result.notes.clone();
                self.dirty = false;
                self.error = None;
                self.status = format!(
                    "Recalculated — odds {}, expected cost {}",
                    format_odds(self.odds),
                    format_cost(self.expected_cost, &self.currency)
                );
                Ok(result)
            }
            Err(err) => {
                self.error = Some(err.to_string());
                self.status = format!("Recalculation failed: {err}");
                Err(err)
            }
        }
    }

    // -- emulator ------------------------------------------------------------

    /// Apply the selected method to [`Self::item`] through the backend. On
    /// success a history step (with the pre-state snapshot) is pushed; on error
    /// the state is restored and the error is stored.
    pub fn apply_method(
        &mut self,
        backend: &dyn CraftBackend,
        params: &MethodParams,
    ) -> Result<usize, UiError> {
        let Some(method) = self.selected_method_name().map(str::to_owned) else {
            let err = UiError::invalid("no crafting method selected");
            self.error = Some(err.to_string());
            self.status = err.to_string();
            return Err(err);
        };
        let snapshot = self.item.clone();
        match backend.apply_method(&mut self.item, &method, params) {
            Ok(changes) => {
                let count = changes.len();
                self.history.push(AppliedStep {
                    method: method.clone(),
                    params: params.clone(),
                    changes,
                    before: snapshot,
                });
                self.error = None;
                self.status = format!(
                    "Applied {method} — {count} change{}",
                    if count == 1 { "" } else { "s" }
                );
                Ok(count)
            }
            Err(err) => {
                self.item = snapshot;
                self.error = Some(err.to_string());
                self.status = format!("Applying {method} failed: {err}");
                Err(err)
            }
        }
    }

    /// Undo the most recent applied method. Returns false when history is empty.
    pub fn undo(&mut self) -> bool {
        match self.history.pop() {
            Some(step) => {
                self.item = step.before;
                self.error = None;
                self.status = format!("Undid {}", step.method);
                true
            }
            None => false,
        }
    }

    /// Roll back to the state before step `index` (removes that step and all
    /// later ones).
    pub fn undo_to(&mut self, index: usize) -> bool {
        if index >= self.history.len() {
            return false;
        }
        let restored = self.history[index].before.clone();
        let method = self.history[index].method.clone();
        self.history.truncate(index);
        self.item = restored;
        self.error = None;
        self.status = format!("Rolled back to before {method}");
        true
    }

    /// Clear history and restore the prefilled item state.
    pub fn reset(&mut self) -> bool {
        let is_pristine = self.history.is_empty() && self.item.revision == self.origin.revision;
        if is_pristine {
            return false;
        }
        self.history.clear();
        self.item = self.origin.clone();
        self.error = None;
        self.status = "Emulator reset".to_owned();
        true
    }

    pub fn change_count(&self) -> usize {
        self.history.iter().map(|step| step.changes.len()).sum()
    }

    // -- simulator -----------------------------------------------------------

    /// Run the seeded simulator for the current emulator state, selected
    /// method and requirement groups.
    pub fn run_simulation(&mut self, backend: &dyn CraftBackend) -> Result<SimResultView, UiError> {
        let method = self.selected_method_name().unwrap_or_default().to_owned();
        let mut spec = SimSpec::new(self.item.clone(), method);
        spec.target = self.groups.clone();
        spec.max_steps = self.simulator.max_steps;
        let trials = self.simulator.trials.max(1);
        let seed = self.simulator.seed;
        match backend.simulate(&spec, seed, trials) {
            Ok(result) => {
                self.simulator.status = format!("{} trials done (seed {seed})", result.trials);
                self.simulator.result = Some(result.clone());
                self.error = None;
                self.status = self.simulator.status.clone();
                Ok(result)
            }
            Err(err) => {
                self.simulator.status = format!("Simulation failed: {err}");
                self.error = Some(err.to_string());
                self.status = self.simulator.status.clone();
                Err(err)
            }
        }
    }

    // -- rendering -----------------------------------------------------------

    /// Draw the crafting tab window. Returns navigation intents for the app.
    pub fn draw(&mut self, ctx: &egui::Context, backend: &dyn CraftBackend) -> Vec<UiAction> {
        // Borrow-safe deferred mutations: egui closures hold &mut self, so any
        // model method call that would alias a field borrow is queued here and
        // applied once the window closure has finished.
        let mut actions: Vec<UiAction> = Vec::new();
        let mut add_group: Option<ReqKind> = None;
        let mut remove_group: Option<usize> = None;
        let mut add_filter: Option<usize> = None;
        let mut remove_filter: Option<(usize, usize)> = None;
        let mut do_recalculate = false;
        let mut do_apply = false;
        let mut do_undo = false;
        let mut do_undo_to: Option<usize> = None;
        let mut do_reset = false;
        let mut do_simulate = false;

        let base_name = crate::price_check::prettify_base(&self.item.item.base);
        let rarity = self.item.item.rarity;

        egui::Window::new("Exilium — Crafting")
            .title_bar(false)
            .collapsible(false)
            .resizable(true)
            .default_size([720.0, 600.0])
            .default_pos([110.0, 70.0])
            .show(ctx, |ui| {
                let warn = ui.visuals().warn_fg_color;
                let error_color = ui.visuals().error_fg_color;

                // -- header ------------------------------------------------
                ui.horizontal(|ui| {
                    if ui.button("← Price check").clicked() {
                        actions.push(UiAction::ShowPriceCheck);
                    }
                    ui.label(
                        egui::RichText::new(format!("Crafting — {base_name}"))
                            .heading()
                            .color(crate::price_check::rarity_color(rarity)),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("✕").on_hover_text("Close (Esc)").clicked() {
                            actions.push(UiAction::Close);
                        }
                        if ui.button("⚙").on_hover_text("Settings").clicked() {
                            actions.push(UiAction::ShowSettings);
                        }
                    });
                });
                ui.label(
                    egui::RichText::new(format!(
                        "rev {} • {} mods • {} active requirement(s)",
                        self.item.revision,
                        self.item.item.mods.len(),
                        self.active_filter_count()
                    ))
                    .small()
                    .weak(),
                );

                // -- requirement groups editor -----------------------------
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    ui.strong("Requirement groups");
                    if ui.button("+ AND").clicked() {
                        add_group = Some(ReqKind::And);
                    }
                    if ui.button("+ OR").clicked() {
                        add_group = Some(ReqKind::Or);
                    }
                    if ui.button("+ NOT").clicked() {
                        add_group = Some(ReqKind::Not);
                    }
                    if self.dirty {
                        ui.label(egui::RichText::new("edited — recalculate").color(warn).small());
                    }
                });

                if self.groups.is_empty() {
                    ui.label(
                        egui::RichText::new("No requirement groups yet — add one above.")
                            .small()
                            .weak(),
                    );
                }

                for gi in 0..self.groups.len() {
                    ui.push_id(("req_group", gi), |ui| {
                        let mut kind = self.groups[gi].kind;
                        ui.horizontal_wrapped(|ui| {
                            egui::ComboBox::from_id_salt(("req_kind", gi))
                                .selected_text(kind.label())
                                .show_ui(ui, |ui| {
                                    for candidate in ReqKind::ALL {
                                        if ui
                                            .selectable_label(kind == candidate, candidate.label())
                                            .clicked()
                                        {
                                            kind = candidate;
                                        }
                                    }
                                });
                            ui.label("group");
                            if ui.small_button("+ filter").clicked() {
                                add_filter = Some(gi);
                            }
                            if ui.small_button("✕ remove group").clicked() {
                                remove_group = Some(gi);
                            }
                        });
                        if kind != self.groups[gi].kind {
                            self.groups[gi].kind = kind;
                            self.dirty = true;
                        }

                        for fi in 0..self.groups[gi].filters.len() {
                            let current = self.groups[gi].filters[fi].clone();
                            let mut enabled = current.enabled;
                            let mut stat = current.stat.clone();
                            let mut min = current.min;
                            let mut max = current.max;
                            let mut changed = false;
                            ui.horizontal_wrapped(|ui| {
                                if ui.checkbox(&mut enabled, "").changed() {
                                    changed = true;
                                }
                                if ui
                                    .add(
                                        egui::TextEdit::singleline(&mut stat)
                                            .desired_width(150.0)
                                            .hint_text("stat id"),
                                    )
                                    .changed()
                                {
                                    changed = true;
                                }
                                changed |= optional_number(ui, "min", &mut min);
                                changed |= optional_number(ui, "max", &mut max);
                                if ui.small_button("✕").on_hover_text("Remove filter").clicked() {
                                    remove_filter = Some((gi, fi));
                                }
                            });
                            if changed {
                                let filter = &mut self.groups[gi].filters[fi];
                                filter.enabled = enabled;
                                filter.stat = stat;
                                filter.min = min;
                                filter.max = max;
                                self.dirty = true;
                            }
                        }
                        if self.groups[gi].filters.is_empty() {
                            ui.label(egui::RichText::new("(no filters)").small().weak());
                        }
                    });
                }

                // -- odds + expected cost readout -------------------------
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Recalculate odds").clicked() {
                        do_recalculate = true;
                    }
                    ui.label("Odds:");
                    ui.strong(format_odds(self.odds));
                    ui.separator();
                    ui.label("Expected cost:");
                    ui.strong(format_cost(self.expected_cost, &self.currency));
                    if let (Some(prefixes), Some(suffixes)) = (self.open_prefixes, self.open_suffixes)
                    {
                        ui.separator();
                        ui.label(format!("Open: {prefixes} prefix / {suffixes} suffix"));
                    }
                    if let Some(base_cost) = self.base_cost {
                        ui.separator();
                        ui.label(format!("Base cost: {}", format_price(base_cost)));
                    }
                });

                // -- method picker + apply ---------------------------------
                ui.horizontal_wrapped(|ui| {
                    ui.strong("Method:");
                    let selected_label = self
                        .selected_method_name()
                        .unwrap_or("(no methods)")
                        .to_owned();
                    let mut picked: Option<usize> = None;
                    egui::ComboBox::from_id_salt("craft_method_picker")
                        .selected_text(selected_label)
                        .show_ui(ui, |ui| {
                            for (index, method) in self.methods.iter().enumerate() {
                                if ui
                                    .selectable_label(index == self.selected_method, method.as_str())
                                    .clicked()
                                {
                                    picked = Some(index);
                                }
                            }
                        });
                    if let Some(index) = picked {
                        self.selected_method = index;
                        self.dirty = true;
                    }
                    if ui
                        .add_enabled(!self.methods.is_empty(), egui::Button::new("Apply method"))
                        .on_hover_text("Apply to the emulator state")
                        .clicked()
                    {
                        do_apply = true;
                    }
                });

                // -- emulator history --------------------------------------
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    ui.strong("Emulator");
                    if !self.history.is_empty() {
                        if ui.button("Undo last").clicked() {
                            do_undo = true;
                        }
                        if ui.button("Reset").clicked() {
                            do_reset = true;
                        }
                    }
                    ui.label(
                        egui::RichText::new(format!(
                            "rev {} • {} step(s) • {} change(s)",
                            self.item.revision,
                            self.history.len(),
                            self.change_count()
                        ))
                        .small()
                        .weak(),
                    );
                });

                if self.history.is_empty() {
                    ui.label(
                        egui::RichText::new(
                            "No methods applied yet — pick a method and press Apply method.",
                        )
                        .small()
                        .weak(),
                    );
                } else {
                    egui::ScrollArea::vertical()
                        .id_salt("emulator_history")
                        .max_height(150.0)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            for (index, step) in self.history.iter().enumerate() {
                                ui.horizontal(|ui| {
                                    ui.strong(format!("{}. {}", index + 1, step.method));
                                    if ui.small_button("⟲ undo to here").clicked() {
                                        do_undo_to = Some(index);
                                    }
                                    if index + 1 == self.history.len() {
                                        ui.label(egui::RichText::new("(latest)").small().weak());
                                    }
                                });
                                for change in &step.changes {
                                    ui.label(
                                        egui::RichText::new(format!(
                                            "    {}: {} → {} — {}",
                                            change.field, change.before, change.after, change.summary
                                        ))
                                        .small(),
                                    );
                                }
                            }
                        });
                }

                // -- simulator --------------------------------------------
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    ui.strong("Simulator");
                    ui.label("trials");
                    ui.add(
                        egui::DragValue::new(&mut self.simulator.trials)
                            .range(1..=1_000_000)
                            .speed(10),
                    );
                    ui.label("seed");
                    ui.add(egui::DragValue::new(&mut self.simulator.seed).speed(1));
                    if ui.button("Run simulation").clicked() {
                        do_simulate = true;
                    }
                });

                if let Some(result) = &self.simulator.result {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(format!("trials: {}", result.trials));
                        ui.label(format!("success: {:.1}%", result.success_rate * 100.0));
                        ui.label(format!(
                            "avg cost: {}",
                            format_cost(Some(result.avg_cost), result.currency_or_default())
                        ));
                        if let Some(median) = result.median_cost {
                            ui.label(format!("median: {}", format_price(median)));
                        }
                        if let Some(p90) = result.p90_cost {
                            ui.label(format!("p90: {}", format_price(p90)));
                        }
                    });
                    for note in &result.notes {
                        ui.label(egui::RichText::new(note).small().weak());
                    }
                    crate::charts::distribution_chart(ui, &result.distribution);
                } else if !self.simulator.status.is_empty() {
                    ui.label(egui::RichText::new(&self.simulator.status).small().weak());
                }

                // -- status / error ---------------------------------------
                ui.separator();
                if let Some(err) = &self.error {
                    ui.colored_label(error_color, format!("⚠ {err}"));
                } else if !self.status.is_empty() {
                    ui.label(egui::RichText::new(&self.status).small());
                }
                if !self.notes.is_empty() {
                    ui.label(egui::RichText::new(self.notes.join(" • ")).small().weak());
                }
            });

        // Apply queued model mutations (in a sensible order: edits first).
        if let Some(kind) = add_group {
            self.add_group(kind);
        }
        if let Some(group) = remove_group {
            self.remove_group(group);
        }
        if let Some(group) = add_filter {
            self.add_filter(group, "new_stat");
        }
        if let Some((group, filter)) = remove_filter {
            self.remove_filter(group, filter);
        }
        if do_recalculate {
            let _ = self.recalculate(backend);
        }
        if do_apply {
            let _ = self.apply_method(backend, &MethodParams::new());
        }
        if do_undo {
            self.undo();
        }
        if let Some(index) = do_undo_to {
            self.undo_to(index);
        }
        if do_reset {
            self.reset();
        }
        if do_simulate {
            let _ = self.run_simulation(backend);
        }

        actions
    }
}

/// Checkbox + optional numeric DragValue, e.g. for the min/max bounds.
fn optional_number(ui: &mut egui::Ui, label: &str, value: &mut Option<f64>) -> bool {
    let mut changed = false;
    let mut on = value.is_some();
    if ui.checkbox(&mut on, label).changed() {
        *value = if on { Some(0.0) } else { None };
        changed = true;
    }
    if let Some(number) = value.as_mut() {
        if ui.add(egui::DragValue::new(number).speed(1.0)).changed() {
            changed = true;
        }
    }
    changed
}

/// Empty placeholder so the UI can show a distribution before any simulation.
pub fn empty_distribution() -> Vec<BucketView> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::facade::{
        CalcView, CraftBackend, NullCraftBackend, StatReqView, UiError as FacadeError,
    };
    use crate::settings::SettingsModel;
    use crate::test_support;
    use exilium_data::{Item, Rarity};

    struct FailingCraft;
    impl CraftBackend for FailingCraft {
        fn calculator_prefill(&self, _item: &Item) -> CalcView {
            CalcView::default()
        }
        fn apply_method(
            &self,
            _state: &mut ItemState,
            _method: &str,
            _params: &MethodParams,
        ) -> Result<Vec<ChangeView>, FacadeError> {
            Err(FacadeError::Backend("bulk apply failed".into()))
        }
        fn simulate(
            &self,
            _spec: &SimSpec,
            _seed: u64,
            _trials: u32,
        ) -> Result<SimResultView, FacadeError> {
            Err(FacadeError::Backend("simulator exploded".into()))
        }
    }

    fn input() -> egui::RawInput {
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1400.0, 900.0),
            )),
            ..Default::default()
        }
    }

    fn tab_with_methods() -> (CraftingTab, NullCraftBackend) {
        let backend = NullCraftBackend::with_methods(vec![
            "Orb of Transmutation".into(),
            "Regal Orb".into(),
            "Exalted Orb".into(),
        ]);
        let tab = CraftingTab::from_prefill(&test_support::rare_item(), &backend);
        (tab, backend)
    }

    #[test]
    fn eligibility_is_magic_or_rare_only() {
        assert!(is_eligible(&test_support::magic_item()));
        assert!(is_eligible(&test_support::rare_item()));
        assert!(!is_eligible(&test_support::normal_item()));
        assert!(!is_eligible(&test_support::unique_item()));
    }

    #[test]
    fn from_prefill_populates_model_from_backend() {
        let backend = NullCraftBackend::with_methods(vec!["Regal Orb".into(), "Exalted Orb".into()]);
        let item = test_support::rare_item();
        let tab = CraftingTab::from_prefill(&item, &backend).with_sim_defaults(250, 42);

        assert_eq!(backend.prefill_calls(), 1);
        assert_eq!(tab.groups.len(), 1);
        assert_eq!(tab.groups[0].kind, ReqKind::And);
        assert_eq!(tab.groups[0].filters.len(), item.mods.len());
        assert_eq!(tab.methods, vec!["Regal Orb".to_owned(), "Exalted Orb".to_owned()]);
        assert_eq!(tab.selected_method_name(), Some("Regal Orb"));
        assert_eq!(tab.currency, "chaos");
        assert_eq!(tab.odds, None);
        assert!(tab.notes.iter().any(|n| n.contains("null craft backend")));
        assert!(tab.history.is_empty());
        assert_eq!(tab.item.revision, 0);
        assert_eq!(tab.origin.revision, 0);
        assert_eq!(tab.simulator.trials, 250);
        assert_eq!(tab.simulator.seed, 42);
        assert!(!tab.dirty);
    }

    #[test]
    fn requirement_edits_mark_dirty_and_are_bounds_checked() {
        let (mut tab, _) = tab_with_methods();
        let initial_filters = tab.groups[0].filters.len();

        assert!(tab.add_filter(0, "life"));
        assert_eq!(tab.groups[0].filters.len(), initial_filters + 1);
        assert!(tab.dirty);
        let new_index = tab.groups[0].filters.len() - 1;
        assert_eq!(tab.groups[0].filters[new_index].stat, "life");
        assert!(tab.groups[0].filters[new_index].enabled);

        assert!(tab.set_filter_stat(0, new_index, "spirit"));
        assert_eq!(tab.groups[0].filters[new_index].stat, "spirit");
        assert!(tab.set_filter_min(0, new_index, Some(25.0)));
        assert_eq!(tab.groups[0].filters[new_index].min, Some(25.0));
        assert!(tab.set_filter_max(0, new_index, Some(40.0)));
        assert_eq!(tab.groups[0].filters[new_index].max, Some(40.0));
        assert!(tab.set_filter_enabled(0, new_index, false));
        assert!(!tab.groups[0].filters[new_index].enabled);

        assert!(tab.remove_filter(0, new_index));
        assert_eq!(tab.groups[0].filters.len(), initial_filters);

        assert!(tab.remove_group(0));
        assert!(tab.groups.is_empty());
        assert!(tab.add_group(ReqKind::Or));
        assert_eq!(tab.groups[0].kind, ReqKind::Or);
        assert!(tab.set_group_kind(0, ReqKind::Not));
        assert_eq!(tab.groups[0].kind, ReqKind::Not);
        assert!(!tab.set_group_kind(0, ReqKind::Not), "no-op change returns false");

        // Out-of-bounds operations are refused.
        assert!(!tab.add_filter(5, "life"));
        assert!(!tab.remove_filter(5, 0));
        assert!(!tab.remove_group(5));
        assert!(!tab.set_group_kind(5, ReqKind::And));
        assert!(!tab.set_filter_min(0, 99, Some(1.0)));
        assert!(!tab.set_filter_stat(0, 99, "x"));
        assert!(!tab.set_filter_enabled(0, 99, true));
        assert!(!tab.remove_filter(0, 0));
    }

    #[test]
    fn recalculate_sends_edited_requirements_and_updates_readout() {
        let (mut tab, backend) = tab_with_methods();
        tab.add_filter(0, "life");
        tab.set_filter_stat(0, 0, "fire_resonance_%");
        tab.set_filter_min(0, 0, Some(40.0));
        tab.set_method(1);
        assert!(tab.dirty);
        assert_eq!(tab.selected_method_name(), Some("Regal Orb"));
        assert!(!tab.set_method(99));

        let active = tab.active_filter_count();
        let result = tab.recalculate(&backend).unwrap();
        assert_eq!(backend.recalc_calls(), 1);
        let request = backend.last_calc_request().unwrap();
        assert_eq!(request.method.as_deref(), Some("Regal Orb"));
        assert_eq!(request.groups.len(), 1);
        assert_eq!(request.groups[0].filters[0].min, Some(40.0));
        assert_eq!(request.groups[0].filters.last().unwrap().stat, "life");

        assert_eq!(result.odds, Some(1.0 / (1.0 + active as f64)));
        assert_eq!(tab.odds, result.odds);
        assert_eq!(tab.expected_cost, result.expected_cost);
        assert!(!tab.dirty);
        assert!(tab.status.contains("Recalculated"));
        assert_eq!(tab.notes, result.notes);
    }

    #[test]
    fn recalculate_surfaces_backend_error() {
        let item = test_support::rare_item();
        let tab_backend = NullCraftBackend::new();
        let mut tab = CraftingTab::from_prefill(&item, &tab_backend);
        tab.add_filter(0, "life");
        // Default `recalculate` on a minimal backend is Unavailable.
        let err = tab.recalculate(&FailingCraft).unwrap_err();
        assert!(matches!(err, FacadeError::Unavailable(_)));
        assert!(tab.error.is_some());
        assert!(tab.status.contains("failed"));
        assert!(tab.dirty, "dirty stays set after a failed recalculation");
    }

    #[test]
    fn method_picker_selection_marks_dirty() {
        let (mut tab, _) = tab_with_methods();
        assert_eq!(tab.selected_method, 0);
        assert!(tab.set_method(2));
        assert_eq!(tab.selected_method, 2);
        assert_eq!(tab.selected_method_name(), Some("Exalted Orb"));
        assert!(tab.dirty);
        assert!(tab.set_method(2), "same index still exists");
    }

    #[test]
    fn emulator_apply_pushes_history_and_undo_restores() {
        let (mut tab, backend) = tab_with_methods();
        let base_filters = tab.groups[0].filters.clone();

        let changes = tab.apply_method(&backend, &MethodParams::new()).unwrap();
        assert_eq!(changes, 1);
        assert_eq!(backend.apply_calls(), 1);
        assert_eq!(backend.last_applied_method().as_deref(), Some("Orb of Transmutation"));
        assert_eq!(tab.item.revision, 1);
        assert_eq!(tab.history.len(), 1);
        assert_eq!(tab.change_count(), 1);
        assert_eq!(tab.history[0].method, "Orb of Transmutation");
        assert_eq!(tab.history[0].changes[0].field, "revision");
        assert_eq!(tab.history[0].before.revision, 0);
        assert!(tab.status.contains("Applied"));

        tab.set_method(2);
        tab.apply_method(&backend, &MethodParams::new()).unwrap();
        assert_eq!(tab.item.revision, 2);
        assert_eq!(tab.history.len(), 2);
        assert_eq!(tab.history[1].method, "Exalted Orb");

        assert!(tab.undo());
        assert_eq!(tab.item.revision, 1);
        assert_eq!(tab.history.len(), 1);
        assert!(tab.status.contains("Undid Exalted Orb"));

        assert!(tab.undo());
        assert_eq!(tab.item.revision, 0);
        assert!(tab.history.is_empty());
        assert!(!tab.undo(), "nothing left to undo");
        assert_eq!(tab.groups[0].filters, base_filters);
    }

    #[test]
    fn undo_to_rolls_back_multiple_steps_and_reset_restores_origin() {
        let (mut tab, backend) = tab_with_methods();
        for _ in 0..3 {
            tab.apply_method(&backend, &MethodParams::new()).unwrap();
        }
        assert_eq!(tab.item.revision, 3);
        assert_eq!(tab.history.len(), 3);

        assert!(!tab.undo_to(3), "index out of range");
        assert!(tab.undo_to(1));
        assert_eq!(tab.item.revision, 1);
        assert_eq!(tab.history.len(), 1);
        assert!(tab.status.contains("before"));

        assert!(tab.apply_method(&backend, &MethodParams::new()).unwrap() == 1);
        assert_eq!(tab.item.revision, 2);
        assert!(tab.reset());
        assert!(tab.history.is_empty());
        assert_eq!(tab.item.revision, 0);
        assert!(!tab.reset(), "pristine reset is a no-op");
    }

    #[test]
    fn apply_failure_restores_state_and_reports_error() {
        let (mut tab, _) = tab_with_methods();
        let err = tab.apply_method(&FailingCraft, &MethodParams::new()).unwrap_err();
        assert!(matches!(err, FacadeError::Backend(_)));
        assert_eq!(tab.item.revision, 0);
        assert!(tab.history.is_empty());
        assert!(tab.error.as_ref().unwrap().contains("bulk apply failed"));
        assert!(tab.change_count() == 0);
    }

    #[test]
    fn apply_without_methods_is_invalid() {
        let backend = NullCraftBackend::new();
        let mut tab = CraftingTab::from_prefill(&test_support::rare_item(), &backend);
        let err = tab.apply_method(&backend, &MethodParams::new()).unwrap_err();
        assert!(matches!(err, FacadeError::Invalid(_)));
        assert!(tab.history.is_empty());
    }

    #[test]
    fn simulation_uses_seed_trials_and_stores_result() {
        let (mut tab, backend) = tab_with_methods();
        tab.simulator.trials = 200;
        tab.simulator.seed = 99;
        tab.add_filter(0, "life");
        let result = tab.run_simulation(&backend).unwrap();

        assert_eq!(backend.simulate_calls(), 1);
        assert_eq!(backend.last_sim_seed(), Some(99));
        assert_eq!(backend.last_sim_trials(), Some(200));
        assert_eq!(backend.last_sim_method().as_deref(), Some("Orb of Transmutation"));
        assert_eq!(result.trials, 200);
        assert_eq!(tab.simulator.result.as_ref().unwrap().trials, 200);
        assert_eq!(result.distribution.len(), 3);
        assert!(tab.status.contains("200 trials"));
        assert!(tab.error.is_none());
    }

    #[test]
    fn simulation_failure_is_reported() {
        let (mut tab, _) = tab_with_methods();
        let err = tab.run_simulation(&FailingCraft).unwrap_err();
        assert!(matches!(err, FacadeError::Backend(_)));
        assert!(tab.simulator.result.is_none());
        assert!(tab.simulator.status.contains("Simulation failed"));
        assert!(tab.error.as_ref().unwrap().contains("simulator exploded"));
    }

    #[test]
    fn readout_formatters() {
        assert_eq!(format_odds(None), "—");
        assert_eq!(format_odds(Some(0.5)), "50.00%");
        assert_eq!(format_odds(Some(0.0125)), "1.25%");
        assert_eq!(format_cost(None, "chaos"), "—");
        assert_eq!(format_cost(Some(12.0), "chaos"), "12 chaos");
        assert_eq!(format_cost(Some(12.5), ""), "12.50 chaos");
        assert!(empty_distribution().is_empty());
    }

    #[test]
    fn rank_limits_are_reflected_in_settings_defaults() {
        let settings = SettingsModel::default();
        let (tab, _) = tab_with_methods();
        assert_eq!(tab.simulator.trials, 1_000);
        assert_eq!(settings.simulate_trials, 1_000);
    }

    #[test]
    fn tab_draws_headlessly_in_all_states() {
        let ctx = egui::Context::default();
        let backend = NullCraftBackend::with_methods(vec!["Regal Orb".into(), "Exalted Orb".into()]);

        // Pristine tab.
        let mut tab = CraftingTab::from_prefill(&test_support::rare_item(), &backend);
        for _ in 0..2 {
            let _ = ctx.run(input(), |ctx| {
                let actions = tab.draw(ctx, &backend);
                assert!(actions.is_empty());
            });
        }

        // With edits, applied methods, history and a simulation result.
        tab.add_group(ReqKind::Or);
        tab.add_filter(1, "life");
        tab.add_filter(1, "spirit");
        let _ = tab.recalculate(&backend);
        tab.apply_method(&backend, &MethodParams::new()).unwrap();
        tab.apply_method(&backend, &MethodParams::new()).unwrap();
        tab.simulator.trials = 64;
        let _ = tab.run_simulation(&backend);
        tab.error = Some("example error".into());
        for _ in 0..2 {
            let _ = ctx.run(input(), |ctx| {
                let _ = tab.draw(ctx, &backend);
            });
        }
    }

    #[test]
    fn empty_tab_draws_without_groups_or_methods() {
        let ctx = egui::Context::default();
        let backend = NullCraftBackend::new();
        let mut item = test_support::rare_item();
        item.mods.clear();
        let mut tab = CraftingTab::from_prefill(&item, &backend);
        assert!(tab.groups.is_empty());
        assert!(tab.methods.is_empty());
        tab.dirty = true;
        tab.simulator.status = "no simulation yet".into();
        let _ = ctx.run(input(), |ctx| {
            let _ = tab.draw(ctx, &backend);
        });
        let _ = ctx.run(input(), |ctx| {
            let _ = tab.draw(ctx, &backend);
        });
    }

    #[test]
    fn rarity_check_uses_exilium_data_is_craftable() {
        let mut item = test_support::magic_item();
        item.rarity = Rarity::Unique;
        assert!(!is_eligible(&item));
        item.rarity = Rarity::Magic;
        assert!(is_eligible(&item));
        assert_eq!(StatReqView::new("life", None).stat, "life");
    }
}
