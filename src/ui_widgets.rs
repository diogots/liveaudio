//! Custom high-contrast stage UI widgets for LiveAudio (M3):
//! - Draggable / clickable seek scrubber with circular thumb cursor
//! - Crisp Painter-drawn vector icons (zero missing Unicode glyphs)
//! - VU meter with dBFS readout & sticky Clip LED
//! - Programmatic RGBA window/taskbar icon

use crate::audio::linear_to_dbfs;
use crate::theme::{ButtonColors, StagePalette};
use eframe::egui::{self, Color32, Pos2, Rect, Response, RichText, Sense, Stroke, Vec2};
use std::f32::consts::TAU;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IconKind {
    Plus,
    FolderOpen,
    Save,
    ArrowUp,
    ArrowDown,
    TrashX,
    Lock,
    Unlock,
    HoldPause,
    ResumePlay,
    SegueLoop,
    StopEnd,
    Search,
    Settings,
    AudioCue,
    Edit,
    ExportPdf,
}

/// Draw a crisp geometric vector icon inside `rect`.
pub fn paint_icon(painter: &egui::Painter, rect: Rect, kind: IconKind, color: Color32) {
    let c = rect.center();
    let r = (rect.width().min(rect.height()) * 0.42).max(4.0);
    let stroke = Stroke::new(2.0_f32, color);
    let thin = Stroke::new(1.6_f32, color);

    match kind {
        IconKind::Plus => {
            painter.line_segment([Pos2::new(c.x - r, c.y), Pos2::new(c.x + r, c.y)], stroke);
            painter.line_segment([Pos2::new(c.x, c.y - r), Pos2::new(c.x, c.y + r)], stroke);
        }
        IconKind::FolderOpen => {
            let body = Rect::from_min_max(
                Pos2::new(c.x - r, c.y - r * 0.45),
                Pos2::new(c.x + r, c.y + r * 0.8),
            );
            painter.rect_stroke(body, 2.0, thin, egui::StrokeKind::Inside);
            // Folder tab
            let tab = [
                Pos2::new(c.x - r, c.y - r * 0.45),
                Pos2::new(c.x - r * 0.8, c.y - r * 0.85),
                Pos2::new(c.x - r * 0.05, c.y - r * 0.85),
                Pos2::new(c.x + r * 0.15, c.y - r * 0.45),
            ];
            painter.line_segment([tab[0], tab[1]], thin);
            painter.line_segment([tab[1], tab[2]], thin);
            painter.line_segment([tab[2], tab[3]], thin);
        }
        IconKind::Save => {
            let outer = Rect::from_center_size(c, Vec2::splat(r * 1.8));
            painter.rect_stroke(outer, 2.0, thin, egui::StrokeKind::Inside);
            let top_slot = Rect::from_min_max(
                Pos2::new(c.x - r * 0.45, c.y - r * 0.9),
                Pos2::new(c.x + r * 0.45, c.y - r * 0.25),
            );
            painter.rect_filled(top_slot, 1.0, color);
            let label = Rect::from_min_max(
                Pos2::new(c.x - r * 0.55, c.y + r * 0.15),
                Pos2::new(c.x + r * 0.55, c.y + r * 0.9),
            );
            painter.rect_stroke(label, 1.0, thin, egui::StrokeKind::Inside);
        }
        IconKind::ArrowUp => {
            let top = Pos2::new(c.x, c.y - r * 0.75);
            let left = Pos2::new(c.x - r * 0.75, c.y + r * 0.2);
            let right = Pos2::new(c.x + r * 0.75, c.y + r * 0.2);
            painter.line_segment([left, top], stroke);
            painter.line_segment([top, right], stroke);
            painter.line_segment([top, Pos2::new(c.x, c.y + r * 0.85)], stroke);
        }
        IconKind::ArrowDown => {
            let bot = Pos2::new(c.x, c.y + r * 0.75);
            let left = Pos2::new(c.x - r * 0.75, c.y - r * 0.2);
            let right = Pos2::new(c.x + r * 0.75, c.y - r * 0.2);
            painter.line_segment([left, bot], stroke);
            painter.line_segment([bot, right], stroke);
            painter.line_segment([Pos2::new(c.x, c.y - r * 0.85), bot], stroke);
        }
        IconKind::TrashX => {
            let d = r * 0.7;
            painter.line_segment(
                [Pos2::new(c.x - d, c.y - d), Pos2::new(c.x + d, c.y + d)],
                stroke,
            );
            painter.line_segment(
                [Pos2::new(c.x + d, c.y - d), Pos2::new(c.x - d, c.y + d)],
                stroke,
            );
        }
        IconKind::Lock => {
            let body = Rect::from_min_max(
                Pos2::new(c.x - r * 0.75, c.y - r * 0.1),
                Pos2::new(c.x + r * 0.75, c.y + r * 0.9),
            );
            painter.rect_filled(body, 2.0, color);
            let shackle = Rect::from_min_max(
                Pos2::new(c.x - r * 0.45, c.y - r * 0.85),
                Pos2::new(c.x + r * 0.45, c.y - r * 0.05),
            );
            painter.rect_stroke(shackle, 4.0, thin, egui::StrokeKind::Inside);
        }
        IconKind::Unlock => {
            let body = Rect::from_min_max(
                Pos2::new(c.x - r * 0.75, c.y - r * 0.1),
                Pos2::new(c.x + r * 0.75, c.y + r * 0.9),
            );
            painter.rect_stroke(body, 2.0, thin, egui::StrokeKind::Inside);
            painter.line_segment(
                [Pos2::new(c.x - r * 0.45, c.y - r * 0.1), Pos2::new(c.x - r * 0.45, c.y - r * 0.75)],
                thin,
            );
            painter.line_segment(
                [Pos2::new(c.x - r * 0.45, c.y - r * 0.75), Pos2::new(c.x + r * 0.35, c.y - r * 0.75)],
                thin,
            );
        }
        IconKind::HoldPause => {
            let w = r * 0.42;
            let h = r * 1.5;
            let l_bar = Rect::from_center_size(Pos2::new(c.x - r * 0.42, c.y), Vec2::new(w, h));
            let r_bar = Rect::from_center_size(Pos2::new(c.x + r * 0.42, c.y), Vec2::new(w, h));
            painter.rect_filled(l_bar, 1.5, color);
            painter.rect_filled(r_bar, 1.5, color);
        }
        IconKind::ResumePlay => {
            let pts = vec![
                Pos2::new(c.x - r * 0.65, c.y - r * 0.8),
                Pos2::new(c.x + r * 0.85, c.y),
                Pos2::new(c.x - r * 0.65, c.y + r * 0.8),
            ];
            painter.add(egui::Shape::convex_polygon(pts, color, Stroke::NONE));
        }
        IconKind::SegueLoop => {
            // Forward arrow indicating automatic transition to next song.
            painter.line_segment(
                [Pos2::new(c.x - r * 0.8, c.y), Pos2::new(c.x + r * 0.75, c.y)],
                stroke,
            );
            painter.line_segment(
                [Pos2::new(c.x + r * 0.25, c.y - r * 0.55), Pos2::new(c.x + r * 0.8, c.y)],
                stroke,
            );
            painter.line_segment(
                [Pos2::new(c.x + r * 0.25, c.y + r * 0.55), Pos2::new(c.x + r * 0.8, c.y)],
                stroke,
            );
        }
        IconKind::StopEnd => {
            // Stop bar at end of track: `|■`
            let sq = Rect::from_center_size(Pos2::new(c.x - r * 0.15, c.y), Vec2::splat(r * 1.0));
            painter.rect_filled(sq, 1.5, color);
            painter.line_segment(
                [Pos2::new(c.x + r * 0.7, c.y - r * 0.7), Pos2::new(c.x + r * 0.7, c.y + r * 0.7)],
                stroke,
            );
        }
        IconKind::Search => {
            // Magnifying glass vector icon
            let lens_center = Pos2::new(c.x - r * 0.2, c.y - r * 0.2);
            let lens_r = r * 0.58;
            painter.circle_stroke(lens_center, lens_r, thin);
            let handle_start = Pos2::new(
                lens_center.x + lens_r * 0.72,
                lens_center.y + lens_r * 0.72,
            );
            let handle_end = Pos2::new(c.x + r * 0.88, c.y + r * 0.88);
            painter.line_segment([handle_start, handle_end], stroke);
        }
        IconKind::Settings => {
            // Crisp 8-tooth vector gear icon
            let outer_r = r * 0.62;
            let inner_r = r * 0.26;
            let tooth_start = r * 0.62;
            let tooth_end = r * 0.94;
            painter.circle_stroke(c, outer_r, thin);
            painter.circle_stroke(c, inner_r, thin);
            for i in 0..8 {
                let angle = (i as f32) * (TAU / 8.0);
                let (sin_a, cos_a) = angle.sin_cos();
                let p0 = Pos2::new(c.x + cos_a * tooth_start, c.y + sin_a * tooth_start);
                let p1 = Pos2::new(c.x + cos_a * tooth_end, c.y + sin_a * tooth_end);
                painter.line_segment([p0, p1], stroke);
            }
        }
        IconKind::AudioCue => {
            // Crisp speaker + sound waves icon indicating L-only spoken audio cue
            let body = vec![
                Pos2::new(c.x - r * 0.90, c.y - r * 0.34),
                Pos2::new(c.x - r * 0.42, c.y - r * 0.34),
                Pos2::new(c.x + r * 0.06, c.y - r * 0.78),
                Pos2::new(c.x + r * 0.06, c.y + r * 0.78),
                Pos2::new(c.x - r * 0.42, c.y + r * 0.34),
                Pos2::new(c.x - r * 0.90, c.y + r * 0.34),
            ];
            painter.add(egui::Shape::convex_polygon(body, color, Stroke::NONE));
            // Inner & outer acoustic wave brackets on the right
            painter.line_segment(
                [
                    Pos2::new(c.x + r * 0.34, c.y - r * 0.38),
                    Pos2::new(c.x + r * 0.50, c.y),
                ],
                thin,
            );
            painter.line_segment(
                [
                    Pos2::new(c.x + r * 0.50, c.y),
                    Pos2::new(c.x + r * 0.34, c.y + r * 0.38),
                ],
                thin,
            );
            painter.line_segment(
                [
                    Pos2::new(c.x + r * 0.64, c.y - r * 0.68),
                    Pos2::new(c.x + r * 0.90, c.y),
                ],
                thin,
            );
            painter.line_segment(
                [
                    Pos2::new(c.x + r * 0.90, c.y),
                    Pos2::new(c.x + r * 0.64, c.y + r * 0.68),
                ],
                thin,
            );
        }
        IconKind::Edit => {
            // Diagonal pencil icon for editing a cue in-place
            let tip = Pos2::new(c.x - r * 0.78, c.y + r * 0.78);
            let shaft_lo = Pos2::new(c.x - r * 0.42, c.y + r * 0.42);
            let shaft_hi = Pos2::new(c.x + r * 0.68, c.y - r * 0.68);
            painter.line_segment([shaft_lo, shaft_hi], stroke);
            painter.line_segment(
                [
                    Pos2::new(c.x - r * 0.58, c.y + r * 0.26),
                    Pos2::new(c.x + r * 0.50, c.y - r * 0.82),
                ],
                thin,
            );
            painter.line_segment(
                [
                    Pos2::new(c.x - r * 0.26, c.y + r * 0.58),
                    Pos2::new(c.x + r * 0.82, c.y - r * 0.50),
                ],
                thin,
            );
            painter.line_segment([tip, Pos2::new(c.x - r * 0.58, c.y + r * 0.26)], thin);
            painter.line_segment([tip, Pos2::new(c.x - r * 0.26, c.y + r * 0.58)], thin);
        }
        IconKind::ExportPdf => {
            // Crisp folded-corner document icon with two lines representing a printable setlist PDF
            let left = c.x - r * 0.72;
            let right = c.x + r * 0.72;
            let top = c.y - r * 0.88;
            let bottom = c.y + r * 0.88;
            let fold = r * 0.44;
            let outline = [
                Pos2::new(left, bottom),
                Pos2::new(left, top),
                Pos2::new(right - fold, top),
                Pos2::new(right, top + fold),
                Pos2::new(right, bottom),
                Pos2::new(left, bottom),
            ];
            for seg in outline.windows(2) {
                painter.line_segment([seg[0], seg[1]], thin);
            }
            // Folded corner crease
            painter.line_segment(
                [
                    Pos2::new(right - fold, top),
                    Pos2::new(right - fold, top + fold),
                ],
                thin,
            );
            painter.line_segment(
                [
                    Pos2::new(right - fold, top + fold),
                    Pos2::new(right, top + fold),
                ],
                thin,
            );
            // Document lines
            painter.line_segment(
                [
                    Pos2::new(left + r * 0.28, c.y + r * 0.02),
                    Pos2::new(right - r * 0.28, c.y + r * 0.02),
                ],
                thin,
            );
            painter.line_segment(
                [
                    Pos2::new(left + r * 0.28, c.y + r * 0.42),
                    Pos2::new(right - r * 0.44, c.y + r * 0.42),
                ],
                thin,
            );
        }
    }
}

