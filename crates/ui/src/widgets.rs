//! Widgets overlay: a small quick-action strip toggled with Shift+Space, drawn
//! on top of the price-check overlay. Kept tiny so it works as a lightweight
//! alternative to the full panel when the user only wants wiki/sticky/settings.

use crate::actions::UiAction;

/// Visibility flag + renderer for the quick-action widget bar.
#[derive(Debug, Clone, Default)]
pub struct WidgetsOverlay {
    pub visible: bool,
}

impl WidgetsOverlay {
    pub fn new() -> Self {
        Self::default()
    }

    /// Toggle visibility (Shift+Space). Returns the new state.
    pub fn toggle(&mut self) -> bool {
        self.visible = !self.visible;
        self.visible
    }

    pub fn set_visible(&mut self, visible: bool) {
        self.visible = visible;
    }

    /// Draw the widget strip if visible. Returns navigation intents for the
    /// app shell.
    pub fn draw(&mut self, ctx: &egui::Context, wiki_url: Option<&str>) -> Vec<UiAction> {
        let mut actions = Vec::new();
        if !self.visible {
            return actions;
        }

        egui::Window::new("Exiled Exchange RS — Widgets")
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::RIGHT_TOP, [-8.0, 8.0])
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("Quick actions").small().strong());
                    if let Some(url) = wiki_url {
                        if ui.button("Wiki").on_hover_text(url).clicked() {
                            ctx.open_url(egui::OpenUrl::new_tab(url));
                        }
                    }
                    if ui.button("Sticky").clicked() {
                        actions.push(UiAction::ToggleSticky);
                    }
                    if ui.button("Settings").clicked() {
                        actions.push(UiAction::ShowSettings);
                    }
                    if ui.button("Price check").clicked() {
                        actions.push(UiAction::ShowPriceCheck);
                    }
                    if ui.small_button("hide").clicked() {
                        self.visible = false;
                    }
                });
            });
        actions
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input() -> egui::RawInput {
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1000.0, 700.0),
            )),
            ..Default::default()
        }
    }

    #[test]
    fn toggle_flips_visibility() {
        let mut widgets = WidgetsOverlay::new();
        assert!(!widgets.visible);
        assert!(widgets.toggle());
        assert!(widgets.visible);
        assert!(!widgets.toggle());
        assert!(!widgets.visible);
    }

    #[test]
    fn hidden_widgets_draw_nothing() {
        let ctx = egui::Context::default();
        let mut widgets = WidgetsOverlay::new();
        let mut actions = Vec::new();
        let _ = ctx.run(input(), |ctx| {
            actions = widgets.draw(ctx, Some("https://poe2db.tw/us/Ornate_Belt"));
        });
        assert!(actions.is_empty());
    }

    #[test]
    fn visible_widgets_draw_headlessly() {
        let ctx = egui::Context::default();
        let mut widgets = WidgetsOverlay::new();
        widgets.set_visible(true);
        for _ in 0..2 {
            let mut actions = Vec::new();
            let _ = ctx.run(input(), |ctx| {
                actions = widgets.draw(ctx, Some("https://poe2db.tw/us/Ornate_Belt"));
            });
            assert!(actions.is_empty());
        }
        let _ = ctx.run(input(), |ctx| {
            let _ = widgets.draw(ctx, None);
        });
    }
}
