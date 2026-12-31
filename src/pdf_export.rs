//! Pure-Rust, zero-dependency PDF 1.4 playlist exporter for LiveAudio.
//!
//! Exports a clean, printable A4 setlist (`# | Song`) where:
//! - Only `EntryKind::Song` entries receive sequential track numbers (`01`, `02`, `03`...).
//! - Private Channel-L spoken cues (`EntryKind::CueText`) NEVER leak their title or spoken text;
//!   instead, each cue is rendered in-place as a localized `"Pausa"` / `"Pause"` marker row.
//! - Uses Standard 14 Type1 Helvetica fonts with `WinAnsiEncoding` (Windows-1252) so Portuguese,
//!   Spanish, and English diacritics render cleanly across all PDF viewers with zero font bloat.

use crate::i18n::{strings, AppLanguage};
use crate::setlist::{format_duration_hms, EntryKind, SetlistEntry};
use std::fmt::Write as FmtWrite;
use std::fs;
use std::path::{Path, PathBuf};

/// A4 portrait page dimensions in PostScript points (1/72 inch).
const PAGE_WIDTH: f32 = 595.28;
const PAGE_HEIGHT: f32 = 841.89;

const MARGIN_LEFT: f32 = 46.0;
const MARGIN_RIGHT: f32 = 46.0;
const MARGIN_TOP: f32 = 46.0;
const FOOTER_Y: f32 = 34.0;
const CONTENT_BOTTOM_Y: f32 = 56.0;

const USABLE_WIDTH: f32 = PAGE_WIDTH - MARGIN_LEFT - MARGIN_RIGHT;
const COL_NUM_WIDTH: f32 = 44.0;
const COL_SONG_X: f32 = MARGIN_LEFT + COL_NUM_WIDTH + 10.0;
const COL_SONG_MAX_WIDTH: f32 = (PAGE_WIDTH - MARGIN_RIGHT) - COL_SONG_X - 8.0;

const TABLE_HEADER_HEIGHT: f32 = 24.0;
const SONG_FONT_SIZE: f32 = 12.0;
const SONG_LINE_HEIGHT: f32 = 15.5;
const SONG_ROW_PAD_Y: f32 = 7.0;
const PAUSE_FONT_SIZE: f32 = 10.5;
const PAUSE_ROW_HEIGHT: f32 = 22.0;

/// Single rendered row in the exported PDF playlist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PdfRow {
    /// Numbered song (`1`-based contiguous count across `EntryKind::Song` only).
    Song { number: usize, title: String },
    /// Sanitized stage pause marker emitted in place of an `EntryKind::CueText` (Channel L cue).
    Pause,
}

/// Prepared playlist snapshot ready to be rendered into PDF bytes.
#[derive(Debug, Clone, PartialEq)]
pub struct PdfPlaylistDocument {
    pub title: String,
    pub language: AppLanguage,
    pub export_date: Option<String>,
    pub song_count: usize,
    pub estimated_songs_duration_sec: Option<f64>,
    pub duration_is_approx: bool,
    pub rows: Vec<PdfRow>,
}

/// Resolve the display title for the exported PDF header.
pub fn resolve_pdf_title(
    queue_name: &str,
    last_setlist_path: Option<&Path>,
    language: AppLanguage,
) -> String {
    let trimmed_queue = queue_name.trim();
    if !trimmed_queue.is_empty() && trimmed_queue != "Show Atual" {
        return trimmed_queue.to_string();
    }
    if let Some(stem) = last_setlist_path
        .and_then(|p| p.file_stem())
        .and_then(|s| s.to_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return stem.replace('_', " ");
    }
    strings(language).pdf_default_title.to_string()
}

/// Build a safe default `.pdf` filename from a user-provided show title.
pub fn suggested_pdf_filename_from_title(title: &str) -> String {
    let sanitized: String = title
        .trim()
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect::<String>()
        .trim_matches(|c: char| c.is_whitespace() || c == '.')
        .to_string();

    if sanitized.is_empty() {
        "setlist_show.pdf".to_string()
    } else {
        format!("{sanitized}.pdf")
    }
}

/// Build a safe default `.pdf` filename for the native Save dialog.
#[cfg(test)]
pub fn suggested_pdf_filename(queue_name: &str, last_setlist_path: Option<&Path>) -> String {
    let raw = last_setlist_path
        .and_then(|p| p.file_stem())
        .and_then(|s| s.to_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            let q = queue_name.trim();
            (!q.is_empty() && q != "Show Atual").then_some(q)
        })
        .unwrap_or("setlist_show");

    suggested_pdf_filename_from_title(raw)
}

/// Return current local calendar date formatted for `language`.
pub fn local_date_formatted(language: AppLanguage) -> Option<String> {
    #[cfg(windows)]
    unsafe {
        let st = windows::Win32::System::SystemInformation::GetLocalTime();
        let d = st.wDay as u32;
        let m = st.wMonth as u32;
        let y = st.wYear as u32;
        Some(format_date_for_language(y, m, d, language))
    }
    #[cfg(not(windows))]
    {
        let _ = language;
        None
    }
}

