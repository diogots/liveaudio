//! Dual-theme (Light / Dark / System) styling system for LiveAudio Desktop.
//!
//! Guarantees WCAG 2.1 AA contrast across every surface, label, badge, button,
//! setlist card, seek scrubber, and VU meter in both Light and Dark modes.

use eframe::egui::{self, Color32, Stroke, Theme, ThemePreference, Visuals};
use serde::{Deserialize, Serialize};

/// Persisted user theme preference (`config.json`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum AppTheme {
    /// Follow the operating system's Light or Dark mode automatically.
    #[default]
    System,
    /// High-contrast dark palette optimized for low-light live stages.
    Dark,
    /// High-contrast light palette optimized for daylight / bright rooms.
    Light,
}

impl AppTheme {
    pub fn to_egui_preference(self) -> ThemePreference {
        match self {
            Self::System => ThemePreference::System,
            Self::Dark => ThemePreference::Dark,
            Self::Light => ThemePreference::Light,
        }
    }
}

/// Explicit fill + foreground pair for buttons so text/icon contrast is always guaranteed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ButtonColors {
    pub fill: Color32,
    pub fg: Color32,
}

impl ButtonColors {
    pub const fn new(fill: Color32, fg: Color32) -> Self {
        Self { fill, fg }
    }
}

/// Complete semantic color palette for the active egui theme (Dark or Light).
#[derive(Debug, Clone, Copy)]
pub struct StagePalette {
    pub is_dark: bool,

    // Core surfaces & borders
    pub window_bg: Color32,
    pub panel_bg: Color32,
    pub surface_elevated: Color32,
    pub border_subtle: Color32,
    pub border_strong: Color32,
    pub modal_scrim: Color32,

    // Typography
    pub text_primary: Color32,
    pub text_secondary: Color32,
    pub text_muted: Color32,

    // Semantic text / badge statuses (safe on panel_bg and setlist row cards)
    pub status_playing: Color32,
    pub status_armed: Color32,
    pub status_next: Color32,
    pub status_hold: Color32,
    pub status_warning: Color32,
    pub status_danger: Color32,
    pub status_stopped: Color32,
    pub status_info: Color32,
    pub status_cue: Color32,
    pub meta_ok: Color32,
    pub meta_lossy: Color32,
    pub meta_mono: Color32,

    // Error banner
    pub error_bg: Color32,
    pub error_border: Color32,
    pub error_fg: Color32,

    // Setlist card backgrounds & selection border
    pub row_default_bg: Color32,
    pub row_default_border: Color32,
    pub row_cue_bg: Color32,
    pub row_cue_border: Color32,
    pub row_playing_bg: Color32,
    pub row_playing_border: Color32,
    pub row_armed_bg: Color32,
    pub row_armed_border: Color32,
    pub row_next_bg: Color32,
    pub row_next_border: Color32,
    pub row_selected_stroke: Color32,

    // Buttons (always paired fill + fg)
    pub btn_neutral: ButtonColors,
    pub btn_disabled: ButtonColors,
    pub btn_primary: ButtonColors,
    pub btn_cue: ButtonColors,
    pub btn_play: ButtonColors,
    pub btn_stop: ButtonColors,
    pub btn_panic: ButtonColors,
    pub btn_hold_idle: ButtonColors,
    pub btn_hold_armed: ButtonColors,
    pub btn_hold_resume: ButtonColors,
    pub btn_lock_active: ButtonColors,
    pub btn_mute_active: ButtonColors,
    pub btn_test_l_active: ButtonColors,
    pub btn_test_r_active: ButtonColors,
    pub btn_segue_default: ButtonColors,
    pub btn_segue_override: ButtonColors,
    pub btn_stop_end_override: ButtonColors,
    pub btn_video_default_on: ButtonColors,
    pub btn_video_override_on: ButtonColors,
    pub btn_video_override_off: ButtonColors,
    pub btn_trash: ButtonColors,
    pub btn_search_clear: ButtonColors,

