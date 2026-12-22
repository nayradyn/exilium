//! `x2` — Exiled Exchange RS binary: overlay GUI plus headless CLI helpers.
//!
//! ```text
//! x2                          launch the overlay (needs a display)
//! x2 inspect <file|->         parse PoE2 item text (Ctrl+C clipboard dump) to JSON
//! x2 stats                    print the loaded game-data summary
//! x2 methods                  list the crafting methods known to x2-craft
//! x2 craft <file|-> --method <name|id> [--seed N]
//!                             apply one crafting method in the emulator
//! x2 search <file|-> [--limit N] [--league L] [--currency C] [--status any|online|buyout]
//!                             live trade-site search for an item (cheapest first)
//! x2 config [path|show|init]  show / create the config file
//! x2 version                  print version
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
x2 — Exiled Exchange RS (Path of Exile 2 price check + crafting)

USAGE:
  x2                                  launch the overlay GUI
  x2 inspect <file|->                 parse item text to JSON (use - for stdin)
  x2 stats                            game-data summary
  x2 methods                          list crafting methods (x2-craft registry)
  x2 craft <file|-> --method <m> [--seed N]
                                      apply a crafting method once (emulator)
  x2 search <file|-> [--limit N] [--league L] [--currency C] [--status any|online|buyout]
                                      live trade-site search (cheapest first)
  x2 config [path|show|init]          config file location / contents / create default
  x2 version
";

fn main() -> std::process::ExitCode {
    use std::process::ExitCode;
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
        "version" | "--version" | "-V" => {
            println!("x2 {VERSION}");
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

fn parse_item(text: &str) -> Result<x2_data::Item, String> {
    x2_game::parse_clipboard(text, &x2_game::parser::LocaleMap::new())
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
    let mut state = x2_ui::facade::ItemState::new(item);
    let mut params = x2_ui::facade::MethodParams::default();
    if let Some(seed) = seed {
        params.values.insert("seed".to_owned(), seed.to_string());
    }
    let changes = {
        use x2_ui::facade::CraftBackend;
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
                    Some("online") => x2_data::SellerStatus::Online,
                    Some("buyout") | Some("instant") => x2_data::SellerStatus::InstantBuyout,
                    Some("any") => x2_data::SellerStatus::Any,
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
    let mut query = x2_data::TradeQuery::from_item(&item);
    query.league = league.clone();
    query.price_currency = currency;
    query.status = status;

    let rates = x2_trade::Rates::new(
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
    if let Some(best) = x2_trade::cheapest(&listings, &trade.rates()) {
        if let Some(chaos) = x2_trade::listing_chaos_price(best, &trade.rates()) {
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

fn run_gui() -> Result<(), String> {
    let cfg = AppConfig::load().unwrap_or_default();
    let data = data::load()?;

    let craft = CraftEngine::new(Arc::clone(&data));
    let game = PlatformGame::clipboard();

    // Global hotkeys are best-effort: without the rdev backend the overlay
    // still reacts to in-window key presses.
    let registry = x2_game::hotkey::HotkeyRegistry::with_defaults();
    if let Err(err) = game.start_hotkey_listener(registry) {
        eprintln!("note: {err}");
    }

    let rates = x2_trade::Rates::new(
        cfg.chaos_per_exalted.unwrap_or(0.0),
        cfg.chaos_per_divine.unwrap_or(0.0),
    );
    let trade = LiveTrade::new(cfg.trade_top_listings, rates);

    let app = x2_ui::ExchangeApp::new(
        Box::new(trade),
        Box::new(craft),
        Box::new(game),
        cfg.ui.clone(),
    );
    x2_ui::app::run_native(app).map_err(|e| format!("gui error: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inspect_and_craft_cli_paths_work() {
        let fixture = include_str!("../../game/tests/fixtures/rare_belt_ctrlc.txt");
        let mut item = parse_item(fixture).unwrap();
        assert_eq!(item.rarity, x2_data::Rarity::Rare);
        assert!(item.flags.corrupted, "fixture is a corrupted item");
        // Corrupted items reject currency; the parser keeps the flag, the
        // emulator enforces it. Clear it to exercise a normal slam.
        item.flags.corrupted = false;

        let data = data::load().unwrap();
        let engine = CraftEngine::new(data);
        let mut state = x2_ui::facade::ItemState::new(item);
        {
            use x2_ui::facade::CraftBackend;
            let changes = engine
                .apply_method(&mut state, "Exalted Orb", &x2_ui::facade::MethodParams::default())
                .unwrap();
            assert!(!changes.is_empty());
        }
        assert_eq!(state.revision, 1);
    }
}