fn format_date_for_language(year: u32, month: u32, day: u32, language: AppLanguage) -> String {
    match language {
        AppLanguage::En => format!("{year:04}-{month:02}-{day:02}"),
        AppLanguage::PtBr | AppLanguage::Es => format!("{day:02}/{month:02}/{year:04}"),
    }
}

/// Build a sanitized `PdfPlaylistDocument` from `entries`.
///
/// - `EntryKind::Song` -> `PdfRow::Song` with contiguous numbering starting at `1`.
/// - `EntryKind::CueText` -> `PdfRow::Pause` (title and spoken text are strictly discarded).
/// - Fails with localized error when there are zero songs in `entries`.
pub fn build_playlist_document(
    entries: &[SetlistEntry],
    title: String,
    language: AppLanguage,
    trim_trailing_silence: bool,
    export_date: Option<String>,
) -> Result<PdfPlaylistDocument, String> {
    let t = strings(language);
    let mut rows = Vec::with_capacity(entries.len());
    let mut song_count = 0usize;
    let mut total_song_duration_sec = 0.0f64;
    let mut known_duration_count = 0usize;
    let mut unknown_duration_count = 0usize;

    for entry in entries {
        match &entry.kind {
            EntryKind::Song => {
                song_count += 1;
                rows.push(PdfRow::Song {
                    number: song_count,
                    title: entry.title.trim().to_string(),
                });
                if let Some(dur) = entry.effective_duration_sec(trim_trailing_silence) {
                    total_song_duration_sec += dur;
                    known_duration_count += 1;
                } else {
                    unknown_duration_count += 1;
                }
            }
            EntryKind::CueText { .. } => {
                rows.push(PdfRow::Pause);
            }
        }
    }

    if song_count == 0 {
        return Err(t.pdf_no_songs_err.to_string());
    }

    let estimated_songs_duration_sec = (known_duration_count > 0 && total_song_duration_sec > 0.0)
        .then_some(total_song_duration_sec);

    Ok(PdfPlaylistDocument {
        title: if title.trim().is_empty() {
            t.pdf_default_title.to_string()
        } else {
            title.trim().to_string()
        },
        language,
        export_date,
        song_count,
        estimated_songs_duration_sec,
        duration_is_approx: unknown_duration_count > 0,
        rows,
    })
}

/// Export the playlist entries directly to an atomic `.pdf` file on disk.
pub fn export_playlist_to_pdf_file(
    path: &Path,
    entries: &[SetlistEntry],
    title: String,
    language: AppLanguage,
    trim_trailing_silence: bool,
) -> Result<(), String> {
    let doc = build_playlist_document(
        entries,
        title,
        language,
        trim_trailing_silence,
        local_date_formatted(language),
    )?;
    let bytes = render_pdf_bytes(&doc);
    write_bytes_atomically(path, &bytes)
}

fn temp_sibling_path(path: &Path) -> PathBuf {
    let mut os = path.as_os_str().to_os_string();
    os.push(".tmp");
    PathBuf::from(os)
}

fn write_bytes_atomically(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let tmp_path = temp_sibling_path(path);
    fs::write(&tmp_path, bytes)
        .map_err(|e| format!("Falha ao gravar arquivo PDF temporário: {e}"))?;
    if path.exists() {
        if let Err(e) = fs::remove_file(path) {
            let _ = fs::remove_file(&tmp_path);
            return Err(format!("Falha ao substituir arquivo PDF existente: {e}"));
        }
    }
    if let Err(e) = fs::rename(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(format!("Falha ao finalizar gravação do PDF: {e}"));
    }
    Ok(())
}

/// Convert a UTF-8 string into Windows-1252 (WinAnsiEncoding) bytes with safe fallbacks.
fn encode_winansi(text: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '\t' | '\n' | '\r' => out.push(b' '),
            '\u{0020}'..='\u{007E}' => out.push(ch as u8),
            '\u{00A0}'..='\u{00FF}' => out.push(ch as u8),
            '€' => out.push(0x80),
            '‚' => out.push(0x82),
            'ƒ' => out.push(0x83),
            '„' => out.push(0x84),
            '…' => out.push(0x85),
            '†' => out.push(0x86),
            '‡' => out.push(0x87),
            'ˆ' => out.push(0x88),
            '‰' => out.push(0x89),
            'Š' => out.push(0x8A),
            '‹' => out.push(0x8B),
            'Œ' => out.push(0x8C),
            'Ž' => out.push(0x8E),
            '‘' => out.push(0x91),
            '’' => out.push(0x92),
            '“' => out.push(0x93),
            '”' => out.push(0x94),
            '•' => out.push(0x95),
            '–' => out.push(0x96),
            '—' => out.push(0x97),
            '˜' => out.push(0x98),
            '™' => out.push(0x99),
            'š' => out.push(0x9A),
            '›' => out.push(0x9B),
            'œ' => out.push(0x9C),
            'ž' => out.push(0x9E),
            'Ÿ' => out.push(0x9F),
            // Ignore invisible joiners / variation selectors / control chars
            c if c.is_control()
                || matches!(c, '\u{200B}'..='\u{200D}' | '\u{FE0E}' | '\u{FE0F}' | '\u{FEFF}') => {}
            // Safe ASCII fallback for any remaining non-WinAnsi Unicode glyph
            _ => out.push(b'?'),
        }
    }
    out
}