/// Square icon-only button with crisp vector glyph (great for Setlist row actions).
pub fn vector_icon_button(
    ui: &mut egui::Ui,
    palette: &StagePalette,
    icon: IconKind,
    size: Vec2,
    colors: ButtonColors,
    enabled: bool,
    tooltip: &str,
) -> Response {
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(size, sense);

    let bg = if !enabled {
        palette.btn_disabled.fill
    } else if resp.is_pointer_button_down_on() {
        palette.pressed_fill(colors.fill)
    } else if resp.hovered() {
        palette.hover_fill(colors.fill)
    } else {
        colors.fill
    };
    let fg = if enabled {
        colors.fg
    } else {
        palette.btn_disabled.fg
    };
    let border_col = if enabled && resp.hovered() {
        palette.status_info
    } else {
        palette.border_strong
    };

    let painter = ui.painter();
    painter.rect_filled(rect, 5.0, bg);
    painter.rect_stroke(
        rect,
        5.0,
        Stroke::new(1.0_f32, border_col),
        egui::StrokeKind::Inside,
    );
    let icon_rect = rect.shrink(6.0);
    paint_icon(painter, icon_rect, icon, fg);

    resp.on_hover_text(tooltip)
}

/// Button with a vector icon on the left + bold text label on the right.
pub fn vector_text_button(
    ui: &mut egui::Ui,
    palette: &StagePalette,
    icon: IconKind,
    label: &str,
    min_size: Vec2,
    colors: ButtonColors,
    enabled: bool,
) -> Response {
    let fg = if enabled {
        colors.fg
    } else {
        palette.btn_disabled.fg
    };
    let font_id = egui::FontId::proportional(14.5);
    let galley = ui.painter().layout_no_wrap(label.to_string(), font_id, fg);
    let desired_w = (galley.size().x + 42.0).max(min_size.x);
    let desired_size = Vec2::new(desired_w, min_size.y);

    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(desired_size, sense);

    let bg = if !enabled {
        palette.btn_disabled.fill
    } else if resp.is_pointer_button_down_on() {
        palette.pressed_fill(colors.fill)
    } else if resp.hovered() {
        palette.hover_fill(colors.fill)
    } else {
        colors.fill
    };
    let border_col = if enabled && resp.hovered() {
        palette.status_info
    } else {
        palette.border_strong
    };

    let painter = ui.painter();
    painter.rect_filled(rect, 6.0, bg);
    painter.rect_stroke(
        rect,
        6.0,
        Stroke::new(1.0_f32, border_col),
        egui::StrokeKind::Inside,
    );

    let icon_rect = Rect::from_center_size(
        Pos2::new(rect.left() + 18.0, rect.center().y),
        Vec2::splat(16.0),
    );
    paint_icon(painter, icon_rect, icon, fg);

    let text_pos = Pos2::new(rect.left() + 32.0, rect.center().y - galley.size().y * 0.5);
    painter.galley(text_pos, galley, fg);

    resp
}