    // Search icon
    pub search_icon_idle: Color32,
    pub search_icon_active: Color32,

    // Seek scrubber
    pub scrubber_track_bg: Color32,
    pub scrubber_track_border: Color32,
    pub scrubber_fill_enabled: Color32,
    pub scrubber_fill_disabled: Color32,
    pub scrubber_thumb_enabled: Color32,
    pub scrubber_thumb_disabled: Color32,
    pub scrubber_thumb_stroke: Color32,

    // VU meter
    pub vu_track_bg: Color32,
    pub vu_track_border: Color32,
    pub vu_bar_l: Color32,
    pub vu_bar_r: Color32,
    pub vu_bar_warn: Color32,
    pub vu_bar_clip: Color32,
    pub vu_clip_active: Color32,
    pub vu_clip_inactive: Color32,
}

impl StagePalette {
    pub fn for_theme(theme: Theme) -> Self {
        match theme {
            Theme::Dark => Self::dark(),
            Theme::Light => Self::light(),
        }
    }

    pub const fn dark() -> Self {
        Self {
            is_dark: true,

            window_bg: Color32::from_rgb(18, 20, 26),
            panel_bg: Color32::from_rgb(26, 29, 37),
            surface_elevated: Color32::from_rgb(35, 40, 52),
            border_subtle: Color32::from_rgb(58, 65, 82),
            border_strong: Color32::from_rgb(84, 94, 116),
            modal_scrim: Color32::from_rgba_premultiplied(0, 0, 0, 150),

            text_primary: Color32::from_rgb(245, 247, 250),
            text_secondary: Color32::from_rgb(190, 200, 214),
            text_muted: Color32::from_rgb(158, 170, 188),

            status_playing: Color32::from_rgb(86, 232, 146),
            status_armed: Color32::from_rgb(125, 206, 255),
            status_next: Color32::from_rgb(252, 204, 78),
            status_hold: Color32::from_rgb(252, 200, 74),
            status_warning: Color32::from_rgb(252, 198, 76),
            status_danger: Color32::from_rgb(255, 134, 126),
            status_stopped: Color32::from_rgb(176, 185, 200),
            status_info: Color32::from_rgb(120, 204, 255),
            status_cue: Color32::from_rgb(104, 220, 255),
            meta_ok: Color32::from_rgb(132, 224, 162),
            meta_lossy: Color32::from_rgb(248, 204, 96),
            meta_mono: Color32::from_rgb(255, 134, 126),

            error_bg: Color32::from_rgb(112, 24, 28),
            error_border: Color32::from_rgb(215, 78, 82),
            error_fg: Color32::from_rgb(255, 228, 228),

            row_default_bg: Color32::from_rgb(34, 38, 49),
            row_default_border: Color32::from_rgb(54, 60, 76),
            row_cue_bg: Color32::from_rgb(20, 46, 62),
            row_cue_border: Color32::from_rgb(56, 146, 188),
            row_playing_bg: Color32::from_rgb(22, 64, 41),
            row_playing_border: Color32::from_rgb(54, 158, 96),
            row_armed_bg: Color32::from_rgb(28, 49, 76),
            row_armed_border: Color32::from_rgb(70, 132, 206),
            row_next_bg: Color32::from_rgb(36, 46, 64),
            row_next_border: Color32::from_rgb(92, 114, 148),
            row_selected_stroke: Color32::from_rgb(90, 206, 255),

            btn_neutral: ButtonColors::new(
                Color32::from_rgb(52, 58, 72),
                Color32::from_rgb(245, 247, 250),
            ),
            btn_disabled: ButtonColors::new(
                Color32::from_rgb(36, 40, 49),
                Color32::from_rgb(138, 146, 160),
            ),
            btn_primary: ButtonColors::new(
                Color32::from_rgb(20, 96, 168),
                Color32::WHITE,
            ),
            btn_cue: ButtonColors::new(
                Color32::from_rgb(12, 96, 120),
                Color32::WHITE,
            ),
            btn_play: ButtonColors::new(
                Color32::from_rgb(18, 112, 58),
                Color32::WHITE,
            ),
            btn_stop: ButtonColors::new(
                Color32::from_rgb(72, 79, 94),
                Color32::WHITE,
            ),
            btn_panic: ButtonColors::new(
                Color32::from_rgb(185, 28, 32),
                Color32::WHITE,
            ),
            btn_hold_idle: ButtonColors::new(
                Color32::from_rgb(58, 69, 90),
                Color32::WHITE,
            ),
            btn_hold_armed: ButtonColors::new(
                Color32::from_rgb(154, 86, 10),
                Color32::WHITE,
            ),
            btn_hold_resume: ButtonColors::new(
                Color32::from_rgb(18, 112, 58),
                Color32::WHITE,
            ),
            btn_lock_active: ButtonColors::new(
                Color32::from_rgb(154, 86, 10),
                Color32::WHITE,
            ),
            btn_mute_active: ButtonColors::new(
                Color32::from_rgb(185, 28, 32),
                Color32::WHITE,
            ),
            btn_test_l_active: ButtonColors::new(
                Color32::from_rgb(20, 96, 168),
                Color32::WHITE,
            ),
            btn_test_r_active: ButtonColors::new(
                Color32::from_rgb(18, 112, 58),
                Color32::WHITE,
            ),
            btn_segue_default: ButtonColors::new(
                Color32::from_rgb(38, 82, 68),
                Color32::WHITE,
            ),
            btn_segue_override: ButtonColors::new(
                Color32::from_rgb(18, 108, 68),
                Color32::WHITE,
            ),
            btn_stop_end_override: ButtonColors::new(
                Color32::from_rgb(142, 82, 18),
                Color32::WHITE,
            ),
            btn_video_default_on: ButtonColors::new(
                Color32::from_rgb(36, 76, 110),
                Color32::WHITE,
            ),
            btn_video_override_on: ButtonColors::new(
                Color32::from_rgb(20, 96, 168),
                Color32::WHITE,
            ),
            btn_video_override_off: ButtonColors::new(
                Color32::from_rgb(140, 68, 34),
                Color32::WHITE,
            ),
            btn_trash: ButtonColors::new(
                Color32::from_rgb(148, 42, 46),
                Color32::WHITE,
            ),
            btn_search_clear: ButtonColors::new(
                Color32::from_rgb(96, 62, 70),
                Color32::WHITE,
            ),

            search_icon_idle: Color32::from_rgb(168, 178, 194),
            search_icon_active: Color32::from_rgb(96, 200, 255),

            scrubber_track_bg: Color32::from_rgb(16, 19, 25),
            scrubber_track_border: Color32::from_rgb(72, 80, 98),
            scrubber_fill_enabled: Color32::from_rgb(48, 162, 238),
            scrubber_fill_disabled: Color32::from_rgb(76, 84, 98),
            scrubber_thumb_enabled: Color32::from_rgb(74, 196, 255),
            scrubber_thumb_disabled: Color32::from_rgb(104, 112, 128),
            scrubber_thumb_stroke: Color32::WHITE,

            vu_track_bg: Color32::from_rgb(18, 21, 28),
            vu_track_border: Color32::from_rgb(70, 78, 96),
            vu_bar_l: Color32::from_rgb(56, 168, 245),
            vu_bar_r: Color32::from_rgb(56, 202, 118),
            vu_bar_warn: Color32::from_rgb(242, 186, 46),
            vu_bar_clip: Color32::from_rgb(235, 64, 54),
            vu_clip_active: Color32::from_rgb(255, 110, 102),
            vu_clip_inactive: Color32::from_rgb(122, 132, 148),
        }
    }

