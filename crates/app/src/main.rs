//! `exilium` — Exilium binary: overlay GUI plus headless CLI helpers.
//!
//! ```text
//! exilium                          launch the overlay (needs a display)
//! exilium inspect <file|->         parse PoE2 item text (Ctrl+C clipboard dump) to JSON
//! exilium stats                    print the loaded game-data summary
//! exilium methods                  list the crafting methods known to exilium-craft
//! exilium craft <file|-> --method <name|id> [--seed N]
//!                             apply one crafting method in the emulator
//! exilium search <file|-> [--limit N] [--league L] [--currency C] [--status any|online|buyout]
//!                             live trade-site search for an item (cheapest first)
//! exilium config [path|show|init]  show / create the config file
//! exilium demo [--crafting]        open the overlay with sample data (screenshots/UI demo)
//! exilium version                  print version
//! ```

mod config;
mod craft_backend;
mod data;
mod game_backend;
mod trade_backend;

use std::io::Read;
use std::sync::Arc;

use config::AppConfig;
use craft_backend::CraftEngine;
use game_backend::PlatformGame;
use trade_backend::LiveTrade;

const VERSION: &str = env!("CARGO_PKG_VERSION");

const USAGE: &str = "\
exilium — Exilium (Path of Exile 2 price check + crafting)

USAGE:
  exilium                                  launch the overlay GUI
  exilium inspect <file|->                 parse item text to JSON (use - for stdin)
  exilium stats                            game-data summary
  exilium methods                          list crafting methods (exilium-craft registry)
  exilium craft <file|-> --method <m> [--seed N]
                                      apply a crafting method once (emulator)
  exilium search <file|-> [--limit N] [--league L] [--currency C] [--status any|online|buyout]
                                      live trade-site search (cheapest first)
  exilium config [path|show|init]          config file location / contents / create default
  exilium demo [--crafting]                open the overlay with sample data (no game needed)
  exilium version
";

fn main() -> std::process::ExitCode {
    use std::process::ExitCode;
    // Piping into `head`/`less` closes stdout early; the default SIGPIPE
    // handling keeps the CLI quiet instead of panicking on a broken pipe.
    #[cfg(unix)]
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cmd = args.first().map(String::as_str).unwrap_or("gui");

    let result = match cmd {
        "gui" | "" => run_gui(),
        "inspect" => cmd_inspect(args.get(1).map(String::as_str)),
        "stats" => cmd_stats(),
        "methods" => cmd_methods(),
        "craft" => cmd_craft(&args[1..]),
        "search" => cmd_search(&args[1..]),
        "config" => cmd_config(args.get(1).map(String::as_str)),
        "demo" => run_demo(
            args.iter().any(|a| a == "--crafting"),
            args.iter().any(|a| a == "--watchlist"),
        ),
        "version" | "--version" | "-V" => {
            println!("exilium {VERSION}");
            Ok(())
        }
        "help" | "--help" | "-h" => {
            println!("{USAGE}");
            Ok(())
        }
        other => Err(format!("unknown command `{other}`\n\n{USAGE}")),
    };

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}

fn read_input(path: Option<&str>) -> Result<String, String> {
    match path {
        None | Some("-") => {
            let mut text = String::new();
            std::io::stdin()
                .read_to_string(&mut text)
                .map_err(|e| format!("stdin: {e}"))?;
            Ok(text)
        }
        Some(path) => std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}")),
    }
}

fn parse_item(text: &str) -> Result<exilium_data::Item, String> {
    exilium_game::parse_clipboard(text, &exilium_game::parser::LocaleMap::new())
        .map_err(|e| format!("could not parse item text: {e}"))
}

fn cmd_inspect(path: Option<&str>) -> Result<(), String> {
    let text = read_input(path)?;
    let item = parse_item(&text)?;
    let json = serde_json::to_string_pretty(&item).map_err(|e| e.to_string())?;
    println!("{json}");
    Ok(())
}

fn cmd_stats() -> Result<(), String> {
    let data = data::load()?;
    println!("seeds: {}", data::seeds_dir()?.display());
    println!(
        "bases: {}  mods: {}  currencies: {}  locales: {}",
        data.bases.len(),
        data.mods.len(),
        data.currencies.len(),
        data.locales.len()
    );
    Ok(())
}

