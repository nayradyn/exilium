//! Integration tests for hotkeys, readers, and the data-driven offset table.

use std::collections::HashMap;
use std::str::FromStr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use exilium_game::hotkey::{
    default_backend, HotkeyConfig, HotkeyError, HotkeyRegistry, KeyCombo,
    ACTION_HIDEOUT, ACTION_PRICE_CHECK, ACTION_STICKY_PRICE_CHECK, ACTION_WIDGET_OVERLAY,
    ACTION_WIKI_LOOKUP,
};
use exilium_game::reader::offsets::OffsetTable;
use exilium_game::{ClipboardReader, GameError, GameReader, LocaleMap, NullReader};

fn combo(s: &str) -> KeyCombo {
    KeyCombo::from_str(s).unwrap()
}

fn fixture(name: &str) -> String {
    let path = format!(
        "{}/tests/fixtures/{}",
        env!("CARGO_MANIFEST_DIR"),
        name
    );
    std::fs::read_to_string(&path).unwrap()
}

// ---------------------------------------------------------------------------
// Hotkey registry
// ---------------------------------------------------------------------------

#[test]
fn combo_parse_and_canonical_display() {
    let c = combo("Ctrl+D");
    assert!(c.ctrl && !c.alt && !c.shift && !c.meta);
    assert_eq!(c.to_string(), "ctrl+d");

    let c = combo("Ctrl+Alt+D");
    assert!(c.ctrl && c.alt);
    assert_eq!(c.to_string(), "ctrl+alt+d");

    assert_eq!(combo("Alt+W").to_string(), "alt+w");
    assert_eq!(combo("Shift+Space").to_string(), "shift+space");
    assert_eq!(combo("F5").to_string(), "f5");
    // Synonyms / ordering / case-insensitivity.
    assert_eq!(combo("control + shift + win + F5").to_string(), "ctrl+shift+meta+f5");
    assert_eq!(combo("option+d").to_string(), "alt+d");
    assert_eq!(combo("super+space").to_string(), "meta+space");
    // Parsing is stable through Display.
    for s in ["ctrl+d", "ctrl+alt+d", "alt+w", "shift+space", "f5"] {
        assert_eq!(combo(s).to_string(), s);
    }
}

#[test]
fn combo_rejects_invalid_strings() {
    for bad in ["", "Hyper+D", "Ctrl+", "Ctrl+Ctrl", "Ctrl+Nope", "F13"] {
        assert!(
            matches!(KeyCombo::from_str(bad), Err(HotkeyError::InvalidCombo(_))),
            "expected invalid combo for {bad:?}"
        );
    }
}

#[test]
fn default_bindings_match_ee2_parity() {
    let reg = HotkeyRegistry::with_defaults();
    assert_eq!(reg.len(), 5);
    assert_eq!(
        reg.action_for(&combo("Ctrl+D")).as_deref(),
        Some(ACTION_PRICE_CHECK)
    );
    assert_eq!(
        reg.action_for(&combo("Ctrl+Alt+D")),
        Some(ACTION_STICKY_PRICE_CHECK)
    );
    assert_eq!(
        reg.action_for(&combo("Alt+W")),
        Some(ACTION_WIKI_LOOKUP)
    );
    assert_eq!(
        reg.action_for(&combo("Shift+Space")),
        Some(ACTION_WIDGET_OVERLAY)
    );
    assert_eq!(reg.action_for(&combo("F5")), Some(ACTION_HIDEOUT));
    assert_eq!(reg.dispatch(&combo("Ctrl+D")).as_deref(), Some(ACTION_PRICE_CHECK));
    // Dispatch is exact: plain D must not trigger Ctrl+D.
    assert_eq!(reg.dispatch(&combo("D")), None);
    // Ctrl+Shift+D is a different combo.
    assert_eq!(reg.dispatch(&combo("Ctrl+Shift+D")), None);
}

#[test]
fn duplicate_binding_is_rejected() {
    let mut reg = HotkeyRegistry::new();
    reg.bind(combo("Ctrl+D"), "price_check").unwrap();
    let err = reg.bind(combo("ctrl+d"), "other_action").unwrap_err();
    match err {
        HotkeyError::DuplicateBinding { combo: c, action } => {
            assert_eq!(c, combo("Ctrl+D"));
            assert_eq!(action, "price_check");
        }
        other => panic!("expected duplicate binding error, got {other:?}"),
    }
    // Original binding survives the failed bind.
    assert_eq!(reg.action_for(&combo("Ctrl+D")), Some("price_check"));
    assert_eq!(reg.len(), 1);
}

#[test]
fn from_bindings_rejects_duplicates_and_invalid() {
    let res = HotkeyRegistry::from_bindings(&[
        ("Ctrl+D", "a"),
        ("control+d", "b"),
    ]);
    assert!(matches!(
        res,
        Err(HotkeyError::DuplicateBinding { .. })
    ));
    let res = HotkeyRegistry::from_bindings(&[("Ctrl+Bogus", "a")]);
    assert!(matches!(res, Err(HotkeyError::InvalidCombo(_))));
}

