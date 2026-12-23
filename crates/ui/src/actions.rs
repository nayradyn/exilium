//! Window-level intents returned by the drawing code and applied by the app
//! shell (keeps egui closures free of app-state borrowing).

/// A navigation/state request raised by a window's UI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UiAction {
    /// Hide the overlay (state -> `Hidden`).
    Close,
    /// Open the price-check window (state -> `PriceCheck`).
    ShowPriceCheck,
    /// Open the crafting tab (state -> `Crafting`; denied if not eligible).
    ShowCrafting,
    /// Open the settings window (state -> `Settings`).
    ShowSettings,
    /// Toggle the sticky/pinned overlay flag.
    ToggleSticky,
    /// Re-run the current trade search.
    Refresh,
    /// Open the watchlist / alerts window (state -> `Watchlist`).
    ShowWatchlist,
}

impl UiAction {
    pub fn label(&self) -> &'static str {
        match self {
            UiAction::Close => "Close",
            UiAction::ShowPriceCheck => "Price check",
            UiAction::ShowCrafting => "Crafting",
            UiAction::ShowSettings => "Settings",
            UiAction::ToggleSticky => "Sticky",
            UiAction::Refresh => "Refresh",
            UiAction::ShowWatchlist => "Watchlist",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn actions_have_labels() {
        assert_eq!(UiAction::Close.label(), "Close");
        assert_ne!(UiAction::ShowPriceCheck, UiAction::ToggleSticky);
    }
}