/// Escape WinAnsi bytes into a valid 7-bit ASCII PDF literal string `(...)`.
fn pdf_literal_string(text: &str) -> String {
    let bytes = encode_winansi(text);
    let mut out = String::with_capacity(bytes.len() + 2);
    out.push('(');
    for b in bytes {
        match b {
            b'\\' => out.push_str("\\\\"),
            b'(' => out.push_str("\\("),
            b')' => out.push_str("\\)"),
            0x20..=0x7E => out.push(b as char),
            other => {
                let _ = write!(out, "\\{other:03o}");
            }
        }
    }
    out.push(')');
    out
}

/// Approximate Helvetica glyph width in thousandths of an em (slightly conservative).
fn helvetica_char_width_em(ch: char, bold: bool) -> f32 {
    let base = match ch {
        ' ' => 278.0,
        '!' | '|' | '\'' | '.' | ',' | ':' | ';' | 'i' | 'l' | 'I' | 'í' | 'ì' | 'î' | 'ï'
        | 'Í' | 'Ì' | 'Î' | 'Ï' => 278.0,
        'f' | 'j' | 'r' | 't' | '(' | ')' | '[' | ']' | '/' | '\\' | '-' | '"' | '`' => 333.0,
        'k' | 's' | 'v' | 'x' | 'y' | 'z' | 'c' | 'ç' | 'J' | 'L' | 'F' | 'T' | 'Z' => 520.0,
        'm' | 'w' | 'M' | 'W' | 'Œ' | 'œ' | '—' | '…' => 860.0,
        'A'..='Z'
        | 'Á'
        | 'À'
        | 'Â'
        | 'Ã'
        | 'Ä'
        | 'Å'
        | 'Ç'
        | 'É'
        | 'È'
        | 'Ê'
        | 'Ë'
        | 'Ñ'
        | 'Ó'
        | 'Ò'
        | 'Ô'
        | 'Õ'
        | 'Ö'
        | 'Ú'
        | 'Ù'
        | 'Û'
        | 'Ü' => 695.0,
        '0'..='9' => 556.0,
        _ => 565.0,
    };
    if bold {
        base * 1.06
    } else {
        base
    }
}

fn measure_text_width(text: &str, font_size: f32, bold: bool) -> f32 {
    let units: f32 = text
        .chars()
        .map(|c| helvetica_char_width_em(c, bold))
        .sum();
    (units / 1000.0) * font_size * 1.03
}

/// Wrap text cleanly into lines that fit within `max_width` points.
fn wrap_text(text: &str, font_size: f32, bold: bool, max_width: f32) -> Vec<String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return vec![String::new()];
    }
    if measure_text_width(trimmed, font_size, bold) <= max_width {
        return vec![trimmed.to_string()];
    }

    let mut lines: Vec<String> = Vec::new();
    let mut current = String::new();

    for word in trimmed.split_whitespace() {
        if current.is_empty() {
            if measure_text_width(word, font_size, bold) <= max_width {
                current.push_str(word);
            } else {
                // Hard-split overly long token with no spaces
                for ch in word.chars() {
                    let mut candidate = current.clone();
                    candidate.push(ch);
                    if !current.is_empty()
                        && measure_text_width(&candidate, font_size, bold) > max_width
                    {
                        lines.push(current);
                        current = ch.to_string();
                    } else {
                        current.push(ch);
                    }
                }
            }
        } else {
            let mut candidate = current.clone();
            candidate.push(' ');
            candidate.push_str(word);
            if measure_text_width(&candidate, font_size, bold) <= max_width {
                current = candidate;
            } else {
                lines.push(current);
                if measure_text_width(word, font_size, bold) <= max_width {
                    current = word.to_string();
                } else {
                    current = String::new();
                    for ch in word.chars() {
                        let mut cand = current.clone();
                        cand.push(ch);
                        if !current.is_empty()
                            && measure_text_width(&cand, font_size, bold) > max_width
                        {
                            lines.push(current);
                            current = ch.to_string();
                        } else {
                            current.push(ch);
                        }
                    }
                }
            }
        }
    }
    if !current.is_empty() {
        lines.push(current);
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    lines
}

#[derive(Debug, Clone)]
enum LayoutRow {
    Song {
        number: usize,
        lines: Vec<String>,
        height: f32,
        shaded: bool,
    },
    Pause {
        label: String,
        height: f32,
    },
}

