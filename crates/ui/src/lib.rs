//! exilium-ui — egui overlay UI for Exilium.
//!
//! Windowing (price check, crafting tab, widgets strip, settings) is drawn
//! against the facade traits in [`facade`]; this crate never talks to the
//! network, the trade site or the game directly.
//!
//! Cargo features:
//! * `crafting` — compiles the Crafting tab ([`crafting`]) and turns on
//!   [`crafting_tab_visible`]; off by default.

pub mod actions;
pub mod app;
pub mod charts;
pub mod chrome;
#[cfg(feature = "crafting")]
pub mod crafting;
pub mod design;
pub mod facade;
pub mod hotkeys;
pub mod icons;
pub mod overlay;
pub mod poe_icons;
pub mod price_check;
pub mod settings;
pub mod shell;
#[cfg(test)]
pub mod test_support;
pub mod trade_worker;
#[cfg(feature = "crafting")]
pub mod views_craft;
pub mod views_price;
pub mod views_watch;
pub mod watchlist;
pub mod widgets;

pub use actions::UiAction;
pub use poe_icons::{coin, orb, price_with_orb, texture as currency_texture, AtlasSource, Currency};
pub use app::{ExchangeApp, WindowState};
pub use chrome::{ChromeAction, StatusKind};
pub use design::{
    apply as apply_theme, caps, format_price, muted, price_text, role_text, strong, title, TextRole,
    Tokens,
};
pub use facade::{
    BucketView, CalcRequest, CalcResultView, CalcView, ChangeView, CraftBackend, GameBackend,
    HistoryPoint, ItemState, ListingStatus, ListingView, MethodParams, NullCraftBackend,
    NullGameBackend, NullTradeBackend, ReqGroupView, ReqKind, SimResultView, SimSpec, StatReqView,
    TradeBackend, UiError,
};
pub use hotkeys::{HotkeyAction, HotkeyBinding, HotkeyCombo};
pub use icons::{icon_button, icon_label, Icon};
pub use overlay::OverlayWindowFlags;
pub use price_check::{PriceCheckModel, PriceCheckWindow};
pub use settings::{QueryPrefs, SettingsModel, SettingsWindow, ThemePref};
pub use shell::{
    render_shell, render_status, render_title_slot, ContentLayout, ShellState, StatusSpec,
    TitleSpec, View,
};
pub use trade_worker::{TradeEvent, TradeWorker};
pub use views_price::{
    draw_item, draw_price, friendly_stat, group_mods, item_card, item_detail, listing_table,
    prefers_reduced_motion, row_index, set_reduced_motion, socket_letters, sorted, PriceViewState,
};
pub use views_watch::{
    apply_combo_change, commands, draw_settings, draw_watch, move_highlight, palette_draw, pick,
    scroll_target, set_field, PaletteCommand, PaletteState, SettingField, SettingsViewState,
    TwoStep, WatchIntent, WatchViewState,
};
pub use watchlist::{Alert, WatchItem, WatchlistModel, WatchlistWindow};
pub use widgets::WidgetsOverlay;

/// Should the price-check overlay offer the **Crafting** tab for this item?
///
/// True only when the crate was built with the `crafting` feature **and** the
/// item is Magic or Rare (the rarities PoE2 crafting currency applies to).
/// Without the feature the crafting module is not even compiled in.
pub fn crafting_tab_visible(item: &exilium_data::Item) -> bool {
    #[cfg(feature = "crafting")]
    {
        crafting::is_eligible(item)
    }
    #[cfg(not(feature = "crafting"))]
    {
        let _ = item;
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crafting_tab_is_feature_gated() {
        let rare = test_support::rare_item();
        let magic = test_support::magic_item();
        let normal = test_support::normal_item();
        let unique = test_support::unique_item();

        #[cfg(feature = "crafting")]
        {
            assert!(crafting_tab_visible(&rare));
            assert!(crafting_tab_visible(&magic));
        }
        #[cfg(not(feature = "crafting"))]
        {
            assert!(!crafting_tab_visible(&rare));
            assert!(!crafting_tab_visible(&magic));
        }
        assert!(!crafting_tab_visible(&normal));
        assert!(!crafting_tab_visible(&unique));
    }
}
