//! Theme tokens — issue #20: semantic blue roles, dark first, light available.
//!
//! Raw hex lives only in this file; every component consumes roles
//! (`ThemeTokens` fields), never hex values. `ThemeMode` is UI-only state
//! held by `AppView` (issue #20 item 3); persistence lands with the
//! interaction-contracts step (item 7).

use gpui_kit::{rgb, rgba, Rgba};

/// UI-only palette state (issue #20 item 3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ThemeMode {
    #[default]
    Dark,
    Light,
}

/// Semantic color roles. Constructed per render — a handful of f32 packs.
#[derive(Debug, Clone, Copy)]
pub struct ThemeTokens {
    pub bg: Rgba,
    pub surface: Rgba,
    pub sidebar: Rgba,
    pub surface_hover: Rgba,
    pub border: Rgba,
    pub text: Rgba,
    pub text_muted: Rgba,
    /// Primary action / accent (blue, issue #20).
    pub primary: Rgba,
    // Hover/active/soft-selection/focus roles are consumed by the
    // shell, sidebar, grid and inspector steps (issue #20 items 1/4/5/6).
    #[allow(dead_code)]
    pub primary_hover: Rgba,
    #[allow(dead_code)]
    pub primary_active: Rgba,
    pub on_primary: Rgba,
    /// Soft selection fill + its text (sidebar rows, selected cards).
    #[allow(dead_code)]
    pub selection_soft: Rgba,
    #[allow(dead_code)]
    pub selection_text: Rgba,
    #[allow(dead_code)]
    pub focus_ring: Rgba,
    pub error: Rgba,
    pub ok: Rgba,
    /// Modal overlay scrim.
    pub scrim: Rgba,
}

impl ThemeTokens {
    /// Dark palette (issue #20 item 2): neutral graphite/zinc surfaces
    /// with the blue accent kept for actions and selection. Chosen by
    /// the maintainer in the modern-palette review over a deep-navy
    /// candidate; brighter borders and muted text keep WCAG contrast.
    pub fn dark() -> Self {
        Self {
            bg: rgb(0x0a0a0b),
            surface: rgb(0x141417),
            sidebar: rgb(0x0e0e10),
            surface_hover: rgb(0x1c1c1f),
            border: rgb(0x2a2a30),
            text: rgb(0xfafafa),
            text_muted: rgb(0xa1a1aa),
            primary: rgb(0x2563eb),
            primary_hover: rgb(0x1d4ed8),
            primary_active: rgb(0x1e40af),
            on_primary: rgb(0xffffff),
            selection_soft: rgb(0x1c2b45),
            selection_text: rgb(0xbfdbfe),
            focus_ring: rgb(0x60a5fa),
            error: rgb(0xf87171),
            ok: rgb(0x4ade80),
            scrim: rgba(0x000000aa),
        }
    }

    /// Light starter palette (issue #20 item 2). `ok` uses green-800:
    /// green-600 fails 4.5:1 on white (see contrast tests).
    pub fn light() -> Self {
        Self {
            bg: rgb(0xf8fafc),
            surface: rgb(0xffffff),
            sidebar: rgb(0xf1f5f9),
            surface_hover: rgb(0xe2e8f0),
            border: rgb(0xe2e8f0),
            text: rgb(0x0f172a),
            text_muted: rgb(0x5f6b7a),
            primary: rgb(0x2563eb),
            primary_hover: rgb(0x1d4ed8),
            primary_active: rgb(0x1e40af),
            on_primary: rgb(0xffffff),
            selection_soft: rgb(0xdbeafe),
            selection_text: rgb(0x1e3a8a),
            focus_ring: rgb(0x2563eb),
            error: rgb(0xdc2626),
            ok: rgb(0x15803d),
            scrim: rgba(0x000000aa),
        }
    }
}