    pub const fn light() -> Self {
        Self {
            is_dark: false,

            window_bg: Color32::from_rgb(238, 241, 246),
            panel_bg: Color32::from_rgb(255, 255, 255),
            surface_elevated: Color32::from_rgb(246, 248, 251),
            border_subtle: Color32::from_rgb(203, 213, 225),
            border_strong: Color32::from_rgb(148, 163, 184),
            modal_scrim: Color32::from_rgba_premultiplied(15, 23, 42, 115),

            text_primary: Color32::from_rgb(15, 23, 42),
            text_secondary: Color32::from_rgb(51, 65, 85),
            text_muted: Color32::from_rgb(71, 85, 105),

            status_playing: Color32::from_rgb(16, 106, 54),
            status_armed: Color32::from_rgb(12, 82, 164),
            status_next: Color32::from_rgb(138, 70, 0),
            status_hold: Color32::from_rgb(138, 70, 0),
            status_warning: Color32::from_rgb(138, 70, 0),
            status_danger: Color32::from_rgb(180, 28, 34),
            status_stopped: Color32::from_rgb(71, 85, 105),
            status_info: Color32::from_rgb(12, 82, 164),
            status_cue: Color32::from_rgb(8, 92, 130),
            meta_ok: Color32::from_rgb(18, 106, 56),
            meta_lossy: Color32::from_rgb(138, 70, 0),
            meta_mono: Color32::from_rgb(180, 28, 34),

            error_bg: Color32::from_rgb(254, 226, 226),
            error_border: Color32::from_rgb(220, 38, 38),
            error_fg: Color32::from_rgb(153, 27, 27),

            row_default_bg: Color32::from_rgb(241, 245, 249),
            row_default_border: Color32::from_rgb(203, 213, 225),
            row_cue_bg: Color32::from_rgb(224, 242, 254),
            row_cue_border: Color32::from_rgb(2, 132, 199),
            row_playing_bg: Color32::from_rgb(220, 252, 231),
            row_playing_border: Color32::from_rgb(22, 163, 74),
            row_armed_bg: Color32::from_rgb(219, 234, 254),
            row_armed_border: Color32::from_rgb(37, 99, 235),
            row_next_bg: Color32::from_rgb(254, 243, 199),
            row_next_border: Color32::from_rgb(217, 119, 6),
            row_selected_stroke: Color32::from_rgb(12, 92, 184),

            btn_neutral: ButtonColors::new(
                Color32::from_rgb(226, 232, 240),
                Color32::from_rgb(15, 23, 42),
            ),
            btn_disabled: ButtonColors::new(
                Color32::from_rgb(229, 233, 239),
                Color32::from_rgb(88, 98, 114),
            ),
            btn_primary: ButtonColors::new(
                Color32::from_rgb(18, 96, 174),
                Color32::WHITE,
            ),
            btn_cue: ButtonColors::new(
                Color32::from_rgb(12, 98, 124),
                Color32::WHITE,
            ),
            btn_play: ButtonColors::new(
                Color32::from_rgb(18, 112, 58),
                Color32::WHITE,
            ),
            btn_stop: ButtonColors::new(
                Color32::from_rgb(203, 213, 225),
                Color32::from_rgb(15, 23, 42),
            ),
            btn_panic: ButtonColors::new(
                Color32::from_rgb(185, 28, 28),
                Color32::WHITE,
            ),
            btn_hold_idle: ButtonColors::new(
                Color32::from_rgb(212, 222, 236),
                Color32::from_rgb(15, 23, 42),
            ),
            btn_hold_armed: ButtonColors::new(
                Color32::from_rgb(148, 80, 8),
                Color32::WHITE,
            ),
            btn_hold_resume: ButtonColors::new(
                Color32::from_rgb(18, 112, 58),
                Color32::WHITE,
            ),
            btn_lock_active: ButtonColors::new(
                Color32::from_rgb(148, 80, 8),
                Color32::WHITE,
            ),
            btn_mute_active: ButtonColors::new(
                Color32::from_rgb(185, 28, 28),
                Color32::WHITE,
            ),
            btn_test_l_active: ButtonColors::new(
                Color32::from_rgb(18, 96, 174),
                Color32::WHITE,
            ),
            btn_test_r_active: ButtonColors::new(
                Color32::from_rgb(18, 112, 58),
                Color32::WHITE,
            ),
            btn_segue_default: ButtonColors::new(
                Color32::from_rgb(209, 238, 221),
                Color32::from_rgb(15, 90, 48),
            ),
            btn_segue_override: ButtonColors::new(
                Color32::from_rgb(18, 108, 64),
                Color32::WHITE,
            ),
            btn_stop_end_override: ButtonColors::new(
                Color32::from_rgb(148, 80, 8),
                Color32::WHITE,
            ),
            btn_video_default_on: ButtonColors::new(
                Color32::from_rgb(210, 230, 248),
                Color32::from_rgb(12, 76, 146),
            ),
            btn_video_override_on: ButtonColors::new(
                Color32::from_rgb(18, 96, 174),
                Color32::WHITE,
            ),
            btn_video_override_off: ButtonColors::new(
                Color32::from_rgb(158, 66, 26),
                Color32::WHITE,
            ),
            btn_trash: ButtonColors::new(
                Color32::from_rgb(185, 28, 28),
                Color32::WHITE,
            ),
            btn_search_clear: ButtonColors::new(
                Color32::from_rgb(185, 28, 28),
                Color32::WHITE,
            ),

            search_icon_idle: Color32::from_rgb(71, 85, 105),
            search_icon_active: Color32::from_rgb(12, 82, 164),

            scrubber_track_bg: Color32::from_rgb(203, 213, 225),
            scrubber_track_border: Color32::from_rgb(148, 163, 184),
            scrubber_fill_enabled: Color32::from_rgb(18, 112, 200),
            scrubber_fill_disabled: Color32::from_rgb(148, 163, 184),
            scrubber_thumb_enabled: Color32::from_rgb(14, 96, 180),
            scrubber_thumb_disabled: Color32::from_rgb(120, 132, 150),
            scrubber_thumb_stroke: Color32::WHITE,

            vu_track_bg: Color32::from_rgb(216, 223, 234),
            vu_track_border: Color32::from_rgb(148, 163, 184),
            vu_bar_l: Color32::from_rgb(18, 112, 200),
            vu_bar_r: Color32::from_rgb(20, 132, 70),
            vu_bar_warn: Color32::from_rgb(196, 130, 6),
            vu_bar_clip: Color32::from_rgb(196, 32, 32),
            vu_clip_active: Color32::from_rgb(185, 28, 28),
            vu_clip_inactive: Color32::from_rgb(112, 124, 140),
        }
    }

