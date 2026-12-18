//! Custom high-contrast stage UI widgets for LiveAudio (M3):
//! - Draggable / clickable seek scrubber with circular thumb cursor
//! - Crisp Painter-drawn vector icons (zero missing Unicode glyphs)
//! - VU meter with dBFS readout & sticky Clip LED
//! - Programmatic RGBA window/taskbar icon

use crate::audio::linear_to_dbfs;
use eframe::egui::{self, Color32, Pos2, Rect, Response, RichText, Sense, Stroke, Vec2};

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
    }
}

/// Square icon-only button with crisp vector glyph (great for Setlist row actions).
pub fn vector_icon_button(
    ui: &mut egui::Ui,
    icon: IconKind,
    size: Vec2,
    fill: Color32,
    icon_color: Color32,
    enabled: bool,
    tooltip: &str,
) -> Response {
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(size, sense);

    let bg = if !enabled {
        Color32::from_rgb(36, 38, 44)
    } else if resp.is_pointer_button_down_on() {
        fill.gamma_multiply(0.8)
    } else if resp.hovered() {
        Color32::from_rgb(
            fill.r().saturating_add(22),
            fill.g().saturating_add(22),
            fill.b().saturating_add(22),
        )
    } else {
        fill
    };
    let fg = if enabled {
        icon_color
    } else {
        Color32::from_gray(90)
    };

    let painter = ui.painter();
    painter.rect_filled(rect, 5.0, bg);
    painter.rect_stroke(
        rect,
        5.0,
        Stroke::new(1.0_f32, Color32::from_gray(68)),
        egui::StrokeKind::Inside,
    );
    let icon_rect = rect.shrink(6.0);
    paint_icon(painter, icon_rect, icon, fg);

    resp.on_hover_text(tooltip)
}

/// Button with a vector icon on the left + bold text label on the right.
pub fn vector_text_button(
    ui: &mut egui::Ui,
    icon: IconKind,
    label: &str,
    min_size: Vec2,
    fill: Color32,
    text_color: Color32,
    enabled: bool,
) -> Response {
    let font_id = egui::FontId::proportional(14.5);
    let galley = ui.painter().layout_no_wrap(label.to_string(), font_id, text_color);
    let desired_w = (galley.size().x + 42.0).max(min_size.x);
    let desired_size = Vec2::new(desired_w, min_size.y);

    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(desired_size, sense);

    let bg = if !enabled {
        Color32::from_rgb(38, 40, 46)
    } else if resp.is_pointer_button_down_on() {
        fill.gamma_multiply(0.82)
    } else if resp.hovered() {
        Color32::from_rgb(
            fill.r().saturating_add(20),
            fill.g().saturating_add(20),
            fill.b().saturating_add(20),
        )
    } else {
        fill
    };
    let fg = if enabled {
        text_color
    } else {
        Color32::from_gray(110)
    };

    let painter = ui.painter();
    painter.rect_filled(rect, 6.0, bg);
    painter.rect_stroke(
        rect,
        6.0,
        Stroke::new(1.0_f32, Color32::from_gray(75)),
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
    painter.rect_filled(track_rect, 5.0, Color32::from_rgb(20, 22, 28));
    painter.rect_stroke(
        track_rect,
        5.0,
        Stroke::new(1.0_f32, Color32::from_gray(60)),
        egui::StrokeKind::Inside,
    );

    let fill_color = if enabled {
        Color32::from_rgb(45, 160, 235)
    } else {
        Color32::from_gray(70)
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
        Color32::from_rgb(65, 190, 255)
    } else {
        Color32::from_gray(95)
    };
    painter.circle_filled(Pos2::new(thumb_x, cy), thumb_radius, thumb_color);
    painter.circle_stroke(
        Pos2::new(thumb_x, cy),
        thumb_radius,
        Stroke::new(1.5_f32, Color32::WHITE),
    );

    committed_seek
}

/// Draw an independent channel VU meter with dBFS readout and sticky CLIP LED.
pub fn draw_vu_meter(ui: &mut egui::Ui, label: &str, peak: f32, clipped: bool, accent: Color32) {
    let db = linear_to_dbfs(peak);
    let norm = ((db + 60.0) / 60.0).clamp(0.0, 1.0);

    ui.horizontal(|ui| {
        ui.label(RichText::new(label).strong().size(13.5));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let clip_color = if clipped {
                Color32::from_rgb(235, 55, 55)
            } else {
                Color32::from_gray(75)
            };
            ui.label(RichText::new("CLIP").strong().color(clip_color));
            ui.label(RichText::new(format!("{db:5.1} dB")).monospace());
        });
    });

    let (rect, _) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 20.0), egui::Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, 4.0, Color32::from_rgb(24, 26, 32));

    let fill_w = rect.width() * norm;
    let fill_rect = Rect::from_min_size(rect.min, Vec2::new(fill_w, rect.height()));
    let bar_color = if db >= -1.0 {
        Color32::from_rgb(235, 64, 52)
    } else if db >= -6.0 {
        Color32::from_rgb(240, 185, 45)
    } else {
        accent
    };
    painter.rect_filled(fill_rect, 4.0, bar_color);
    painter.rect_stroke(
        rect,
        4.0,
        Stroke::new(1.0_f32, Color32::from_gray(65)),
        egui::StrokeKind::Inside,
    );
}

/// Generate a crisp 32x32 RGBA window/taskbar icon (blue L bar + green R bar on dark badge).
pub fn generate_app_icon() -> egui::IconData {
    let w = 32usize;
    let h = 32usize;
    let mut rgba = vec![0u8; w * h * 4];

    for y in 0..h {
        for x in 0..w {
            let idx = (y * w + x) * 4;
            // Rounded dark badge background
            let dx = (x as f32 - 15.5).abs();
            let dy = (y as f32 - 15.5).abs();
            let inside_badge = dx <= 14.5 && dy <= 14.5 && !(dx > 11.5 && dy > 11.5 && (dx - 11.5).hypot(dy - 11.5) > 3.5);
            if !inside_badge {
                rgba[idx..idx + 4].copy_from_slice(&[0, 0, 0, 0]);
                continue;
            }

            // Default dark stage slate
            let mut color = [22u8, 26, 34, 255];

            // Left blue click bar (x: 6..13, y: 7..25)
            if (6..=13).contains(&x) && (7..=25).contains(&y) {
                color = [55, 175, 250, 255];
            }
            // Right green VS bar (x: 18..25, y: 11..25)
            if (18..=25).contains(&x) && (11..=25).contains(&y) {
                color = [60, 215, 125, 255];
            }
            // Subtle border
            if x == 1 || x == 30 || y == 1 || y == 30 {
                color = [75, 85, 105, 255];
            }

            rgba[idx..idx + 4].copy_from_slice(&color);
        }
    }

    egui::IconData {
        rgba,
        width: w as u32,
        height: h as u32,
    }
}