fn cmd_methods() -> Result<(), String> {
    let data = data::load()?;
    let engine = CraftEngine::new(data);
    for method in engine.registry().methods() {
        println!(
            "{:<26} {:<22} currency={:<22} {:?}\n    {}",
            method.id, method.name, method.currency, method.category, method.description
        );
    }
    Ok(())
}

fn cmd_craft(args: &[String]) -> Result<(), String> {
    let path = args.first().map(String::as_str);
    let mut method: Option<String> = None;
    let mut seed: Option<u64> = None;
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--method" | "-m" => {
                method = args.get(i + 1).cloned();
                i += 2;
            }
            "--seed" | "-s" => {
                seed = args.get(i + 1).and_then(|s| s.parse().ok());
                i += 2;
            }
            other => {
                if other.starts_with('-') && other != "-" {
                    return Err(format!("unknown flag `{other}`"));
                }
                i += 1;
            }
        }
    }
    let method = method.ok_or("missing --method <name|id>")?;
    let text = read_input(path)?;
    let item = parse_item(&text)?;

    let data = data::load()?;
    let engine = CraftEngine::new(data);
    let mut state = exilium_ui::facade::ItemState::new(item);
    let mut params = exilium_ui::facade::MethodParams::default();
    if let Some(seed) = seed {
        params.values.insert("seed".to_owned(), seed.to_string());
    }
    let changes = {
        use exilium_ui::facade::CraftBackend;
        engine
            .apply_method(&mut state, &method, &params)
            .map_err(|e| e.to_string())?
    };
    println!("method: {method}, revision: {}", state.revision);
    for change in &changes {
        println!("  {:<8} {} -> {}  ({})", change.field, change.before, change.after, change.summary);
    }
    let json = serde_json::to_string_pretty(&state.item).map_err(|e| e.to_string())?;
    println!("{json}");
    Ok(())
}

fn cmd_search(args: &[String]) -> Result<(), String> {
    let path = args.first().map(String::as_str);
    let cfg = AppConfig::load().unwrap_or_default();
    let mut limit: usize = cfg.trade_top_listings.max(1);
    let mut league = cfg.ui.league.clone();
    let mut currency = cfg.ui.price_currency.clone();
    let mut status = cfg.ui.seller_status;

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--limit" | "-l" => {
                limit = args
                    .get(i + 1)
                    .and_then(|s| s.parse().ok())
                    .ok_or("--limit needs a number")?;
                i += 2;
            }
            "--league" => {
                league = args.get(i + 1).cloned().ok_or("--league needs a value")?;
                i += 2;
            }
            "--currency" => {
                currency = args.get(i + 1).cloned().ok_or("--currency needs a value")?;
                i += 2;
            }
            "--status" => {
                status = match args.get(i + 1).map(String::as_str) {
                    Some("online") => exilium_data::SellerStatus::Online,
                    Some("buyout") | Some("instant") => exilium_data::SellerStatus::InstantBuyout,
                    Some("any") => exilium_data::SellerStatus::Any,
                    other => return Err(format!("unknown --status `{other:?}` (any|online|buyout)")),
                };
                i += 2;
            }
            other => {
                if other.starts_with('-') && other != "-" {
                    return Err(format!("unknown flag `{other}`"));
                }
                i += 1;
            }
        }
    }

    let text = read_input(path)?;
    let item = parse_item(&text)?;
    let mut query = exilium_data::TradeQuery::from_item(&item);
    query.league = league.clone();
    query.price_currency = currency;
    query.status = status;

    let rates = exilium_trade::Rates::new(
        cfg.chaos_per_exalted.unwrap_or(0.0),
        cfg.chaos_per_divine.unwrap_or(0.0),
    );
    let trade = LiveTrade::new(limit, rates);
    let (query, dropped) = trade_backend::normalize_query(&query);
    if !dropped.is_empty() {
        println!(
            "note: no trade-site stat id for: {} (filters dropped)",
            dropped.join(", ")
        );
    }
    let listings = trade.search_listings(&query).map_err(|e| e.to_string())?;

    println!(
        "{} listing(s) for {} in {} (cheapest first, limit {limit})",
        listings.len(),
        item.base,
        query.league
    );
    println!(
        "{:<10} {:<10} {:<20} {:<8} {}",
        "price", "currency", "seller", "status", "item"
    );
    for listing in &listings {
        let view = trade_backend::listing_to_view(listing);
        let item_name = if view.item_name.is_empty() {
            "?"
        } else {
            view.item_name.as_str()
        };
        println!(
            "{:<10} {:<10} {:<20} {:<8} {}",
            view.price,
            view.currency,
            view.seller,
            view.status.label(),
            item_name,
        );
    }
    if let Some(first) = listings.first() {
        if let Some(whisper) = &first.whisper {
            println!("\nwhisper (first listing): {whisper}");
        }
    }
    if let Some(best) = exilium_trade::cheapest(&listings, &trade.rates()) {
        if let Some(chaos) = exilium_trade::listing_chaos_price(best, &trade.rates()) {
            if chaos > 0.0 {
                println!("cheapest ≈ {chaos:.1} chaos-equivalent");
            } else {
                println!(
                    "note: set chaos_per_exalted / chaos_per_divine in config.json to get chaos-equivalent prices"
                );
            }
        }
    }
    Ok(())
}