/// Interactive playback progress bar with a draggable/clickable blue cursor handle (M3 #1).
/// Returns `Some(normalized_0_to_1)` whenever the user clicks or drags to seek.
pub fn draw_seek_scrubber(
    ui: &mut egui::Ui,
    palette: &StagePalette,
    progress: f32,
    enabled: bool,
    scrub_preview: &mut Option<f32>,
) -> Option<f32> {
    let desired = Vec2::new(ui.available_width(), 28.0);
    let sense = if enabled {
        Sense::click_and_drag()
    } else {
        Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(desired, sense);

    let pad_x = 10.0;
    let track_left = rect.left() + pad_x;
    let track_right = (rect.right() - pad_x).max(track_left + 1.0);
    let track_w = track_right - track_left;

    let mut committed_seek: Option<f32> = None;

    if enabled {
        if resp.dragged() || resp.clicked() {
            if let Some(pos) = resp.interact_pointer_pos() {
                let norm = ((pos.x - track_left) / track_w).clamp(0.0, 1.0);
                *scrub_preview = Some(norm);
                if resp.clicked() {
                    committed_seek = Some(norm);
                    *scrub_preview = None;
                }
            }
        }
        if resp.drag_stopped() {
            if let Some(norm) = scrub_preview.take() {
                committed_seek = Some(norm);
            }
        }
    } else {
        *scrub_preview = None;
    }

    let display_norm = scrub_preview.unwrap_or(progress).clamp(0.0, 1.0);
    let thumb_x = track_left + track_w * display_norm;
    let cy = rect.center().y;

    let track_rect = Rect::from_min_max(
        Pos2::new(track_left, cy - 5.0),
        Pos2::new(track_right, cy + 5.0),
    );
    let fill_rect = Rect::from_min_max(
        Pos2::new(track_left, cy - 5.0),
        Pos2::new(thumb_x, cy + 5.0),
    );

    let painter = ui.painter();
    painter.rect_filled(track_rect, 5.0, palette.scrubber_track_bg);
    painter.rect_stroke(
        track_rect,
        5.0,
        Stroke::new(1.0_f32, palette.scrubber_track_border),
        egui::StrokeKind::Inside,
    );

    let fill_color = if enabled {
        palette.scrubber_fill_enabled
    } else {
        palette.scrubber_fill_disabled
    };
    if fill_rect.width() > 1.0 {
        painter.rect_filled(fill_rect, 5.0, fill_color);
    }

    let thumb_radius = if enabled && (resp.hovered() || resp.dragged()) {
        10.5
    } else {
        8.5
    };
    let thumb_color = if enabled {
        palette.scrubber_thumb_enabled
    } else {
        palette.scrubber_thumb_disabled
    };
    painter.circle_filled(Pos2::new(thumb_x, cy), thumb_radius, thumb_color);
    painter.circle_stroke(
        Pos2::new(thumb_x, cy),
        thumb_radius,
        Stroke::new(1.5_f32, palette.scrubber_thumb_stroke),
    );

    committed_seek
}

/// Draw an independent channel VU meter with dBFS readout and sticky CLIP LED.
pub fn draw_vu_meter(
    ui: &mut egui::Ui,
    palette: &StagePalette,
    label: &str,
    peak: f32,
    clipped: bool,
    accent: Color32,
) {
    let db = linear_to_dbfs(peak);
    let norm = ((db + 60.0) / 60.0).clamp(0.0, 1.0);

    ui.horizontal(|ui| {
        ui.label(
            RichText::new(label)
                .strong()
                .size(13.5)
                .color(palette.text_primary),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let clip_color = if clipped {
                palette.vu_clip_active
            } else {
                palette.vu_clip_inactive
            };
            ui.label(RichText::new("CLIP").strong().color(clip_color));
            ui.label(
                RichText::new(format!("{db:5.1} dB"))
                    .monospace()
                    .color(palette.text_secondary),
            );
        });
    });

    let (rect, _) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 20.0), egui::Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, 4.0, palette.vu_track_bg);

    let fill_w = rect.width() * norm;
    let fill_rect = Rect::from_min_size(rect.min, Vec2::new(fill_w, rect.height()));
    let bar_color = if db >= -1.0 {
        palette.vu_bar_clip
    } else if db >= -6.0 {
        palette.vu_bar_warn
    } else {
        accent
    };
    painter.rect_filled(fill_rect, 4.0, bar_color);
    painter.rect_stroke(
        rect,
        4.0,
        Stroke::new(1.0_f32, palette.vu_track_border),
        egui::StrokeKind::Inside,
    );
}