pub fn tokens(mode: ThemeMode) -> ThemeTokens {
    match mode {
        ThemeMode::Dark => ThemeTokens::dark(),
        ThemeMode::Light => ThemeTokens::light(),
    }
}

/// Apply our semantic palette to GPUI Kit's global theme (issue #20
/// items 11/13). Kit components — the resize handles now, the Sidebar
/// and migrated controls next — paint from Kit's `ThemeColor`, whose
/// default mode is light; on our dark UI that drew a white divider.
/// Kit's docs require two steps: switching mode loads that mode's
/// registered colors, so the overrides go in a second update. The
/// mapping is curated (handles, sidebar, popovers, primary actions);
/// item 13 completes it for every control.
pub fn apply_kit_theme(mode: ThemeMode, cx: &mut gpui_kit::App) {
    use gpui_kit::component::theme::{Theme, ThemeMode as KitMode};

    let kit_mode = match mode {
        ThemeMode::Dark => KitMode::Dark,
        ThemeMode::Light => KitMode::Light,
    };
    Theme::change(kit_mode, None, cx);
    let t = tokens(mode);
    Theme::update(cx, |theme| {
        let c = &mut theme.colors;
        c.background = t.bg.into();
        c.foreground = t.text.into();
        c.border = t.border.into();
        c.drag_border = t.focus_ring.into();
        c.input = t.surface.into();
        c.ring = t.focus_ring.into();
        c.overlay = t.scrim.into();
        c.link = t.focus_ring.into();
        c.muted = t.surface_hover.into();
        c.muted_foreground = t.text_muted.into();
        c.accent = t.surface_hover.into();
        c.accent_foreground = t.text.into();
        c.secondary = t.surface_hover.into();
        c.secondary_foreground = t.text.into();
        c.secondary_hover = t.surface_hover.into();
        c.secondary_active = t.border.into();
        c.primary = t.primary.into();
        c.primary_foreground = t.on_primary.into();
        c.primary_hover = t.primary_hover.into();
        c.primary_active = t.primary_active.into();
        c.popover = t.surface.into();
        c.popover_foreground = t.text.into();
        c.selection = t.selection_soft.into();
        c.sidebar = t.sidebar.into();
        c.sidebar_foreground = t.text.into();
        // The shell's resize handle paints the divider; Kit Sidebar's
        // own right border would double it.
        c.sidebar_border = gpui_kit::Hsla::transparent_black();
        c.sidebar_accent = t.selection_soft.into();
        c.sidebar_accent_foreground = t.selection_text.into();
        c.sidebar_primary = t.primary.into();
        c.sidebar_primary_foreground = t.on_primary.into();
        // Item 13 mapping completion. Feedback fills take a readable
        // foreground: the dark palette's error/ok are light fills, so
        // they get dark text; the light palette's are dark fills and
        // keep white. Button_* and warning/info fields keep Kit's
        // defaults — they fall back to the mapped primary/danger/
        // success roles and the dark-mode load already suits them.
        let feedback_fg = match mode {
            ThemeMode::Dark => t.bg,
            ThemeMode::Light => t.on_primary,
        };
        c.danger = t.error.into();
        c.danger_hover = t.error.into();
        c.danger_active = t.error.into();
        c.danger_foreground = feedback_fg.into();
        c.success = t.ok.into();
        c.success_hover = t.ok.into();
        c.success_active = t.ok.into();
        c.success_foreground = feedback_fg.into();
        c.caret = t.focus_ring.into();
        c.list_hover = t.surface_hover.into();
        c.list_active = t.selection_soft.into();
        c.list_active_border = t.border.into();
    });
}

// Design scales (issue #20 item 2). Consumed by the layout steps
// (items 1/4/5/6); defined here so all layout work shares one scale.
#[allow(dead_code)]
pub const SPACE_1: f32 = 4.0;
#[allow(dead_code)]
pub const SPACE_2: f32 = 8.0;
#[allow(dead_code)]
pub const SPACE_3: f32 = 12.0;
#[allow(dead_code)]
pub const SPACE_4: f32 = 16.0;
#[allow(dead_code)]
pub const SPACE_5: f32 = 24.0;
#[allow(dead_code)]
pub const SPACE_6: f32 = 32.0;

