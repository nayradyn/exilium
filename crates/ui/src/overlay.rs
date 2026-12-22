//! Overlay window flags: transparent, always-on-top, borderless pinned mode.
//!
//! `eframe`/`egui` exposes window attributes through [`ViewportBuilder`] at
//! startup and [`ViewportCommand`] at runtime. [`OverlayWindowFlags`] captures
//! the exact set the overlay uses so the app shell can diff and apply them
//! when the window state changes (normal price check vs. sticky/pinned mode
//! toggled by Ctrl+Alt+D).

use egui::{ViewportBuilder, ViewportCommand, WindowLevel};

use crate::app::WindowState;

/// Window attributes for the overlay. `transparent` is always on (the panel
/// background is semi-transparent); `always_on_top` / `decorations` /
/// `taskbar` change between normal and pinned (sticky) mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OverlayWindowFlags {
    pub transparent: bool,
    pub always_on_top: bool,
    pub decorations: bool,
    pub resizable: bool,
    pub taskbar: bool,
}

impl Default for OverlayWindowFlags {
    fn default() -> Self {
        Self::overlay()
    }
}

impl OverlayWindowFlags {
    /// Normal overlay window: transparent, decorated, not pinned, visible in
    /// the taskbar so it can be found if hidden behind the game.
    pub const fn overlay() -> Self {
        Self {
            transparent: true,
            always_on_top: false,
            decorations: true,
            resizable: true,
            taskbar: true,
        }
    }

    /// Sticky / pinned overlay (Ctrl+Alt+D): always on top, no decorations, no
    /// taskbar entry — the game keeps focus, the panel floats above it.
    pub const fn pinned() -> Self {
        Self {
            transparent: true,
            always_on_top: true,
            decorations: false,
            resizable: true,
            taskbar: false,
        }
    }

    /// Flags for a given window state.
    pub fn for_state(state: WindowState) -> Self {
        if state == WindowState::Sticky {
            Self::pinned()
        } else {
            Self::overlay()
        }
    }

    /// Stamp these flags onto the initial viewport builder.
    pub fn apply(self, builder: ViewportBuilder) -> ViewportBuilder {
        let builder = builder
            .with_title("Exiled Exchange RS")
            .with_inner_size([640.0, 480.0])
            .with_min_inner_size([380.0, 240.0])
            .with_transparent(self.transparent)
            .with_decorations(self.decorations)
            .with_resizable(self.resizable)
            .with_taskbar(self.taskbar);
        if self.always_on_top {
            builder.with_always_on_top()
        } else {
            builder
        }
    }

    /// Runtime viewport commands to move a live window from `self` to `next`.
    /// Transparency is fixed at window creation and cannot be changed here.
    pub fn transition_commands(self, next: Self) -> Vec<ViewportCommand> {
        let mut commands = Vec::new();
        if self.always_on_top != next.always_on_top {
            commands.push(ViewportCommand::WindowLevel(if next.always_on_top {
                WindowLevel::AlwaysOnTop
            } else {
                WindowLevel::Normal
            }));
        }
        if self.decorations != next.decorations {
            commands.push(ViewportCommand::Decorations(next.decorations));
        }
        if self.resizable != next.resizable {
            commands.push(ViewportCommand::Resizable(next.resizable));
        }
        commands
    }
}

/// eframe options for the overlay: transparent, custom viewport, not centered.
pub fn native_options(flags: OverlayWindowFlags) -> eframe::NativeOptions {
    eframe::NativeOptions {
        viewport: flags.apply(ViewportBuilder::default()),
        centered: false,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pinned_flags_are_always_on_top_and_borderless() {
        let pinned = OverlayWindowFlags::pinned();
        assert!(pinned.always_on_top);
        assert!(!pinned.decorations);
        assert!(!pinned.taskbar);
        assert!(pinned.transparent);
        assert!(pinned.resizable);
    }

    #[test]
    fn normal_overlay_is_decorated_and_not_pinned() {
        let overlay = OverlayWindowFlags::overlay();
        assert!(!overlay.always_on_top);
        assert!(overlay.decorations);
        assert!(overlay.taskbar);
        assert!(overlay.transparent);
    }

    #[test]
    fn state_selects_pinned_only_for_sticky() {
        assert!(OverlayWindowFlags::for_state(WindowState::Sticky).always_on_top);
        for state in [
            WindowState::Hidden,
            WindowState::PriceCheck,
            WindowState::Settings,
            WindowState::Crafting,
        ] {
            assert!(!OverlayWindowFlags::for_state(state).always_on_top, "{state:?}");
        }
    }

    #[test]
    fn transition_commands_flip_window_level_and_decorations() {
        let normal = OverlayWindowFlags::overlay();
        let pinned = OverlayWindowFlags::pinned();

        let to_pinned = normal.transition_commands(pinned);
        assert_eq!(to_pinned.len(), 2);
        assert!(matches!(
            to_pinned[0],
            ViewportCommand::WindowLevel(WindowLevel::AlwaysOnTop)
        ));
        assert!(matches!(to_pinned[1], ViewportCommand::Decorations(false)));

        let to_normal = pinned.transition_commands(normal);
        assert_eq!(to_normal.len(), 2);
        assert!(matches!(
            to_normal[0],
            ViewportCommand::WindowLevel(WindowLevel::Normal)
        ));
        assert!(matches!(to_normal[1], ViewportCommand::Decorations(true)));
    }

    #[test]
    fn identical_flags_emit_no_commands() {
        assert!(OverlayWindowFlags::pinned()
            .transition_commands(OverlayWindowFlags::pinned())
            .is_empty());
    }

    #[test]
    fn native_options_are_built_without_a_window() {
        let options = native_options(OverlayWindowFlags::overlay());
        assert!(!options.centered);
        let _ = native_options(OverlayWindowFlags::pinned());
    }
}