/// Signed distance to an axis-aligned rounded box centered at `(cx, cy)`.
fn sd_rounded_box(px: f32, py: f32, cx: f32, cy: f32, hx: f32, hy: f32, r: f32) -> f32 {
    let dx = (px - cx).abs() - (hx - r);
    let dy = (py - cy).abs() - (hy - r);
    dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - r
}

#[inline]
fn lerp_f32(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn sample_app_icon(u: f32, v: f32) -> [f32; 4] {
    let d_badge = sd_rounded_box(u, v, 0.5, 0.5, 0.46875, 0.46875, 0.145);
    if d_badge > 0.0 {
        return [0.0, 0.0, 0.0, 0.0];
    }

    // Dark stage slate with subtle vertical depth (matches assets/liveaudio.ico)
    let mut col = [
        lerp_f32(28.0 / 255.0, 18.0 / 255.0, v),
        lerp_f32(33.0 / 255.0, 22.0 / 255.0, v),
        lerp_f32(44.0 / 255.0, 30.0 / 255.0, v),
        1.0,
    ];

    // Subtle outer border inside the badge
    if d_badge > -0.036 {
        col = [
            lerp_f32(92.0 / 255.0, 66.0 / 255.0, v),
            lerp_f32(104.0 / 255.0, 76.0 / 255.0, v),
            lerp_f32(128.0 / 255.0, 96.0 / 255.0, v),
            1.0,
        ];
    }

    // Left blue click bar (L = Click/Guide)
    if sd_rounded_box(u, v, 0.3125, 0.515625, 0.125, 0.296875, 0.042) <= 0.0 {
        let t = ((v - 0.21875) / 0.59375).clamp(0.0, 1.0);
        col = [
            lerp_f32(72.0 / 255.0, 42.0 / 255.0, t),
            lerp_f32(195.0 / 255.0, 158.0 / 255.0, t),
            lerp_f32(1.0, 242.0 / 255.0, t),
            1.0,
        ];
    }

    // Right green VS bar (R = VS Mono)
    if sd_rounded_box(u, v, 0.6875, 0.578125, 0.125, 0.234375, 0.042) <= 0.0 {
        let t = ((v - 0.34375) / 0.46875).clamp(0.0, 1.0);
        col = [
            lerp_f32(78.0 / 255.0, 46.0 / 255.0, t),
            lerp_f32(232.0 / 255.0, 198.0 / 255.0, t),
            lerp_f32(142.0 / 255.0, 110.0 / 255.0, t),
            1.0,
        ];
    }

    col
}

/// Generate a crisp 64x64 anti-aliased RGBA window/taskbar icon matching `assets/liveaudio.ico`.
pub fn generate_app_icon() -> egui::IconData {
    const SIZE: usize = 64;
    const SS: usize = 4;
    const INV_N: f32 = 1.0 / ((SS * SS) as f32);

    let mut rgba = vec![0u8; SIZE * SIZE * 4];
    for y in 0..SIZE {
        for x in 0..SIZE {
            let (mut ar, mut ag, mut ab, mut aa) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
            for sy in 0..SS {
                let v = (y as f32 + (sy as f32 + 0.5) / SS as f32) / SIZE as f32;
                for sx in 0..SS {
                    let u = (x as f32 + (sx as f32 + 0.5) / SS as f32) / SIZE as f32;
                    let [r, g, b, a] = sample_app_icon(u, v);
                    ar += r * a;
                    ag += g * a;
                    ab += b * a;
                    aa += a;
                }
            }
            aa *= INV_N;
            let (r, g, b) = if aa > 1e-6 {
                ((ar * INV_N) / aa, (ag * INV_N) / aa, (ab * INV_N) / aa)
            } else {
                (0.0, 0.0, 0.0)
            };
            let idx = (y * SIZE + x) * 4;
            rgba[idx] = (r * 255.0).round().clamp(0.0, 255.0) as u8;
            rgba[idx + 1] = (g * 255.0).round().clamp(0.0, 255.0) as u8;
            rgba[idx + 2] = (b * 255.0).round().clamp(0.0, 255.0) as u8;
            rgba[idx + 3] = (aa * 255.0).round().clamp(0.0, 255.0) as u8;
        }
    }

    egui::IconData {
        rgba,
        width: SIZE as u32,
        height: SIZE as u32,
    }
}