#[allow(dead_code)]
pub const RADIUS_SM: f32 = 6.0;
#[allow(dead_code)]
pub const RADIUS_MD: f32 = 10.0;
#[allow(dead_code)]
pub const RADIUS_LG: f32 = 14.0;

#[allow(dead_code)]
pub const TEXT_XS: f32 = 12.0;
#[allow(dead_code)]
pub const TEXT_SM: f32 = 14.0;
#[allow(dead_code)]
pub const TEXT_BASE: f32 = 16.0;
#[allow(dead_code)]
pub const TEXT_LG: f32 = 20.0;
#[allow(dead_code)]
pub const TEXT_XL: f32 = 24.0;

#[cfg(test)]
mod tests {
    use super::*;

    fn linear(c: f32) -> f32 {
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    }

    fn luminance(c: Rgba) -> f32 {
        0.2126 * linear(c.r) + 0.7152 * linear(c.g) + 0.0722 * linear(c.b)
    }

    fn contrast(a: Rgba, b: Rgba) -> f32 {
        let la = luminance(a);
        let lb = luminance(b);
        let (hi, lo) = if la > lb { (la, lb) } else { (lb, la) };
        (hi + 0.05) / (lo + 0.05)
    }

    fn assert_text_pair(fg: Rgba, bg: Rgba, what: &str) {
        let ratio = contrast(fg, bg);
        assert!(
            ratio >= 4.5,
            "{what}: contrast {ratio:.2} below WCAG 4.5:1 for normal text"
        );
    }

    fn assert_text_pairs(t: &ThemeTokens, mode: &str) {
        for (fg, bg, what) in [
            (t.text, t.bg, "text/bg"),
            (t.text, t.surface, "text/surface"),
            (t.text, t.sidebar, "text/sidebar"),
            (t.text_muted, t.bg, "muted/bg"),
            (t.text_muted, t.surface, "muted/surface"),
            (t.text_muted, t.sidebar, "muted/sidebar"),
            (t.on_primary, t.primary, "on-primary/primary"),
            (t.on_primary, t.primary_hover, "on-primary/primary-hover"),
            (
                t.selection_text,
                t.selection_soft,
                "selection-text/selection-soft",
            ),
            (t.error, t.surface, "error/surface"),
            (t.ok, t.surface, "ok/surface"),
        ] {
            assert_text_pair(fg, bg, &format!("{mode} {what}"));
        }
    }

    #[test]
    fn dark_text_pairs_meet_4_5() {
        assert_text_pairs(&ThemeTokens::dark(), "dark");
    }

    #[test]
    fn light_text_pairs_meet_4_5() {
        assert_text_pairs(&ThemeTokens::light(), "light");
    }

    #[test]
    fn meaningful_indicators_meet_3_1() {
        // Focus ring and primary fills are meaningful non-text indicators
        // (WCAG 1.4.11). The subtle 1px division border is decorative
        // and intentionally below 3:1 — it is not needed to identify
        // a component.
        for (t, mode) in [
            (ThemeTokens::dark(), "dark"),
            (ThemeTokens::light(), "light"),
        ] {
            for (fg, bg, what) in [
                (t.focus_ring, t.bg, "focus-ring/bg"),
                (t.focus_ring, t.surface, "focus-ring/surface"),
                (t.primary, t.bg, "primary/bg"),
                (t.primary, t.surface, "primary/surface"),
            ] {
                let ratio = contrast(fg, bg);
                assert!(
                    ratio >= 3.0,
                    "{mode} {what}: contrast {ratio:.2} below WCAG 3:1"
                );
            }
        }
    }
}
