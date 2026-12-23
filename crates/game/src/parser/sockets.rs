//! Socket-string parsing.
//!
//! PoE1-style: `R-G-B R` — hyphen links sockets inside a group, whitespace starts
//! a new group. PoE2-style: `S S` — space-separated generic sockets (runes /
//! soul cores go into `S` sockets; colour is reported as White with
//! `meta = Some("socket")`).

use exilium_data::{Socket, SocketColor, SocketGroup};

pub fn parse_sockets(spec: &str) -> SocketGroup {
    let mut groups = Vec::new();
    for token in spec.split_whitespace() {
        let mut group = Vec::new();
        for ch in token.chars() {
            let (color, meta) = match ch.to_ascii_uppercase() {
                'R' => (SocketColor::Red, None),
                'G' => (SocketColor::Green, None),
                'B' => (SocketColor::Blue, None),
                'W' => (SocketColor::White, None),
                'S' => (SocketColor::White, Some("socket".to_string())),
                // PoE2 rune / attribute socket glyph seen in some client builds.
                'D' => (SocketColor::White, Some("rune".to_string())),
                _ => continue, // '-' links, separators, stray punctuation
            };
            group.push(Socket { color, meta });
        }
        if !group.is_empty() {
            groups.push(group);
        }
    }
    groups
}