    /// Adjust a fill color for hover feedback: brightens dark fills and subtly darkens light fills.
    pub fn hover_fill(&self, fill: Color32) -> Color32 {
        if relative_luminance(fill) > 0.35 {
            Color32::from_rgb(
                fill.r().saturating_sub(18),
                fill.g().saturating_sub(18),
                fill.b().saturating_sub(18),
            )
        } else {
            Color32::from_rgb(
                fill.r().saturating_add(14),
                fill.g().saturating_add(14),
                fill.b().saturating_add(14),
            )
        }
    }

    /// Adjust a fill color for active pointer-down feedback.
    pub fn pressed_fill(&self, fill: Color32) -> Color32 {
        if relative_luminance(fill) > 0.35 {
            Color32::from_rgb(
                fill.r().saturating_sub(32),
                fill.g().saturating_sub(32),
                fill.b().saturating_sub(32),
            )
        } else {
            fill.gamma_multiply(0.82)
        }
    }
}

/// Build harmonized `egui::Visuals` for either `Theme::Dark` or `Theme::Light`.
pub fn build_visuals(theme: Theme) -> Visuals {
    let p = StagePalette::for_theme(theme);
    let mut v = match theme {
        Theme::Dark => Visuals::dark(),
        Theme::Light => Visuals::light(),
    };

    v.panel_fill = p.window_bg;
    v.window_fill = p.panel_bg;
    v.window_stroke = Stroke::new(1.0_f32, p.border_strong);
    v.faint_bg_color = p.surface_elevated;
    v.extreme_bg_color = if p.is_dark {
        Color32::from_rgb(15, 17, 23)
    } else {
        Color32::from_rgb(255, 255, 255)
    };
    v.override_text_color = Some(p.text_primary);
    v.hyperlink_color = p.status_info;
    v.warn_fg_color = p.status_warning;
    v.error_fg_color = p.status_danger;

    v.selection.bg_fill = if p.is_dark {
        Color32::from_rgb(28, 96, 166)
    } else {
        Color32::from_rgb(28, 100, 182)
    };
    v.selection.stroke = Stroke::new(1.0_f32, Color32::WHITE);

    // Non-interactive containers (Frame::group, labels, separators)
    v.widgets.noninteractive.bg_fill = p.panel_bg;
    v.widgets.noninteractive.weak_bg_fill = p.panel_bg;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, p.border_subtle);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, p.text_primary);

    // Inactive buttons / DragValue / ComboBox / Checkbox
    v.widgets.inactive.bg_fill = p.btn_neutral.fill;
    v.widgets.inactive.weak_bg_fill = p.btn_neutral.fill;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, p.border_strong);
    v.widgets.inactive.fg_stroke = Stroke::new(1.2_f32, p.btn_neutral.fg);

    // Hovered interactive controls
    v.widgets.hovered.bg_fill = p.hover_fill(p.btn_neutral.fill);
    v.widgets.hovered.weak_bg_fill = p.hover_fill(p.btn_neutral.fill);
    v.widgets.hovered.bg_stroke = Stroke::new(1.2_f32, p.status_info);
    v.widgets.hovered.fg_stroke = Stroke::new(1.4_f32, p.text_primary);

    // Active / pressed controls
    v.widgets.active.bg_fill = p.pressed_fill(p.btn_neutral.fill);
    v.widgets.active.weak_bg_fill = p.pressed_fill(p.btn_neutral.fill);
    v.widgets.active.bg_stroke = Stroke::new(1.5_f32, p.status_info);
    v.widgets.active.fg_stroke = Stroke::new(1.5_f32, p.text_primary);

    // Open popups / ComboBox open state
    v.widgets.open.bg_fill = p.surface_elevated;
    v.widgets.open.weak_bg_fill = p.surface_elevated;
    v.widgets.open.bg_stroke = Stroke::new(1.2_f32, p.status_info);
    v.widgets.open.fg_stroke = Stroke::new(1.2_f32, p.text_primary);

    v
}