#[test]
fn rebind_moves_action_preserving_others() {
    let mut reg = HotkeyRegistry::with_defaults();
    let moved = reg
        .rebind(&combo("Ctrl+D"), combo("Ctrl+Q"))
        .expect("rebind succeeds");
    assert_eq!(moved, ACTION_PRICE_CHECK);
    assert_eq!(reg.action_for(&combo("Ctrl+D")), None);
    assert_eq!(reg.action_for(&combo("Ctrl+Q")), Some(ACTION_PRICE_CHECK));
    assert_eq!(reg.len(), 5);

    // Rebinding onto an occupied combo fails and leaves both bindings intact.
    let err = reg
        .rebind(&combo("Ctrl+Q"), combo("F5"))
        .unwrap_err();
    assert!(matches!(err, HotkeyError::DuplicateBinding { .. }));
    assert_eq!(reg.action_for(&combo("Ctrl+Q")), Some(ACTION_PRICE_CHECK));
    assert_eq!(reg.action_for(&combo("F5")), Some(ACTION_HIDEOUT));

    // Rebinding an unbound combo fails.
    let err = reg
        .rebind(&combo("Ctrl+J"), combo("Ctrl+K"))
        .unwrap_err();
    assert!(matches!(err, HotkeyError::UnknownBinding(_)));

    // Rebinding a combo onto itself is a no-op that returns the action.
    let same = reg.rebind(&combo("F5"), combo("F5")).unwrap();
    assert_eq!(same, ACTION_HIDEOUT);
}

#[test]
fn unbind_and_bind_or_replace() {
    let mut reg = HotkeyRegistry::with_defaults();
    assert_eq!(reg.unbind(&combo("Alt+W")).as_deref(), Some(ACTION_WIKI_LOOKUP));
    assert_eq!(reg.unbind(&combo("Alt+W")), None);
    assert_eq!(reg.len(), 4);

    reg.bind_or_replace(combo("F5"), "custom_action");
    assert_eq!(reg.action_for(&combo("F5")), Some("custom_action"));
    assert_eq!(reg.len(), 4);
}

#[test]
fn config_json_roundtrip_and_validation() {
    let reg = HotkeyRegistry::with_defaults();
    let config = reg.to_config();
    let json = serde_json::to_string_pretty(&config).unwrap();
    assert!(json.contains("\"ctrl+d\""));
    assert!(json.contains("\"sticky_price_check\""));
    assert!(json.contains("\"version\": 1"));

    let parsed: HotkeyConfig = serde_json::from_str(&json).unwrap();
    let back = HotkeyRegistry::from_config(parsed).unwrap();
    assert_eq!(back.len(), reg.len());
    assert_eq!(
        back.action_for(&combo("Ctrl+Alt+D")),
        Some(ACTION_STICKY_PRICE_CHECK)
    );

    // Duplicate combos in a hand-edited config are rejected.
    let bad = r#"{"version":1,"bindings":[
        {"combo":"ctrl+d","action":"a"},
        {"combo":"control+d","action":"b"}
    ]}"#;
    let cfg: HotkeyConfig = serde_json::from_str(bad).unwrap();
    assert!(matches!(
        HotkeyRegistry::from_config(cfg),
        Err(HotkeyError::DuplicateBinding { .. })
    ));

    // Unknown config version is rejected.
    let old = r#"{"version":0,"bindings":[]}"#;
    let cfg: HotkeyConfig = serde_json::from_str(old).unwrap();
    assert!(matches!(
        HotkeyRegistry::from_config(cfg),
        Err(HotkeyError::Config(_))
    ));

    // Invalid combo string in config surfaces as a JSON error.
    let invalid = r#"{"version":1,"bindings":[{"combo":"Ctrl+Nope","action":"a"}]}"#;
    assert!(serde_json::from_str::<HotkeyConfig>(invalid).is_err());
}