impl LayoutRow {
    fn height(&self) -> f32 {
        match self {
            Self::Song { height, .. } | Self::Pause { height, .. } => *height,
        }
    }
}

fn push_text(
    stream: &mut String,
    font: &str,
    size: f32,
    x: f32,
    y: f32,
    rgb: (f32, f32, f32),
    text: &str,
) {
    let lit = pdf_literal_string(text);
    let _ = writeln!(
        stream,
        "BT {font} {size:.2} Tf {:.3} {:.3} {:.3} rg 1 0 0 1 {x:.2} {y:.2} Tm {lit} Tj ET",
        rgb.0, rgb.1, rgb.2
    );
}

fn push_filled_rect(
    stream: &mut String,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    rgb: (f32, f32, f32),
) {
    let _ = writeln!(
        stream,
        "{:.3} {:.3} {:.3} rg {x:.2} {y:.2} {w:.2} {h:.2} re f",
        rgb.0, rgb.1, rgb.2
    );
}

fn push_hline(stream: &mut String, x1: f32, x2: f32, y: f32, width: f32, rgb: (f32, f32, f32)) {
    let _ = writeln!(
        stream,
        "{width:.2} w {:.3} {:.3} {:.3} RG {x1:.2} {y:.2} m {x2:.2} {y:.2} l S",
        rgb.0, rgb.1, rgb.2
    );
}

fn build_metadata_line(doc: &PdfPlaylistDocument) -> String {
    let t = strings(doc.language);
    let mut parts: Vec<String> = Vec::new();
    parts.push(format!("{} {}", doc.song_count, t.song_unit));

    if let Some(dur) = doc.estimated_songs_duration_sec {
        let prefix = if doc.duration_is_approx { "~" } else { "" };
        parts.push(format!(
            "{} {prefix}{}",
            t.pdf_duration_label,
            format_duration_hms(dur)
        ));
    }

    if let Some(ref date) = doc.export_date {
        if !date.trim().is_empty() {
            parts.push(date.trim().to_string());
        }
    }

    parts.join("  •  ")
}

fn render_table_header(stream: &mut String, top_y: f32, language: AppLanguage) -> f32 {
    let t = strings(language);
    let bar_bottom = top_y - TABLE_HEADER_HEIGHT;
    push_filled_rect(
        stream,
        MARGIN_LEFT,
        bar_bottom,
        USABLE_WIDTH,
        TABLE_HEADER_HEIGHT,
        (0.925, 0.937, 0.957),
    );
    push_hline(
        stream,
        MARGIN_LEFT,
        PAGE_WIDTH - MARGIN_RIGHT,
        bar_bottom,
        0.9,
        (0.75, 0.79, 0.85),
    );

    let text_y = bar_bottom + 7.5;
    let num_w = measure_text_width(t.pdf_col_number, 10.0, true);
    let num_x = MARGIN_LEFT + COL_NUM_WIDTH - num_w - 6.0;
    push_text(
        stream,
        "/F2",
        10.0,
        num_x,
        text_y,
        (0.20, 0.25, 0.33),
        t.pdf_col_number,
    );
    push_text(
        stream,
        "/F2",
        10.0,
        COL_SONG_X,
        text_y,
        (0.20, 0.25, 0.33),
        t.pdf_col_song,
    );

    bar_bottom
}

fn render_footer(stream: &mut String, page_num: usize, total_pages: usize, language: AppLanguage) {
    let t = strings(language);
    push_hline(
        stream,
        MARGIN_LEFT,
        PAGE_WIDTH - MARGIN_RIGHT,
        FOOTER_Y + 12.0,
        0.6,
        (0.80, 0.84, 0.89),
    );
    push_text(
        stream,
        "/F1",
        8.5,
        MARGIN_LEFT,
        FOOTER_Y,
        (0.42, 0.46, 0.53),
        "LiveAudio",
    );
    let page_label = t.format_pdf_page(page_num, total_pages);
    let label_w = measure_text_width(&page_label, 8.5, false);
    let right_x = (PAGE_WIDTH - MARGIN_RIGHT - label_w).max(MARGIN_LEFT + 80.0);
    push_text(
        stream,
        "/F1",
        8.5,
        right_x,
        FOOTER_Y,
        (0.42, 0.46, 0.53),
        &page_label,
    );
}