fn cmd_config(sub: Option<&str>) -> Result<(), String> {
    match sub.unwrap_or("show") {
        "path" => {
            println!("{}", AppConfig::config_path().display());
            Ok(())
        }
        "show" => {
            let cfg = AppConfig::load().map_err(|e| e.to_string())?;
            println!("{}", serde_json::to_string_pretty(&cfg).map_err(|e| e.to_string())?);
            Ok(())
        }
        "init" => {
            let path = AppConfig::config_path();
            if path.exists() {
                println!("config already exists at {}", path.display());
                return Ok(());
            }
            AppConfig::default().save().map_err(|e| e.to_string())?;
            println!("wrote default config to {}", path.display());
            Ok(())
        }
        other => Err(format!("unknown config subcommand `{other}` (path|show|init)")),
    }
}

fn watchlist_path() -> std::path::PathBuf {
    AppConfig::config_dir().join("watchlist.json")
}

fn load_watchlist() -> exilium_ui::WatchlistModel {
    let path = watchlist_path();
    match std::fs::read_to_string(&path) {
        Ok(text) => serde_json::from_str(&text).unwrap_or_default(),
        Err(_) => exilium_ui::WatchlistModel::new(),
    }
}

fn save_watchlist(model: &exilium_ui::WatchlistModel) {
    let path = watchlist_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_string_pretty(model) {
        let _ = std::fs::write(&path, json);
    }
}

fn run_gui() -> Result<(), String> {
    let cfg = AppConfig::load().unwrap_or_default();
    let data = data::load()?;

    let craft = CraftEngine::new(Arc::clone(&data));
    let game = PlatformGame::clipboard();

    // Global hotkeys are best-effort: without the rdev backend the overlay
    // still reacts to in-window key presses.
    let registry = exilium_game::hotkey::HotkeyRegistry::with_defaults();
    if let Err(err) = game.start_hotkey_listener(registry) {
        eprintln!("note: {err}");
    }

    let rates = exilium_trade::Rates::new(
        cfg.chaos_per_exalted.unwrap_or(0.0),
        cfg.chaos_per_divine.unwrap_or(0.0),
    );
    let trade = LiveTrade::new(cfg.trade_top_listings, rates);

    let app = exilium_ui::ExchangeApp::new(
        Arc::new(trade),
        Box::new(craft),
        Box::new(game),
        cfg.ui.clone(),
    )
    .with_watchlist(load_watchlist())
    .with_watchlist_persist(Box::new(save_watchlist));
    exilium_ui::app::run_native(app).map_err(|e| format!("gui error: {e}"))
}