#[test]
fn registry_save_and_load_file() {
    let mut reg = HotkeyRegistry::with_defaults();
    reg.rebind(&combo("Ctrl+D"), combo("Ctrl+E")).unwrap();

    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let path = std::env::temp_dir().join(format!(
        "exilium-game-hotkeys-{}-{}.json",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    reg.save(&path).unwrap();
    let loaded = HotkeyRegistry::load(&path).unwrap();
    let _ = std::fs::remove_file(&path);

    assert_eq!(loaded.len(), reg.len());
    assert_eq!(loaded.action_for(&combo("Ctrl+E")), Some(ACTION_PRICE_CHECK));
    assert_eq!(loaded.action_for(&combo("Ctrl+D")), None);
    assert_eq!(loaded.action_for(&combo("F5")), Some(ACTION_HIDEOUT));
}

#[test]
fn backend_factory_and_stub_when_rdev_disabled() {
    let mut backend = default_backend();
    #[cfg(not(feature = "rdev-hotkeys"))]
    {
        use std::sync::mpsc;
        assert!(!backend.is_supported());
        let (tx, _rx) = mpsc::channel();
        let err = backend.start(HotkeyRegistry::with_defaults(), tx).unwrap_err();
        assert!(matches!(err, GameError::Unsupported(_)));
        assert!(err.to_string().contains("rdev-hotkeys"));
    }
    backend.stop();
}

// ---------------------------------------------------------------------------
// GameReader implementations
// ---------------------------------------------------------------------------

#[test]
fn null_reader_returns_nothing() {
    let reader = NullReader;
    assert!(reader.hovered_item().unwrap().is_none());
    assert!(!reader.game_window_present());
}

#[test]
fn clipboard_reader_handles_none_and_empty() {
    let none_reader = ClipboardReader::new(|| None);
    assert!(none_reader.hovered_item().unwrap().is_none());

    let empty_reader = ClipboardReader::from_text("   \n  ");
    assert!(empty_reader.hovered_item().unwrap().is_none());
    assert!(!none_reader.game_window_present());
}

#[test]
fn clipboard_reader_parses_fixture_and_uses_locale_map() {
    let mut locale = LocaleMap::new();
    locale.insert("to maximum life".into(), "life".into());

    let reader = ClipboardReader::from_text(fixture("rare_belt_ctrlc.txt")).with_locale_map(locale);
    let item = reader.hovered_item().unwrap().expect("item parsed");
    assert_eq!(item.base, "ornate_belt");
    assert_eq!(item.mods.len(), 4);
    assert_eq!(item.mods[0].stat, "life");
    assert!(item.flags.corrupted);
}

#[test]
fn clipboard_reader_rejects_trade_url_with_unsupported() {
    let reader = ClipboardReader::from_text(
        "https://www.pathofexile.com/trade2/search/poe2/Standard/abc123XYZ",
    );
    let err = reader.hovered_item().unwrap_err();
    assert!(matches!(err, GameError::Unsupported(_)));
    assert!(err.to_string().contains("trade search URL"));
}

#[test]
fn clipboard_reader_calls_source_per_query() {
    let calls = Arc::new(AtomicUsize::new(0));
    let calls_ref = calls.clone();
    let reader = ClipboardReader::new(move || {
        calls_ref.fetch_add(1, Ordering::SeqCst);
        Some(fixture("currency_exalted_ctrlc.txt"))
    });
    let first = reader.hovered_item().unwrap().unwrap();
    let second = reader.hovered_item().unwrap().unwrap();
    assert_eq!(first.rarity, exilium_data::Rarity::Currency);
    assert_eq!(first.base, "exalted_orb");
    assert_eq!(second.base, "exalted_orb");
    assert_eq!(calls.load(Ordering::SeqCst), 2);
}

// ---------------------------------------------------------------------------
// Data-driven pointer offsets (memory reader design)
// ---------------------------------------------------------------------------

const OFFSETS_JSON: &str = r#"{
  "game_version": "0.1.0-test",
  "entries": {
    "hovered_item_tooltip": {
      "module": "PathOfExile2.exe",
      "base_offset": 4096,
      "offsets": [16, 32],
      "final_offset": 8,
      "note": "synthetic pointer chain for tests"
    },
    "direct_field": {
      "module": "PathOfExile2.exe",
      "base_offset": 256,
      "offsets": [],
      "final_offset": 4
    }
  }
}"#;

#[test]
fn offset_table_resolves_pointer_chain() {
    let table = OffsetTable::from_json_str(OFFSETS_JSON).unwrap();
    assert_eq!(table.game_version, "0.1.0-test");
    let module_base: u64 = 0x1000_0000;
    let memory: HashMap<u64, u64> = HashMap::from([
        (0x1000_1000, 0x2000_0000),         // module_base + base_offset(0x1000)
        (0x2000_0010, 0x3000_0000),         // + 16 = 0x10
    ]);
    let mut reads = Vec::new();
    let addr = table
        .resolve("hovered_item_tooltip", module_base, &mut |a| {
            reads.push(a);
            memory.get(&a).copied().ok_or_else(|| "unmapped".to_string())
        })
        .unwrap();
    assert_eq!(reads, vec![0x1000_1000, 0x2000_0010]);
    // last pointer 0x3000_0000 + 32 (0x20) = 0x3000_0020; + final_offset 8 = 0x3000_0028
    assert_eq!(addr, 0x3000_0028);
}

#[test]
fn offset_table_handles_empty_chain_and_errors() {
    let table = OffsetTable::from_json_str(OFFSETS_JSON).unwrap();
    let mut reads = Vec::new();
    let addr = table
        .resolve("direct_field", 0x1000_0000, &mut |a| {
            reads.push(a);
            Ok(0u64)
        })
        .unwrap();
    assert!(reads.is_empty(), "no dereference steps for empty chain");
    assert_eq!(addr, 0x1000_0104); // base_offset 0x100 + final 4

    assert!(matches!(
        table.resolve("does_not_exist", 0, &mut |_| Ok(0)),
        Err(GameError::Unsupported(_))
    ));

    let err = table
        .resolve("hovered_item_tooltip", 0x1000_0000, &mut |_| Err("bad read".into()))
        .unwrap_err();
    assert!(matches!(err, GameError::Unsupported(_)));
    assert!(err.to_string().contains("bad read"));
}