/// Render a `PdfPlaylistDocument` into complete, valid PDF 1.4 bytes.
pub fn render_pdf_bytes(doc: &PdfPlaylistDocument) -> Vec<u8> {
    let t = strings(doc.language);
    let num_digits = if doc.song_count >= 100 { 3 } else { 2 };

    // 1. Precompute wrapped title & layout rows
    let title_lines = wrap_text(&doc.title, 18.0, true, USABLE_WIDTH);
    let meta_line = build_metadata_line(doc);

    let mut layout_rows: Vec<LayoutRow> = Vec::with_capacity(doc.rows.len());
    let mut song_zebra_idx = 0usize;
    for row in &doc.rows {
        match row {
            PdfRow::Song { number, title } => {
                let lines = wrap_text(title, SONG_FONT_SIZE, false, COL_SONG_MAX_WIDTH);
                let text_block_h = (lines.len() as f32) * SONG_LINE_HEIGHT;
                let height = (text_block_h + SONG_ROW_PAD_Y * 2.0).max(26.0);
                let shaded = song_zebra_idx % 2 == 1;
                song_zebra_idx += 1;
                layout_rows.push(LayoutRow::Song {
                    number: *number,
                    lines,
                    height,
                    shaded,
                });
            }
            PdfRow::Pause => {
                layout_rows.push(LayoutRow::Pause {
                    label: t.pdf_pause_label.to_string(),
                    height: PAUSE_ROW_HEIGHT,
                });
            }
        }
    }

    // 2. Paginate layout rows into A4 pages
    let first_page_header_h = (title_lines.len() as f32) * 22.0 + 26.0;
    let first_page_start_y = PAGE_HEIGHT - MARGIN_TOP - first_page_header_h - TABLE_HEADER_HEIGHT;
    let next_page_start_y = PAGE_HEIGHT - MARGIN_TOP - TABLE_HEADER_HEIGHT;

    let mut pages_rows: Vec<Vec<LayoutRow>> = Vec::new();
    let mut cur_page: Vec<LayoutRow> = Vec::new();
    let mut cursor_y = first_page_start_y;

    for lrow in layout_rows {
        let h = lrow.height();
        if !cur_page.is_empty() && (cursor_y - h) < CONTENT_BOTTOM_Y {
            pages_rows.push(cur_page);
            cur_page = Vec::new();
            cursor_y = next_page_start_y;
        }
        cursor_y -= h;
        cur_page.push(lrow);
    }
    if !cur_page.is_empty() || pages_rows.is_empty() {
        pages_rows.push(cur_page);
    }

    let total_pages = pages_rows.len();

    // 3. Build content stream for each page
    let mut page_streams: Vec<String> = Vec::with_capacity(total_pages);
    for (page_idx, rows) in pages_rows.iter().enumerate() {
        let mut s = String::with_capacity(4096);
        let mut y = PAGE_HEIGHT - MARGIN_TOP;

        if page_idx == 0 {
            // Document header (Title + Metadata + Divider)
            for line in &title_lines {
                y -= 18.0;
                push_text(&mut s, "/F2", 18.0, MARGIN_LEFT, y, (0.07, 0.09, 0.13), line);
                y -= 4.0;
            }
            y -= 12.0;
            push_text(
                &mut s,
                "/F1",
                9.5,
                MARGIN_LEFT,
                y,
                (0.36, 0.41, 0.49),
                &meta_line,
            );
            y -= 9.0;
            push_hline(
                &mut s,
                MARGIN_LEFT,
                PAGE_WIDTH - MARGIN_RIGHT,
                y,
                1.4,
                (0.15, 0.20, 0.28),
            );
            y -= 5.0;
        }

        // Table column header (# | Música)
        y = render_table_header(&mut s, y, doc.language);

        // Table body rows
        for row in rows {
            let row_bottom = y - row.height();
            match row {
                LayoutRow::Song {
                    number,
                    lines,
                    height,
                    shaded,
                } => {
                    if *shaded {
                        push_filled_rect(
                            &mut s,
                            MARGIN_LEFT,
                            row_bottom,
                            USABLE_WIDTH,
                            *height,
                            (0.972, 0.980, 0.990),
                        );
                    }

                    let first_baseline = y - SONG_ROW_PAD_Y - 10.5;
                    let num_str = format!("{number:0width$}", width = num_digits);
                    let num_w = measure_text_width(&num_str, 11.5, true);
                    let num_x = MARGIN_LEFT + COL_NUM_WIDTH - num_w - 6.0;
                    push_text(
                        &mut s,
                        "/F2",
                        11.5,
                        num_x,
                        first_baseline,
                        (0.24, 0.30, 0.39),
                        &num_str,
                    );

                    for (li, line) in lines.iter().enumerate() {
                        let line_y = first_baseline - (li as f32) * SONG_LINE_HEIGHT;
                        push_text(
                            &mut s,
                            "/F1",
                            SONG_FONT_SIZE,
                            COL_SONG_X,
                            line_y,
                            (0.06, 0.09, 0.14),
                            line,
                        );
                    }

                    push_hline(
                        &mut s,
                        MARGIN_LEFT,
                        PAGE_WIDTH - MARGIN_RIGHT,
                        row_bottom,
                        0.45,
                        (0.87, 0.90, 0.94),
                    );
                }
                LayoutRow::Pause { label, height } => {
                    // Subtle tinted band + left accent bar so stage breaks stand out clearly
                    push_filled_rect(
                        &mut s,
                        MARGIN_LEFT,
                        row_bottom,
                        USABLE_WIDTH,
                        *height,
                        (0.945, 0.955, 0.968),
                    );
                    push_filled_rect(
                        &mut s,
                        MARGIN_LEFT,
                        row_bottom,
                        3.0,
                        *height,
                        (0.55, 0.62, 0.72),
                    );

                    let baseline = row_bottom + 7.5;
                    let dash = "—";
                    let dash_w = measure_text_width(dash, PAUSE_FONT_SIZE, false);
                    let dash_x = MARGIN_LEFT + COL_NUM_WIDTH - dash_w - 6.0;
                    push_text(
                        &mut s,
                        "/F1",
                        PAUSE_FONT_SIZE,
                        dash_x,
                        baseline,
                        (0.45, 0.51, 0.59),
                        dash,
                    );
                    push_text(
                        &mut s,
                        "/F3",
                        PAUSE_FONT_SIZE,
                        COL_SONG_X,
                        baseline,
                        (0.32, 0.38, 0.47),
                        label,
                    );

                    push_hline(
                        &mut s,
                        MARGIN_LEFT,
                        PAGE_WIDTH - MARGIN_RIGHT,
                        row_bottom,
                        0.45,
                        (0.83, 0.87, 0.92),
                    );
                }
            }
            y = row_bottom;
        }

        render_footer(&mut s, page_idx + 1, total_pages, doc.language);
        page_streams.push(s);
    }

    // 4. Assemble PDF 1.4 binary with exact xref byte offsets
    assemble_pdf_1_4(&page_streams)
}