/// Demo mode: open the overlay with a sample item and mock listings, no game or
/// network required. Used for screenshots and manual UI checks.
fn run_demo(open_crafting: bool, open_watchlist: bool) -> Result<(), String> {
    let data = data::load()?;
    let settings = AppConfig::load().unwrap_or_default().ui;

    let demo_item = exilium_data::Item {
        base: "ornate_belt".into(),
        ilvl: 80,
        rarity: exilium_data::Rarity::Rare,
        quality: 20,
        sockets: vec![],
        mods: vec![
            exilium_data::ModRoll {
                stat: "to_maximum_life".into(),
                value: 92.0,
                tier: Some(2),
                name: Some("of the Whale".into()),
                crafted: false,
            },
            exilium_data::ModRoll {
                stat: "to_fire_resistance".into(),
                value: 38.0,
                tier: Some(2),
                name: Some("of the Furnace".into()),
                crafted: false,
            },
            exilium_data::ModRoll {
                stat: "to_cold_resistance".into(),
                value: 31.0,
                tier: Some(3),
                name: Some("of the Tundra".into()),
                crafted: false,
            },
            exilium_data::ModRoll {
                stat: "to_lightning_resistance".into(),
                value: 27.0,
                tier: Some(4),
                name: None,
                crafted: false,
            },
        ],
        flags: Default::default(),
        raw_text: None,
    };

    let mk = |id: &str, price: f64, cur: &str, seller: &str, status| {
        exilium_ui::facade::ListingView::new(id, price, cur, seller, status)
            .with_item_name("Ornate Belt")
            .with_ilvl(80)
            .with_whisper(format!(
                "@{seller} Hi, I would like to buy your Ornate Belt listed for {price} {cur} in Standard"
            ))
            .with_wiki("https://poe2db.tw/us/Ornate_Belt")
    };

    let listings = vec![
        mk("l1", 12.0, "exalted", "Nerissa", exilium_ui::facade::ListingStatus::Online),
        mk("l2", 15.0, "exalted", "Kalandra", exilium_ui::facade::ListingStatus::Afk),
        mk("l3", 2.0, "divine", "Weylin", exilium_ui::facade::ListingStatus::Online),
        mk("l4", 2.5, "divine", "Alchmist", exilium_ui::facade::ListingStatus::Online),
    ];

    let trade = exilium_ui::facade::NullTradeBackend::with_listings(listings);
    let game = exilium_ui::facade::NullGameBackend::new();
    let craft = CraftEngine::new(Arc::clone(&data));

    let mut app = exilium_ui::ExchangeApp::new(
        Arc::new(trade.clone()),
        Box::new(craft),
        Box::new(game),
        settings,
    );

    let prefs = app.settings.prefs();
    app.price.model.set_item(demo_item, &prefs);
    let _ = app.price.model.search(&trade);
    app.set_state(exilium_ui::WindowState::PriceCheck);

    if open_crafting {
        app.apply_actions(vec![exilium_ui::UiAction::ShowCrafting]);
        #[cfg(feature = "crafting")]
        if let Some(tab) = app.crafting.as_mut() {
            if let Some(idx) = tab.methods.iter().position(|m| m == "Exalted Orb") {
                tab.set_method(idx);
            }
            // Target a life roll above what the item has, so the demo shows a
            // real probability instead of "already satisfied".
            tab.set_filter_min(0, 0, Some(120.0));
            let _ = tab.recalculate(app.craft.as_ref());
        }
    }

    if open_watchlist {
        let prefs = app.settings.prefs();
        let item = app.price.model.item.clone().expect("demo item");
        app.watchlist.add_from_item(&item, &prefs, Some(3.0));
        app.watchlist.add_query(
            "Chaos Orb",
            exilium_data::TradeQuery::from_item(&exilium_data::Item {
                base: "chaos".into(),
                ilvl: 1,
                rarity: exilium_data::Rarity::Currency,
                quality: 0,
                sockets: vec![],
                mods: vec![],
                flags: Default::default(),
                raw_text: None,
            }),
            None,
        );
        let listings = app.price.model.listings.clone();
        if let Some(first_id) = app.watchlist.items.first().map(|w| w.id.clone()) {
            let _ = app.watchlist.apply_results(&first_id, &listings, "12:42 UTC");
        }
        app.set_state(exilium_ui::WindowState::Watchlist);
    }

    exilium_ui::app::run_native(app).map_err(|e| format!("gui error: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inspect_and_craft_cli_paths_work() {
        let fixture = include_str!("../../game/tests/fixtures/rare_belt_ctrlc.txt");
        let mut item = parse_item(fixture).unwrap();
        assert_eq!(item.rarity, exilium_data::Rarity::Rare);
        assert!(item.flags.corrupted, "fixture is a corrupted item");
        // Corrupted items reject currency; the parser keeps the flag, the
        // emulator enforces it. Clear it to exercise a normal slam.
        item.flags.corrupted = false;

        let data = data::load().unwrap();
        let engine = CraftEngine::new(data);
        let mut state = exilium_ui::facade::ItemState::new(item);
        {
            use exilium_ui::facade::CraftBackend;
            let changes = engine
                .apply_method(&mut state, "Exalted Orb", &exilium_ui::facade::MethodParams::default())
                .unwrap();
            assert!(!changes.is_empty());
        }
        assert_eq!(state.revision, 1);
    }
}