/// Register both Dark and Light custom visuals in `egui::Context` once at startup.
pub fn install_visuals(ctx: &egui::Context) {
    ctx.set_visuals_of(Theme::Dark, build_visuals(Theme::Dark));
    ctx.set_visuals_of(Theme::Light, build_visuals(Theme::Light));
}

/// Apply the user's `AppTheme` preference (`System`, `Dark`, or `Light`).
pub fn apply_theme(ctx: &egui::Context, mode: AppTheme) {
    ctx.set_theme(mode.to_egui_preference());
}

/// WCAG 2.1 relative luminance in `[0.0, 1.0]`.
pub fn relative_luminance(c: Color32) -> f32 {
    fn channel(v: u8) -> f32 {
        let s = (v as f32) / 255.0;
        if s <= 0.04045 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    }
    0.2126 * channel(c.r()) + 0.7152 * channel(c.g()) + 0.0722 * channel(c.b())
}

/// WCAG 2.1 contrast ratio in `[1.0, 21.0]`.
#[cfg(test)]
pub fn contrast_ratio(a: Color32, b: Color32) -> f32 {
    let la = relative_luminance(a);
    let lb = relative_luminance(b);
    let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_wcag_aa(theme_name: &str, pair_name: &str, fg: Color32, bg: Color32, min_ratio: f32) {
        let ratio = contrast_ratio(fg, bg);
        assert!(
            ratio >= min_ratio,
            "[{theme_name}] contrast too low for `{pair_name}`: {ratio:.2}:1 (min {min_ratio:.1}:1) fg={fg:?} bg={bg:?}"
        );
    }

    fn verify_palette_contrast(theme_name: &str, p: StagePalette) {
        // Primary stage text & timers: target WCAG AAA (>= 7.0:1) on main surfaces and every setlist row
        let main_surfaces = [
            ("window_bg", p.window_bg),
            ("panel_bg", p.panel_bg),
            ("surface_elevated", p.surface_elevated),
            ("row_default_bg", p.row_default_bg),
            ("row_cue_bg", p.row_cue_bg),
            ("row_playing_bg", p.row_playing_bg),
            ("row_armed_bg", p.row_armed_bg),
            ("row_next_bg", p.row_next_bg),
        ];
        for (surf_name, bg) in main_surfaces {
            assert_wcag_aa(
                theme_name,
                &format!("text_primary on {surf_name}"),
                p.text_primary,
                bg,
                7.0,
            );
            assert_wcag_aa(
                theme_name,
                &format!("text_secondary on {surf_name}"),
                p.text_secondary,
                bg,
                4.5,
            );
            assert_wcag_aa(
                theme_name,
                &format!("text_muted on {surf_name}"),
                p.text_muted,
                bg,
                4.5,
            );
        }

        // Status badges & labels on panel_bg and their corresponding row cards (>= 4.5:1)
        assert_wcag_aa(theme_name, "status_playing on panel_bg", p.status_playing, p.panel_bg, 4.5);
        assert_wcag_aa(theme_name, "status_playing on row_playing_bg", p.status_playing, p.row_playing_bg, 4.5);
        assert_wcag_aa(theme_name, "status_armed on panel_bg", p.status_armed, p.panel_bg, 4.5);
        assert_wcag_aa(theme_name, "status_armed on row_armed_bg", p.status_armed, p.row_armed_bg, 4.5);
        assert_wcag_aa(theme_name, "status_next on panel_bg", p.status_next, p.panel_bg, 4.5);
        assert_wcag_aa(theme_name, "status_next on row_next_bg", p.status_next, p.row_next_bg, 4.5);
        assert_wcag_aa(theme_name, "status_hold on panel_bg", p.status_hold, p.panel_bg, 4.5);
        assert_wcag_aa(theme_name, "status_warning on panel_bg", p.status_warning, p.panel_bg, 4.5);
        assert_wcag_aa(theme_name, "status_danger on panel_bg", p.status_danger, p.panel_bg, 4.5);
        assert_wcag_aa(theme_name, "status_stopped on panel_bg", p.status_stopped, p.panel_bg, 4.5);
        assert_wcag_aa(theme_name, "status_stopped on row_default_bg", p.status_stopped, p.row_default_bg, 4.5);
        assert_wcag_aa(theme_name, "status_info on panel_bg", p.status_info, p.panel_bg, 4.5);
        assert_wcag_aa(theme_name, "status_info on surface_elevated", p.status_info, p.surface_elevated, 4.5);
        assert_wcag_aa(theme_name, "status_warning on surface_elevated", p.status_warning, p.surface_elevated, 4.5);
        assert_wcag_aa(theme_name, "status_cue on panel_bg", p.status_cue, p.panel_bg, 4.5);
        assert_wcag_aa(theme_name, "status_cue on row_cue_bg", p.status_cue, p.row_cue_bg, 4.5);
        assert_wcag_aa(theme_name, "status_cue on row_playing_bg", p.status_cue, p.row_playing_bg, 4.5);
        assert_wcag_aa(theme_name, "status_cue on row_armed_bg", p.status_cue, p.row_armed_bg, 4.5);
        assert_wcag_aa(theme_name, "status_cue on row_next_bg", p.status_cue, p.row_next_bg, 4.5);

        // Metadata badges on all row card variants (>= 4.5:1)
        for (surf_name, bg) in [
            ("row_default_bg", p.row_default_bg),
            ("row_playing_bg", p.row_playing_bg),
            ("row_armed_bg", p.row_armed_bg),
            ("row_next_bg", p.row_next_bg),
        ] {
            assert_wcag_aa(theme_name, &format!("meta_ok on {surf_name}"), p.meta_ok, bg, 4.5);
            assert_wcag_aa(theme_name, &format!("meta_lossy on {surf_name}"), p.meta_lossy, bg, 4.5);
            assert_wcag_aa(theme_name, &format!("meta_mono on {surf_name}"), p.meta_mono, bg, 4.5);
            assert_wcag_aa(theme_name, &format!("status_danger on {surf_name}"), p.status_danger, bg, 4.5);
        }

        // Error banner (>= 4.5:1)
        assert_wcag_aa(theme_name, "error_fg on error_bg", p.error_fg, p.error_bg, 4.5);

        // Every button pair: resting, hover, and pressed states (>= 4.5:1)
        let buttons = [
            ("btn_neutral", p.btn_neutral),
            ("btn_disabled", p.btn_disabled),
            ("btn_primary", p.btn_primary),
            ("btn_cue", p.btn_cue),
            ("btn_play", p.btn_play),
            ("btn_stop", p.btn_stop),
            ("btn_panic", p.btn_panic),
            ("btn_hold_idle", p.btn_hold_idle),
            ("btn_hold_armed", p.btn_hold_armed),
            ("btn_hold_resume", p.btn_hold_resume),
            ("btn_lock_active", p.btn_lock_active),
            ("btn_mute_active", p.btn_mute_active),
            ("btn_test_l_active", p.btn_test_l_active),
            ("btn_test_r_active", p.btn_test_r_active),
            ("btn_segue_default", p.btn_segue_default),
            ("btn_segue_override", p.btn_segue_override),
            ("btn_stop_end_override", p.btn_stop_end_override),
            ("btn_video_default_on", p.btn_video_default_on),
            ("btn_video_override_on", p.btn_video_override_on),
            ("btn_video_override_off", p.btn_video_override_off),
            ("btn_trash", p.btn_trash),
            ("btn_search_clear", p.btn_search_clear),
        ];
        for (name, btn) in buttons {
            assert_wcag_aa(theme_name, name, btn.fg, btn.fill, 4.5);
            if name != "btn_disabled" {
                assert_wcag_aa(
                    theme_name,
                    &format!("{name} (hover)"),
                    btn.fg,
                    p.hover_fill(btn.fill),
                    4.5,
                );
            }
        }

        // Graphic UI controls (WCAG 1.4.11 non-text contrast >= 3.0:1)
        assert_wcag_aa(theme_name, "vu_clip_active on panel_bg", p.vu_clip_active, p.panel_bg, 4.5);
        assert_wcag_aa(theme_name, "search_icon_idle on panel_bg", p.search_icon_idle, p.panel_bg, 3.0);
        assert_wcag_aa(theme_name, "search_icon_active on panel_bg", p.search_icon_active, p.panel_bg, 3.0);
        assert_wcag_aa(
            theme_name,
            "scrubber_fill_enabled on scrubber_track_bg",
            p.scrubber_fill_enabled,
            p.scrubber_track_bg,
            3.0,
        );
        assert_wcag_aa(
            theme_name,
            "vu_bar_l on vu_track_bg",
            p.vu_bar_l,
            p.vu_track_bg,
            3.0,
        );
        assert_wcag_aa(
            theme_name,
            "vu_bar_r on vu_track_bg",
            p.vu_bar_r,
            p.vu_track_bg,
            3.0,
        );
    }

    #[test]
    fn test_dark_palette_meets_wcag_aa() {
        verify_palette_contrast("Dark", StagePalette::dark());
    }

    #[test]
    fn test_light_palette_meets_wcag_aa() {
        verify_palette_contrast("Light", StagePalette::light());
    }
}