fn assemble_pdf_1_4(page_streams: &[String]) -> Vec<u8> {
    let page_count = page_streams.len();
    let total_objects = 5 + page_count * 2;
    let mut out: Vec<u8> = Vec::with_capacity(2048 + page_count * 4096);
    let mut offsets: Vec<usize> = vec![0; total_objects + 1];

    // Header + standard binary marker comment
    out.extend_from_slice(b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n");

    let mut write_obj = |id: usize, body: &[u8]| {
        offsets[id] = out.len();
        out.extend_from_slice(format!("{id} 0 obj\n").as_bytes());
        out.extend_from_slice(body);
        out.extend_from_slice(b"\nendobj\n");
    };

    // 1: Catalog
    write_obj(1, b"<< /Type /Catalog /Pages 2 0 R >>");

    // 2: Pages
    let mut kids = String::new();
    for i in 0..page_count {
        let page_obj_id = 7 + i * 2;
        if !kids.is_empty() {
            kids.push(' ');
        }
        let _ = write!(kids, "{page_obj_id} 0 R");
    }
    let pages_dict = format!("<< /Type /Pages /Kids [{kids}] /Count {page_count} >>");
    write_obj(2, pages_dict.as_bytes());

    // 3..5: Standard 14 Type1 Helvetica fonts with WinAnsiEncoding
    write_obj(
        3,
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>",
    );
    write_obj(
        4,
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold /Encoding /WinAnsiEncoding >>",
    );
    write_obj(
        5,
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Oblique /Encoding /WinAnsiEncoding >>",
    );

    // Per-page content stream + Page dictionary
    for (i, stream) in page_streams.iter().enumerate() {
        let content_id = 6 + i * 2;
        let page_id = 7 + i * 2;

        let stream_bytes = stream.as_bytes();
        let mut content_obj = Vec::with_capacity(stream_bytes.len() + 64);
        content_obj.extend_from_slice(
            format!("<< /Length {} >>\nstream\n", stream_bytes.len()).as_bytes(),
        );
        content_obj.extend_from_slice(stream_bytes);
        content_obj.extend_from_slice(b"endstream");
        write_obj(content_id, &content_obj);

        let page_dict = format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {PAGE_WIDTH:.2} {PAGE_HEIGHT:.2}] \
             /Resources << /Font << /F1 3 0 R /F2 4 0 R /F3 5 0 R >> >> \
             /Contents {content_id} 0 R >>"
        );
        write_obj(page_id, page_dict.as_bytes());
    }

    // Cross-reference table
    let xref_offset = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n", total_objects + 1).as_bytes());
    out.extend_from_slice(b"0000000000 65535 f \n");
    for offset in &offsets[1..] {
        out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }

    // Trailer
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_offset}\n%%EOF\n",
            total_objects + 1
        )
        .as_bytes(),
    );

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::setlist::{EndBehavior, DEFAULT_CUE_SPEAKING_RATE};

    fn make_song(id: u64, title: &str, duration_sec: Option<f64>) -> SetlistEntry {
        SetlistEntry {
            id,
            kind: EntryKind::Song,
            path: PathBuf::from(format!("{title}.wav")),
            fallback_path: None,
            title: title.to_string(),
            trim_r_db: 0.0,
            trim_l_db: 0.0,
            pitch_semitones: 0,
            end_behavior: None,
            video_window: None,
            cached_duration_sec: duration_sec,
            metadata: None,
            missing_on_disk: false,
        }
    }

    fn make_cue(id: u64, title: &str, text: &str) -> SetlistEntry {
        SetlistEntry {
            id,
            kind: EntryKind::CueText {
                text: text.to_string(),
                speaking_rate: DEFAULT_CUE_SPEAKING_RATE,
            },
            path: PathBuf::new(),
            fallback_path: None,
            title: title.to_string(),
            trim_r_db: 0.0,
            trim_l_db: 0.0,
            pitch_semitones: 0,
            end_behavior: Some(EndBehavior::StopAtEnd),
            video_window: None,
            cached_duration_sec: Some(8.0),
            metadata: None,
            missing_on_disk: false,
        }
    }

    #[test]
    fn test_cues_become_localized_pause_and_never_leak_text_or_title() {
        let entries = vec![
            make_song(1, "Abertura (Ao Vivo)", Some(180.0)),
            make_cue(
                2,
                "SEGREDO_TITULO_L",
                "ATENCAO_BANDA_TROCAR_VIOLAO_AFINACAO_DROP_D",
            ),
            make_song(3, "Coração Partido", Some(210.0)),
            make_cue(4, "OUTRA_GUIA_PRIVADA", "CONTA_QUATRO_NO_CHIMBAL"),
            make_song(5, "Evidências", Some(240.0)),
        ];

        // PT-BR
        let doc_pt = build_playlist_document(
            &entries,
            "Show Sábado".to_string(),
            AppLanguage::PtBr,
            true,
            Some("30/12/2026".to_string()),
        )
        .expect("should build PT-BR doc");

        assert_eq!(doc_pt.song_count, 3);
        assert_eq!(doc_pt.estimated_songs_duration_sec, Some(630.0));
        assert_eq!(
            doc_pt.rows,
            vec![
                PdfRow::Song {
                    number: 1,
                    title: "Abertura (Ao Vivo)".to_string(),
                },
                PdfRow::Pause,
                PdfRow::Song {
                    number: 2,
                    title: "Coração Partido".to_string(),
                },
                PdfRow::Pause,
                PdfRow::Song {
                    number: 3,
                    title: "Evidências".to_string(),
                },
            ]
        );

        let pdf_pt = render_pdf_bytes(&doc_pt);
        let text_pt = String::from_utf8_lossy(&pdf_pt);
        assert!(text_pt.starts_with("%PDF-1.4\n"));
        assert!(text_pt.ends_with("%%EOF\n"));
        assert!(text_pt.contains("(Pausa) Tj"));
        assert!(!text_pt.contains("SEGREDO_TITULO_L"));
        assert!(!text_pt.contains("ATENCAO_BANDA_TROCAR_VIOLAO_AFINACAO_DROP_D"));
        assert!(!text_pt.contains("OUTRA_GUIA_PRIVADA"));
        assert!(!text_pt.contains("CONTA_QUATRO_NO_CHIMBAL"));
        // Verify contiguous renumbering 01, 02, 03 (no 04/05)
        assert!(text_pt.contains("(01) Tj"));
        assert!(text_pt.contains("(02) Tj"));
        assert!(text_pt.contains("(03) Tj"));
        assert!(!text_pt.contains("(04) Tj"));

        // EN -> Pause
        let doc_en = build_playlist_document(
            &entries,
            "Saturday Show".to_string(),
            AppLanguage::En,
            true,
            Some("2026-12-30".to_string()),
        )
        .expect("should build EN doc");
        let pdf_en = render_pdf_bytes(&doc_en);
        let text_en = String::from_utf8_lossy(&pdf_en);
        assert!(text_en.contains("(Pause) Tj"));
        assert!(text_en.contains("(Song) Tj"));

        // ES -> Pausa
        let doc_es = build_playlist_document(
            &entries,
            "Show Sábado".to_string(),
            AppLanguage::Es,
            true,
            Some("30/12/2026".to_string()),
        )
        .expect("should build ES doc");
        let pdf_es = render_pdf_bytes(&doc_es);
        let text_es = String::from_utf8_lossy(&pdf_es);
        assert!(text_es.contains("(Pausa) Tj"));
    }

    #[test]
    fn test_empty_or_cue_only_playlist_returns_error() {
        let empty: Vec<SetlistEntry> = vec![];
        assert!(build_playlist_document(
            &empty,
            "Vazio".to_string(),
            AppLanguage::PtBr,
            true,
            None,
        )
        .is_err());

        let only_cues = vec![make_cue(1, "Fala", "Boa noite pessoal")];
        assert!(build_playlist_document(
            &only_cues,
            "Só guias".to_string(),
            AppLanguage::En,
            true,
            None,
        )
        .is_err());
    }

    #[test]
    fn test_winansi_encoding_and_pdf_escaping() {
        // Parentheses and backslash must be escaped; Latin-1 chars become octal escapes
        let lit = pdf_literal_string(r"Coração (Ao Vivo) \ Época — São João");
        assert!(lit.starts_with('(') && lit.ends_with(')'));
        assert!(lit.contains(r"\(Ao Vivo\)"));
        assert!(lit.contains(r"\\"));
        // 'ç' = 0xE7 = octal 347, 'ã' = 0xE3 = octal 343, '—' = 0x97 = octal 227
        assert!(lit.contains(r"\347"));
        assert!(lit.contains(r"\343"));
        assert!(lit.contains(r"\227"));
    }

    #[test]
    fn test_multipage_pagination_and_valid_xref_offsets() {
        let mut entries = Vec::new();
        for i in 1..=65 {
            entries.push(make_song(
                i as u64,
                &format!("Música Número {i:02} — Versão Completa de Palco"),
                Some(200.0),
            ));
            if i % 10 == 0 {
                entries.push(make_cue(
                    1000 + i as u64,
                    "Fala secreta",
                    "Texto secreto do fone L",
                ));
            }
        }

        let doc = build_playlist_document(
            &entries,
            "Show Festival Completo".to_string(),
            AppLanguage::PtBr,
            true,
            Some("30/12/2026".to_string()),
        )
        .expect("should build multi-page doc");

        let pdf = render_pdf_bytes(&doc);
        let text = String::from_utf8_lossy(&pdf);

        // Must have multiple pages (/Count >= 2)
        assert!(
            text.contains("/Count 3") || text.contains("/Count 2") || text.contains("/Count 4"),
            "expected multi-page PDF for 65 songs + 6 pauses"
        );
        assert!(text.contains("xref\n"));
        assert!(text.contains("trailer\n"));
        assert!(text.contains("startxref\n"));
        assert!(!text.contains("Fala secreta"));
        assert!(!text.contains("Texto secreto do fone L"));

        // Verify startxref points directly to `xref\n`
        let startxref_idx = text.rfind("startxref\n").expect("startxref present");
        let after = &text[startxref_idx + "startxref\n".len()..];
        let offset_str = after.lines().next().expect("offset line");
        let xref_pos: usize = offset_str.parse().expect("valid integer xref offset");
        assert_eq!(&pdf[xref_pos..xref_pos + 5], b"xref\n");

        // Verify every object entry in xref points directly to `<id> 0 obj`
        let xref_section = &text[xref_pos..startxref_idx];
        let mut obj_id = 0usize;
        for line in xref_section.lines().skip(2) {
            if line.ends_with(" f ") {
                obj_id += 1;
                continue;
            }
            if line.ends_with(" n ") {
                let off: usize = line[..10].parse().expect("10-digit offset");
                let expected = format!("{obj_id} 0 obj\n");
                assert_eq!(
                    &pdf[off..off + expected.len()],
                    expected.as_bytes(),
                    "xref offset mismatch for object {obj_id}"
                );
                obj_id += 1;
            }
        }
    }

    #[test]
    fn test_atomic_file_export_writes_valid_pdf() {
        let dir = std::env::temp_dir().join(format!(
            "liveaudio_pdf_test_{}",
            std::process::id()
        ));
        let _ = fs::create_dir_all(&dir);
        let target = dir.join("repertorio_teste.pdf");

        let entries = vec![
            make_song(1, "Introdução", Some(90.0)),
            make_cue(2, "Guia", "Falar com o público"),
            make_song(3, "Final Épico", Some(240.0)),
        ];

        export_playlist_to_pdf_file(
            &target,
            &entries,
            "Show Teste".to_string(),
            AppLanguage::PtBr,
            true,
        )
        .expect("PDF export should succeed");

        let bytes = fs::read(&target).expect("exported PDF readable");
        assert!(bytes.starts_with(b"%PDF-1.4\n"));
        assert!(bytes.ends_with(b"%%EOF\n"));
        assert!(!temp_sibling_path(&target).exists());

        let _ = fs::remove_file(&target);
        let _ = fs::remove_dir(&dir);
    }

    #[test]
    fn test_resolve_title_and_suggested_filename() {
        assert_eq!(
            resolve_pdf_title(
                "Show Atual",
                Some(Path::new(r"C:\Shows\Noite_de_Gala.json")),
                AppLanguage::PtBr
            ),
            "Noite de Gala"
        );
        assert_eq!(
            resolve_pdf_title("Show Atual", None, AppLanguage::En),
            "Show Setlist"
        );
        assert_eq!(
            suggested_pdf_filename(
                "Show Atual",
                Some(Path::new(r"C:\Shows\Show_Sábado.json"))
            ),
            "Show_Sábado.pdf"
        );
        assert_eq!(
            suggested_pdf_filename("Show: Sábado / Ao Vivo", None),
            "Show_ Sábado _ Ao Vivo.pdf"
        );
        assert_eq!(
            suggested_pdf_filename_from_title("Festival de Verão 2026"),
            "Festival de Verão 2026.pdf"
        );
        assert_eq!(
            suggested_pdf_filename_from_title("   ...   "),
            "setlist_show.pdf"
        );
    }
}
