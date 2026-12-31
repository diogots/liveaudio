//! Compile-time checked internationalization (PT-BR, EN, ES) for LiveAudio Desktop.
//!
//! All fixed labels are `&'static str` so the 60 FPS egui render loop incurs zero
//! per-frame heap allocations for static UI strings.

use serde::{Deserialize, Serialize};

/// Supported desktop UI languages (persisted in `config.json`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum AppLanguage {
    #[default]
    PtBr,
    En,
    Es,
}

impl AppLanguage {
    pub const ALL: [Self; 3] = [Self::PtBr, Self::En, Self::Es];

    /// Native display name shown inside the Settings dialog regardless of active language.
    pub const fn native_name(self) -> &'static str {
        match self {
            Self::PtBr => "Português (Brasil)",
            Self::En => "English",
            Self::Es => "Español",
        }
    }

    /// Preferred BCP-47 primary/exact prefixes for Windows WinRT TTS voice matching.
    pub const fn tts_voice_prefixes(self) -> (&'static str, &'static str) {
        match self {
            Self::PtBr => ("pt-br", "pt"),
            Self::En => ("en-us", "en"),
            Self::Es => ("es-es", "es"),
        }
    }
}

/// Complete catalog of localized UI strings for LiveAudio Desktop.
pub struct Strings {
    // Window titles
    pub app_window_title: &'static str,
    pub video_window_title_prefix: &'static str,

    // Header & status
    pub stage_locked: &'static str,
    pub lock_stage: &'static str,
    pub hide_output: &'static str,
    pub output_soundcheck: &'static str,
    pub settings_btn: &'static str,
    pub settings_tooltip: &'static str,
    pub reset_btn: &'static str,
    pub cpu_peak_word: &'static str,
    pub engine_inactive: &'static str,
    pub err_stop_before_replace_setlist: &'static str,

    // Soundcheck / output panel
    pub default_device: &'static str,
    pub default_suffix: &'static str,
    pub apply_btn: &'static str,
    pub stop_test_l: &'static str,
    pub test_l: &'static str,
    pub stop_test_r: &'static str,
    pub test_r: &'static str,

    // Now playing / transport
    pub no_song_in_list: &'static str,
    pub end_of_setlist: &'static str,
    pub status_waiting_speech: &'static str,
    pub status_next_in_prefix: &'static str,
    pub status_stopped: &'static str,
    pub status_playing: &'static str,
    pub status_fade_out: &'static str,
    pub up_next_prefix: &'static str,
    pub hold_waiting_banner: &'static str,
    pub hold_armed_banner: &'static str,
    pub decoding_status: &'static str,
    pub pitching_status: &'static str,
    pub btn_prev: &'static str,
    pub btn_play: &'static str,
    pub btn_stop: &'static str,
    pub btn_next: &'static str,
    pub btn_panic_stop: &'static str,
    pub btn_resume_queue: &'static str,
    pub btn_holding_end: &'static str,
    pub btn_hold_idle: &'static str,
    pub hold_tooltip: &'static str,

    // Mixer & pitch
    pub channel_l_label: &'static str,
    pub channel_r_label: &'static str,
    pub muted_l_btn: &'static str,
    pub mute_l_btn: &'static str,
    pub vol_l_label: &'static str,
    pub muted_r_btn: &'static str,
    pub mute_r_btn: &'static str,
    pub vol_r_label: &'static str,
    pub pitch_vs_label: &'static str,
    pub pitch_down_tooltip: &'static str,
    pub pitch_up_tooltip: &'static str,
    pub pitch_reset_tooltip: &'static str,
    pub pitch_stop_to_edit: &'static str,

    // Setlist column
    pub setlist_heading: &'static str,
    pub song_unit: &'static str,
    pub of_word: &'static str,
    pub show_total_label: &'static str,
    pub show_remaining_label: &'static str,
    pub show_eta_label: &'static str,
    pub show_probing_label: &'static str,
    pub show_duration_tooltip: &'static str,
    pub add_btn: &'static str,
    pub add_cue_btn: &'static str,
    pub add_cue_tooltip: &'static str,
    pub open_setlist_btn: &'static str,
    pub save_btn: &'static str,
    pub export_pdf_btn: &'static str,
    pub export_pdf_tooltip: &'static str,
    pub dialog_audio_video_filter: &'static str,
    pub dialog_setlist_filter: &'static str,
    pub dialog_pdf_filter: &'static str,
    pub pdf_col_number: &'static str,
    pub pdf_col_song: &'static str,
    pub pdf_pause_label: &'static str,
    pub pdf_default_title: &'static str,
    pub pdf_duration_label: &'static str,
    pub pdf_page_word: &'static str,
    pub pdf_no_songs_err: &'static str,
    pub pdf_dialog_title: &'static str,
    pub pdf_dialog_subtitle: &'static str,
    pub pdf_dialog_show_title_label: &'static str,
    pub pdf_dialog_show_title_placeholder: &'static str,
    pub pdf_dialog_confirm_btn: &'static str,
    pub default_end_label: &'static str,
    pub end_behavior_stop: &'static str,
    pub end_behavior_segue: &'static str,
    pub interval_prefix: &'static str,
    pub interval_tooltip: &'static str,
    pub trim_silence_checkbox: &'static str,
    pub trim_silence_tooltip: &'static str,
    pub tts_preroll_checkbox: &'static str,
    pub tts_preroll_tooltip: &'static str,
    pub show_video_checkbox: &'static str,
    pub show_video_tooltip: &'static str,
    pub keyboard_hints: &'static str,
    pub search_placeholder: &'static str,
    pub clear_search_tooltip: &'static str,
    pub clear_search_btn: &'static str,
    pub empty_list_title: &'static str,
    pub empty_list_subtitle: &'static str,
    pub no_match_prefix: &'static str,

    // Setlist row badges & actions
    pub badge_missing: &'static str,
    pub badge_loading: &'static str,
    pub badge_playing: &'static str,
    pub badge_armed: &'static str,
    pub badge_next: &'static str,
    pub badge_queue: &'static str,
    pub badge_cue_l: &'static str,
    pub cue_only_l_tag: &'static str,
    pub cue_trim_l_prefix: &'static str,
    pub cue_trim_l_tooltip: &'static str,
    pub edit_cue_tooltip: &'static str,
    pub synthesizing_cue_status: &'static str,
    pub cue_dialog_new_title: &'static str,
    pub cue_dialog_edit_title: &'static str,
    pub cue_dialog_subtitle: &'static str,
    pub cue_title_label: &'static str,
    pub cue_title_placeholder: &'static str,
    pub cue_text_label: &'static str,
    pub cue_text_placeholder: &'static str,
    pub cue_speed_label: &'static str,
    pub cue_insert_pos_label: &'static str,
    pub cue_insert_after_current: &'static str,
    pub cue_insert_at_end: &'static str,
    pub cue_default_pause_note: &'static str,
    pub cue_save_btn: &'static str,
    pub cue_insert_btn: &'static str,
    pub cancel_btn: &'static str,
    pub cue_empty_text_err: &'static str,
    pub row_click_playing_tooltip: &'static str,
    pub row_click_stopped_tooltip: &'static str,
    pub remove_from_list_tooltip: &'static str,
    pub clear_search_to_reorder_tooltip: &'static str,
    pub move_down_tooltip: &'static str,
    pub move_up_tooltip: &'static str,
    pub row_end_segue_tooltip: &'static str,
    pub row_end_stop_tooltip: &'static str,
    pub vid_on_label: &'static str,
    pub vid_off_label: &'static str,
    pub vid_force_on_tooltip: &'static str,
    pub vid_default_on_tooltip: &'static str,
    pub vid_force_off_tooltip: &'static str,
    pub vid_default_off_tooltip: &'static str,
    pub mono_only_r_tag: &'static str,
    pub pitch_drag_prefix: &'static str,
    pub pitch_drag_tooltip: &'static str,

    // Video overlay window
    pub video_unavailable_prefix: &'static str,
    pub video_hover_hint: &'static str,

    // Settings modal dialog
    pub settings_dialog_title: &'static str,
    pub settings_theme_section: &'static str,
    pub settings_theme_desc: &'static str,
    pub theme_system_label: &'static str,
    pub theme_dark_label: &'static str,
    pub theme_light_label: &'static str,
    pub settings_language_section: &'static str,
    pub settings_language_desc: &'static str,
    pub settings_saved_note: &'static str,
    pub close_btn: &'static str,
}

impl Strings {
    pub fn format_setlist_heading(&self, total: usize, matching: usize, filtered: bool) -> String {
        if filtered {
            format!(
                "{} ({matching} {} {total} {})",
                self.setlist_heading, self.of_word, self.song_unit
            )
        } else {
            format!("{} ({total} {})", self.setlist_heading, self.song_unit)
        }
    }

    pub fn format_cpu(&self, load_pct: f32, max_pct: f32) -> String {
        format!(
            "CPU: {:.1}% ({} {:.1}%)",
            load_pct, self.cpu_peak_word, max_pct
        )
    }

    pub fn format_next_in(&self, secs: f32) -> String {
        format!("{} {:.1}s", self.status_next_in_prefix, secs)
    }

    pub fn format_up_next(&self, title: &str) -> String {
        format!("{} {title}", self.up_next_prefix)
    }

    pub fn format_no_match(&self, query: &str) -> String {
        format!("{} \"{query}\"", self.no_match_prefix)
    }

    pub fn format_pdf_page(&self, current: usize, total: usize) -> String {
        format!("{} {current} {} {total}", self.pdf_page_word, self.of_word)
    }
}

pub const fn strings(lang: AppLanguage) -> &'static Strings {
    match lang {
        AppLanguage::PtBr => &PT_BR,
        AppLanguage::En => &EN,
        AppLanguage::Es => &ES,
    }
}

const PT_BR: Strings = Strings {
    app_window_title: "LiveAudio — Player de VS (L = Click | R = VS)",
    video_window_title_prefix: "LiveAudio Vídeo —",

    stage_locked: "Palco Travado",
    lock_stage: "Travar Palco",
    hide_output: "Ocultar Saída",
    output_soundcheck: "Saída / Soundcheck",
    settings_btn: "Configurações",
    settings_tooltip: "Abrir configurações de tema e idioma",
    reset_btn: "Reset",
    cpu_peak_word: "pico",
    engine_inactive: "Engine de áudio inativa",
    err_stop_before_replace_setlist: "Pare a música atual antes de substituir o setlist completo.",

    default_device: "Dispositivo Padrão",
    default_suffix: "(Padrão)",
    apply_btn: "Aplicar",
    stop_test_l: "PARAR L (CLICK)",
    test_l: "TESTAR L (CLICK)",
    stop_test_r: "PARAR R (VS)",
    test_r: "TESTAR R (VS)",

    no_song_in_list: "Nenhuma música na lista",
    end_of_setlist: "Fim do setlist",
    status_waiting_speech: "⏸ AGUARDANDO FALA",
    status_next_in_prefix: "⏳ PRÓXIMA EM",
    status_stopped: "■ PARADO",
    status_playing: "▶ TOCANDO",
    status_fade_out: "↘ FADE OUT",
    up_next_prefix: "⏭ PRÓXIMA:",
    hold_waiting_banner: "  [EM ESPERA — clique em RETOMAR ▶ para disparar]",
    hold_armed_banner: "  [ESPERA ARMADA — vai pausar ao fim desta faixa]",
    decoding_status: "  ⏳ Decodificando...",
    pitching_status: "  ⏳ Ajustando tom (VS)...",
    btn_prev: "⏮ ANT",
    btn_play: "▶ PLAY",
    btn_stop: "■ STOP",
    btn_next: "⏭ PRÓX",
    btn_panic_stop: "⚠ PANIC STOP [Esc]",
    btn_resume_queue: "RETOMAR FILA [H]",
    btn_holding_end: "ESPERANDO FIM [H]",
    btn_hold_idle: "ESPERAR / ▶ [H]",
    hold_tooltip: "Pausa o disparo automático ao fim da faixa atual (para o cantor falar). Clique novamente para retomar a sequência.",

    channel_l_label: "CANAL L — CLICK / GUIA (IEM)",
    channel_r_label: "CANAL R — VS MONO (PA / Limiter -1dB)",
    muted_l_btn: "MUTADO [M]",
    mute_l_btn: "MUTE L [M]",
    vol_l_label: "Vol L",
    muted_r_btn: "MUTADO [Shift+M]",
    mute_r_btn: "MUTE R [Shift+M]",
    vol_r_label: "Vol R",
    pitch_vs_label: "Tom VS (R):",
    pitch_down_tooltip: "Descer 1 semitom no Canal R (antes de dar Play)",
    pitch_up_tooltip: "Subir 1 semitom no Canal R (antes de dar Play)",
    pitch_reset_tooltip: "Voltar ao tom original (bypass 0% CPU)",
    pitch_stop_to_edit: "(pare para alterar)",

    setlist_heading: "Lista de Execução",
    song_unit: "música(s)",
    of_word: "de",
    show_total_label: "Show:",
    show_remaining_label: "Restam:",
    show_eta_label: "Termina ~",
    show_probing_label: "calculando...",
    show_duration_tooltip: "Tempo estimado do setlist completo, tempo restante a partir da faixa atual (incluindo orientações L e intervalos Segue) e horário previsto de término.",
    add_btn: "Adicionar",
    add_cue_btn: "Orientação L",
    add_cue_tooltip: "Inserir orientação falada (TTS) que sai exclusivamente no canal L (Click/Fone), sem vazar para o P.A.",
    open_setlist_btn: "Abrir Setlist",
    save_btn: "Salvar",
    export_pdf_btn: "PDF",
    export_pdf_tooltip: "Exportar lista de músicas para PDF (substitui orientações L por 'Pausa')",
    dialog_audio_video_filter: "Áudio / Vídeo VS",
    dialog_setlist_filter: "Setlist LiveAudio",
    dialog_pdf_filter: "Documento PDF",
    pdf_col_number: "#",
    pdf_col_song: "Música",
    pdf_pause_label: "Pausa",
    pdf_default_title: "Repertório do Show",
    pdf_duration_label: "Duração estimada:",
    pdf_page_word: "Página",
    pdf_no_songs_err: "Nenhuma música na playlist para exportar para PDF.",
    pdf_dialog_title: "Exportar Playlist para PDF",
    pdf_dialog_subtitle: "Informe o título do show que aparecerá no cabeçalho do PDF. Orientações L serão substituídas por 'Pausa'.",
    pdf_dialog_show_title_label: "Título do show:",
    pdf_dialog_show_title_placeholder: "Ex.: Show Sábado — Espaço Cultural",
    pdf_dialog_confirm_btn: "Exportar PDF",
    default_end_label: "Padrão ao fim:",
    end_behavior_stop: "Pausar (Stop at End)",
    end_behavior_segue: "Auto-Próxima (Segue)",
    interval_prefix: "Intervalo: ",
    interval_tooltip: "Tempo de pausa (em segundos) entre o fim de uma música e o início automático da próxima no modo Segue.",
    trim_silence_checkbox: "Pular silêncio final (VS)",
    trim_silence_tooltip: "Analisa o canal R (VS) do fim para o começo (-45 dBFS + margem de 400 ms) para pular longos silêncios ou clicks finais.",
    tts_preroll_checkbox: "Anunciar nome no Click (1,5x)",
    tts_preroll_tooltip: "Pré-roll com voz sintetizada em memória e enviada exclusivamente ao canal L (Click). Zero vazamento no P.A.",
    show_video_checkbox: "Exibir vídeo (MP4)",
    show_video_tooltip: "Abre janela separada sobreposta com o vídeo (máx. 720p) sincronizado ao áudio quando uma faixa .mp4 inicia e fecha automaticamente ao terminar.",
    keyboard_hints: "Cima/Baixo deslizar • End fim • Home atual • Enter tocar/fila • Esq/Dir ant/próx",
    search_placeholder: "Buscar música no setlist... [Ctrl+F]",
    clear_search_tooltip: "Limpar busca [Esc]",
    clear_search_btn: "Limpar busca",
    empty_list_title: "Lista vazia",
    empty_list_subtitle: "Clique em '+ Adicionar', arraste arquivos WAV/FLAC/MP3/WMA aqui\nou dê duplo clique em um arquivo no Explorer.",
    no_match_prefix: "Nenhuma música encontrada para",

    badge_missing: "AUSENTE",
    badge_loading: "LENDO...",
    badge_playing: "TOCANDO",
    badge_armed: "ARMADA",
    badge_next: "PRÓXIMA",
    badge_queue: "FILA",
    badge_cue_l: "GUIA L",
    cue_only_l_tag: "SÓ L (R = SILÊNCIO)",
    cue_trim_l_prefix: "Guia L ",
    cue_trim_l_tooltip: "Ajuste de volume individual desta orientação exclusivamente no Canal L (-12 a +6 dB)",
    edit_cue_tooltip: "Editar texto e velocidade da orientação",
    synthesizing_cue_status: "  ⏳ Sintetizando orientação (L)...",
    cue_dialog_new_title: "Nova Orientação de Áudio (Canal L)",
    cue_dialog_edit_title: "Editar Orientação de Áudio (Canal L)",
    cue_dialog_subtitle: "O texto abaixo será falado offline via TTS exclusivamente no canal L (Fone/Click), com silêncio absoluto no P.A. (canal R).",
    cue_title_label: "Título curto (opcional):",
    cue_title_placeholder: "Ex.: Troca de violão (se vazio, usa o início do texto)",
    cue_text_label: "Texto da orientação (falado integralmente no fone):",
    cue_text_placeholder: "Ex.: Atenção banda, trocar violão para afinação em Ré e entrar direto no quatro.",
    cue_speed_label: "Velocidade da fala:",
    cue_insert_pos_label: "Inserir na lista:",
    cue_insert_after_current: "Logo após a faixa atual / selecionada",
    cue_insert_at_end: "No final da lista",
    cue_default_pause_note: "Padrão ao terminar: Pausar (Stop at End) — alternável no card.",
    cue_save_btn: "Salvar",
    cue_insert_btn: "Inserir na Setlist",
    cancel_btn: "Cancelar",
    cue_empty_text_err: "Digite o texto da orientação antes de salvar.",
    row_click_playing_tooltip: "Clique para colocar como PRÓXIMA na fila (sem interromper)",
    row_click_stopped_tooltip: "Clique para tocar imediatamente",
    remove_from_list_tooltip: "Remover da lista",
    clear_search_to_reorder_tooltip: "Limpe a busca para reordenar",
    move_down_tooltip: "Descer na lista",
    move_up_tooltip: "Subir na lista",
    row_end_segue_tooltip: "Fim da faixa: Auto-Próxima (clique para alternar)",
    row_end_stop_tooltip: "Fim da faixa: Pausar ao Fim (clique para alternar)",
    vid_on_label: "VID",
    vid_off_label: "SEM VID",
    vid_force_on_tooltip: "Janela de vídeo: FORÇAR LIGADA nesta música (clique para alternar)",
    vid_default_on_tooltip: "Janela de vídeo: LIGADA (padrão global — clique para alternar)",
    vid_force_off_tooltip: "Janela de vídeo: FORÇAR DESLIGADA nesta música (clique para alternar)",
    vid_default_off_tooltip: "Janela de vídeo: DESLIGADA (padrão global — clique para alternar)",
    mono_only_r_tag: "MONO (só R)",
    pitch_drag_prefix: "Tom ",
    pitch_drag_tooltip: "Ajuste de tom por música (-6 a +6 semitons no Canal R, salvo no setlist .json)",

    video_unavailable_prefix: "Vídeo indisponível (áudio segue normal):",
    video_hover_hint: "F11: Tela cheia • Espaço: Stop • Esc/F12: Panic Stop • H: Esperar • X: Ocultar só o vídeo",

    settings_dialog_title: "Configurações",
    settings_theme_section: "Tema da Interface",
    settings_theme_desc: "Escolha o tema com alto contraste adequado ao seu ambiente de palco ou ensaio.",
    theme_system_label: "Seguir Sistema",
    theme_dark_label: "Escuro",
    theme_light_label: "Claro",
    settings_language_section: "Idioma / Language / Idioma",
    settings_language_desc: "Aplica-se imediatamente à interface e à prioridade de voz do anúncio no Click (TTS).",
    settings_saved_note: "As alterações são aplicadas e salvas automaticamente.",
    close_btn: "Fechar",
};

const EN: Strings = Strings {
    app_window_title: "LiveAudio — Live Backing Track Player (L = Click | R = VS)",
    video_window_title_prefix: "LiveAudio Video —",

    stage_locked: "Stage Locked",
    lock_stage: "Lock Stage",
    hide_output: "Hide Output",
    output_soundcheck: "Output / Soundcheck",
    settings_btn: "Settings",
    settings_tooltip: "Open theme and language settings",
    reset_btn: "Reset",
    cpu_peak_word: "peak",
    engine_inactive: "Audio engine inactive",
    err_stop_before_replace_setlist: "Stop the current track before replacing the full setlist.",

    default_device: "Default Device",
    default_suffix: "(Default)",
    apply_btn: "Apply",
    stop_test_l: "STOP L (CLICK)",
    test_l: "TEST L (CLICK)",
    stop_test_r: "STOP R (VS)",
    test_r: "TEST R (VS)",

    no_song_in_list: "No songs in setlist",
    end_of_setlist: "End of setlist",
    status_waiting_speech: "⏸ HOLDING FOR TALK",
    status_next_in_prefix: "⏳ NEXT IN",
    status_stopped: "■ STOPPED",
    status_playing: "▶ PLAYING",
    status_fade_out: "↘ FADE OUT",
    up_next_prefix: "⏭ UP NEXT:",
    hold_waiting_banner: "  [ON HOLD — click RESUME ▶ to trigger]",
    hold_armed_banner: "  [HOLD ARMED — will pause after this track]",
    decoding_status: "  ⏳ Decoding...",
    pitching_status: "  ⏳ Shifting pitch (VS)...",
    btn_prev: "⏮ PREV",
    btn_play: "▶ PLAY",
    btn_stop: "■ STOP",
    btn_next: "⏭ NEXT",
    btn_panic_stop: "⚠ PANIC STOP [Esc]",
    btn_resume_queue: "RESUME QUEUE [H]",
    btn_holding_end: "HOLDING AT END [H]",
    btn_hold_idle: "HOLD / ▶ [H]",
    hold_tooltip: "Pauses automatic advance at the end of the current track (for singer talk). Click again to resume.",

    channel_l_label: "CHANNEL L — CLICK / GUIDE (IEM)",
    channel_r_label: "CHANNEL R — VS MONO (PA / -1dB Limiter)",
    muted_l_btn: "MUTED [M]",
    mute_l_btn: "MUTE L [M]",
    vol_l_label: "Vol L",
    muted_r_btn: "MUTED [Shift+M]",
    mute_r_btn: "MUTE R [Shift+M]",
    vol_r_label: "Vol R",
    pitch_vs_label: "VS Pitch (R):",
    pitch_down_tooltip: "Lower Channel R by 1 semitone (before Play)",
    pitch_up_tooltip: "Raise Channel R by 1 semitone (before Play)",
    pitch_reset_tooltip: "Reset to original key (0% CPU bypass)",
    pitch_stop_to_edit: "(stop to edit)",

    setlist_heading: "Setlist Queue",
    song_unit: "track(s)",
    of_word: "of",
    show_total_label: "Show:",
    show_remaining_label: "Left:",
    show_eta_label: "Ends ~",
    show_probing_label: "scanning...",
    show_duration_tooltip: "Estimated full setlist duration, remaining time from the active track (including L audio cues and Segue gaps), and projected end time.",
    add_btn: "Add",
    add_cue_btn: "L Audio Cue",
    add_cue_tooltip: "Insert a spoken TTS orientation cue routed exclusively to Channel L (Click/IEM) with zero bleed into P.A.",
    open_setlist_btn: "Open Setlist",
    save_btn: "Save",
    export_pdf_btn: "PDF",
    export_pdf_tooltip: "Export song list to PDF (replaces L audio cues with 'Pause')",
    dialog_audio_video_filter: "VS Audio / Video",
    dialog_setlist_filter: "LiveAudio Setlist",
    dialog_pdf_filter: "PDF Document",
    pdf_col_number: "#",
    pdf_col_song: "Song",
    pdf_pause_label: "Pause",
    pdf_default_title: "Show Setlist",
    pdf_duration_label: "Estimated duration:",
    pdf_page_word: "Page",
    pdf_no_songs_err: "No songs in the setlist to export to PDF.",
    pdf_dialog_title: "Export Setlist to PDF",
    pdf_dialog_subtitle: "Enter the show title for the PDF header. Channel L audio cues will be replaced with 'Pause'.",
    pdf_dialog_show_title_label: "Show title:",
    pdf_dialog_show_title_placeholder: "e.g. Saturday Show — Main Stage",
    pdf_dialog_confirm_btn: "Export PDF",
    default_end_label: "Default at end:",
    end_behavior_stop: "Stop at End",
    end_behavior_segue: "Auto-Next (Segue)",
    interval_prefix: "Gap: ",
    interval_tooltip: "Pause duration (in seconds) between the end of one track and the automatic start of the next in Segue mode.",
    trim_silence_checkbox: "Trim trailing silence (VS)",
    trim_silence_tooltip: "Scans Channel R (VS) from the end (-45 dBFS + 400 ms margin) to skip long trailing silences or clicks.",
    tts_preroll_checkbox: "Announce title on Click (1.5x)",
    tts_preroll_tooltip: "In-memory voice preroll routed exclusively to Channel L (Click). Zero bleed into P.A.",
    show_video_checkbox: "Show video (MP4)",
    show_video_tooltip: "Opens a separate always-on-top video window (max 720p) synced to audio when an .mp4 starts and closes automatically at the end.",
    keyboard_hints: "Up/Down browse • End last • Home active • Enter play/queue • Left/Right prev/next",
    search_placeholder: "Search track in setlist... [Ctrl+F]",
    clear_search_tooltip: "Clear search [Esc]",
    clear_search_btn: "Clear search",
    empty_list_title: "Empty setlist",
    empty_list_subtitle: "Click '+ Add', drag WAV/FLAC/MP3/WMA files here\nor double-click a file in Explorer.",
    no_match_prefix: "No tracks found for",

    badge_missing: "MISSING",
    badge_loading: "LOADING...",
    badge_playing: "PLAYING",
    badge_armed: "ARMED",
    badge_next: "NEXT",
    badge_queue: "QUEUE",
    badge_cue_l: "L CUE",
    cue_only_l_tag: "L ONLY (R = SILENT)",
    cue_trim_l_prefix: "Cue L ",
    cue_trim_l_tooltip: "Per-cue output trim exclusively on Channel L (-12 to +6 dB)",
    edit_cue_tooltip: "Edit cue text and speaking speed",
    synthesizing_cue_status: "  ⏳ Synthesizing L cue...",
    cue_dialog_new_title: "New Audio Orientation Cue (Channel L)",
    cue_dialog_edit_title: "Edit Audio Orientation Cue (Channel L)",
    cue_dialog_subtitle: "The text below is spoken offline via TTS exclusively on Channel L (IEM/Click), with absolute silence on P.A. (Channel R).",
    cue_title_label: "Short label (optional):",
    cue_title_placeholder: "e.g. Guitar swap (auto-filled from text if blank)",
    cue_text_label: "Spoken cue text (read verbatim in IEMs):",
    cue_text_placeholder: "e.g. Band heads-up, switch acoustic to Drop D and enter on count of four.",
    cue_speed_label: "Speaking speed:",
    cue_insert_pos_label: "Insert position:",
    cue_insert_after_current: "Right after active / selected item",
    cue_insert_at_end: "At the end of the setlist",
    cue_default_pause_note: "Default at end: Stop at End (can be toggled on the card).",
    cue_save_btn: "Save",
    cue_insert_btn: "Insert into Setlist",
    cancel_btn: "Cancel",
    cue_empty_text_err: "Enter the orientation text before saving.",
    row_click_playing_tooltip: "Click to queue as NEXT (without interrupting)",
    row_click_stopped_tooltip: "Click to play immediately",
    remove_from_list_tooltip: "Remove from list",
    clear_search_to_reorder_tooltip: "Clear search to reorder",
    move_down_tooltip: "Move down",
    move_up_tooltip: "Move up",
    row_end_segue_tooltip: "Track end: Auto-Next (click to toggle)",
    row_end_stop_tooltip: "Track end: Stop at End (click to toggle)",
    vid_on_label: "VID",
    vid_off_label: "NO VID",
    vid_force_on_tooltip: "Video window: FORCED ON for this track (click to toggle)",
    vid_default_on_tooltip: "Video window: ON (global default — click to toggle)",
    vid_force_off_tooltip: "Video window: FORCED OFF for this track (click to toggle)",
    vid_default_off_tooltip: "Video window: OFF (global default — click to toggle)",
    mono_only_r_tag: "MONO (R only)",
    pitch_drag_prefix: "Key ",
    pitch_drag_tooltip: "Per-track pitch shift (-6 to +6 semitones on Channel R, saved in setlist .json)",

    video_unavailable_prefix: "Video unavailable (audio continues normally):",
    video_hover_hint: "F11: Fullscreen • Space: Stop • Esc/F12: Panic Stop • H: Hold • X: Hide video only",

    settings_dialog_title: "Settings",
    settings_theme_section: "Interface Theme",
    settings_theme_desc: "Choose a high-contrast theme suited to your stage or rehearsal lighting.",
    theme_system_label: "Follow System",
    theme_dark_label: "Dark",
    theme_light_label: "Light",
    settings_language_section: "Language / Idioma",
    settings_language_desc: "Applies immediately to the interface and Click voice announcement (TTS) language priority.",
    settings_saved_note: "Changes are applied and saved automatically.",
    close_btn: "Close",
};

const ES: Strings = Strings {
    app_window_title: "LiveAudio — Reproductor de VS (L = Click | R = VS)",
    video_window_title_prefix: "LiveAudio Video —",

    stage_locked: "Escenario Bloq.",
    lock_stage: "Bloquear Esc.",
    hide_output: "Ocultar Salida",
    output_soundcheck: "Salida / Soundcheck",
    settings_btn: "Configuración",
    settings_tooltip: "Abrir configuración de tema e idioma",
    reset_btn: "Reset",
    cpu_peak_word: "pico",
    engine_inactive: "Motor de audio inactivo",
    err_stop_before_replace_setlist: "Detén la canción actual antes de reemplazar el setlist completo.",

    default_device: "Dispositivo Predeterminado",
    default_suffix: "(Predet.)",
    apply_btn: "Aplicar",
    stop_test_l: "PARAR L (CLICK)",
    test_l: "PROBAR L (CLICK)",
    stop_test_r: "PARAR R (VS)",
    test_r: "PROBAR R (VS)",

    no_song_in_list: "Ninguna canción en la lista",
    end_of_setlist: "Fin del setlist",
    status_waiting_speech: "⏸ ESPERANDO VOZ",
    status_next_in_prefix: "⏳ SIGUIENTE EN",
    status_stopped: "■ DETENIDO",
    status_playing: "▶ REPRODUCIENDO",
    status_fade_out: "↘ FADE OUT",
    up_next_prefix: "⏭ SIGUIENTE:",
    hold_waiting_banner: "  [EN ESPERA — haz clic en REANUDAR ▶ para iniciar]",
    hold_armed_banner: "  [ESPERA ARMADA — pausará al terminar esta pista]",
    decoding_status: "  ⏳ Decodificando...",
    pitching_status: "  ⏳ Ajustando tono (VS)...",
    btn_prev: "⏮ ANT",
    btn_play: "▶ PLAY",
    btn_stop: "■ STOP",
    btn_next: "⏭ SIG",
    btn_panic_stop: "⚠ PANIC STOP [Esc]",
    btn_resume_queue: "REANUDAR COLA [H]",
    btn_holding_end: "ESPERANDO FIN [H]",
    btn_hold_idle: "ESPERAR / ▶ [H]",
    hold_tooltip: "Pausa el avance automático al final de la pista actual (para que hable el cantante). Haz clic de nuevo para reanudar.",

    channel_l_label: "CANAL L — CLICK / GUÍA (IEM)",
    channel_r_label: "CANAL R — VS MONO (PA / Limitador -1dB)",
    muted_l_btn: "SILENCIADO [M]",
    mute_l_btn: "MUTE L [M]",
    vol_l_label: "Vol L",
    muted_r_btn: "SILENCIADO [Shift+M]",
    mute_r_btn: "MUTE R [Shift+M]",
    vol_r_label: "Vol R",
    pitch_vs_label: "Tono VS (R):",
    pitch_down_tooltip: "Bajar 1 semitono en el Canal R (antes de dar Play)",
    pitch_up_tooltip: "Subir 1 semitono en el Canal R (antes de dar Play)",
    pitch_reset_tooltip: "Volver al tono original (bypass 0% CPU)",
    pitch_stop_to_edit: "(detén para cambiar)",

    setlist_heading: "Lista de Reproducción",
    song_unit: "canción(es)",
    of_word: "de",
    show_total_label: "Show:",
    show_remaining_label: "Restan:",
    show_eta_label: "Termina ~",
    show_probing_label: "calculando...",
    show_duration_tooltip: "Duración estimada del setlist completo, tiempo restante desde la pista actual (incluyendo guías L e intervalos Segue) y hora estimada de cierre.",
    add_btn: "Agregar",
    add_cue_btn: "Guía L",
    add_cue_tooltip: "Insertar una orientación hablada (TTS) que sale exclusivamente por el canal L (Click/IEM), sin fuga al P.A.",
    open_setlist_btn: "Abrir Setlist",
    save_btn: "Guardar",
    export_pdf_btn: "PDF",
    export_pdf_tooltip: "Exportar lista de canciones a PDF (reemplaza guías L por 'Pausa')",
    dialog_audio_video_filter: "Audio / Video VS",
    dialog_setlist_filter: "Setlist LiveAudio",
    dialog_pdf_filter: "Documento PDF",
    pdf_col_number: "#",
    pdf_col_song: "Canción",
    pdf_pause_label: "Pausa",
    pdf_default_title: "Repertorio del Show",
    pdf_duration_label: "Duración estimada:",
    pdf_page_word: "Página",
    pdf_no_songs_err: "No hay canciones en el setlist para exportar a PDF.",
    pdf_dialog_title: "Exportar Playlist a PDF",
    pdf_dialog_subtitle: "Ingresa el título del show para el encabezado del PDF. Las guías L se reemplazarán por 'Pausa'.",
    pdf_dialog_show_title_label: "Título del show:",
    pdf_dialog_show_title_placeholder: "Ej.: Show Sábado — Escenario Principal",
    pdf_dialog_confirm_btn: "Exportar PDF",
    default_end_label: "Al terminar:",
    end_behavior_stop: "Pausar (Stop at End)",
    end_behavior_segue: "Auto-Siguiente (Segue)",
    interval_prefix: "Intervalo: ",
    interval_tooltip: "Tiempo de pausa (en segundos) entre el final de una canción y el inicio automático de la siguiente en modo Segue.",
    trim_silence_checkbox: "Saltar silencio final (VS)",
    trim_silence_tooltip: "Analiza el canal R (VS) desde el final (-45 dBFS + margen de 400 ms) para omitir silencios largos o clicks finales.",
    tts_preroll_checkbox: "Anunciar título en Click (1,5x)",
    tts_preroll_tooltip: "Pre-roll con voz sintetizada en memoria enviada exclusivamente al canal L (Click). Cero fuga al P.A.",
    show_video_checkbox: "Mostrar video (MP4)",
    show_video_tooltip: "Abre una ventana superpuesta con el video (máx. 720p) sincronizado al audio al iniciar un .mp4 y se cierra automáticamente al terminar.",
    keyboard_hints: "Arriba/Abajo navegar • Fin último • Inicio actual • Enter reproducir/cola • Izq/Der ant/sig",
    search_placeholder: "Buscar canción en el setlist... [Ctrl+F]",
    clear_search_tooltip: "Limpiar búsqueda [Esc]",
    clear_search_btn: "Limpiar búsqueda",
    empty_list_title: "Lista vacía",
    empty_list_subtitle: "Haz clic en '+ Agregar', arrastra archivos WAV/FLAC/MP3/WMA aquí\no haz doble clic en un archivo en el Explorador.",
    no_match_prefix: "No se encontraron canciones para",

    badge_missing: "FALTA",
    badge_loading: "CARGANDO...",
    badge_playing: "SONANDO",
    badge_armed: "ARMADA",
    badge_next: "SIGUIENTE",
    badge_queue: "COLA",
    badge_cue_l: "GUÍA L",
    cue_only_l_tag: "SOLO L (R = SILENCIO)",
    cue_trim_l_prefix: "Guía L ",
    cue_trim_l_tooltip: "Ajuste de volumen individual de esta orientación solo en el Canal L (-12 a +6 dB)",
    edit_cue_tooltip: "Editar texto y velocidad de la orientación",
    synthesizing_cue_status: "  ⏳ Sintetizando guía (L)...",
    cue_dialog_new_title: "Nueva Orientación de Audio (Canal L)",
    cue_dialog_edit_title: "Editar Orientación de Audio (Canal L)",
    cue_dialog_subtitle: "El texto se reproducirá offline vía TTS exclusivamente por el canal L (IEM/Click), con silencio absoluto en el P.A. (canal R).",
    cue_title_label: "Título corto (opcional):",
    cue_title_placeholder: "Ej.: Cambio de guitarra (si está vacío, usa el inicio del texto)",
    cue_text_label: "Texto de orientación (leído completo en monitores):",
    cue_text_placeholder: "Ej.: Atención banda, cambiar guitarra a Re y entrar directo al cuatro.",
    cue_speed_label: "Velocidad de voz:",
    cue_insert_pos_label: "Insertar en la lista:",
    cue_insert_after_current: "Justo después de la pista actual / seleccionada",
    cue_insert_at_end: "Al final de la lista",
    cue_default_pause_note: "Al terminar: Pausar (Stop at End) — editable en la tarjeta.",
    cue_save_btn: "Guardar",
    cue_insert_btn: "Insertar en Setlist",
    cancel_btn: "Cancelar",
    cue_empty_text_err: "Escribe el texto de la orientación antes de guardar.",
    row_click_playing_tooltip: "Haz clic para poner como SIGUIENTE en la cola (sin interrumpir)",
    row_click_stopped_tooltip: "Haz clic para reproducir de inmediato",
    remove_from_list_tooltip: "Quitar de la lista",
    clear_search_to_reorder_tooltip: "Limpia la búsqueda para reordenar",
    move_down_tooltip: "Bajar en la lista",
    move_up_tooltip: "Subir en la lista",
    row_end_segue_tooltip: "Fin de pista: Auto-Siguiente (clic para alternar)",
    row_end_stop_tooltip: "Fin de pista: Pausar al Final (clic para alternar)",
    vid_on_label: "VID",
    vid_off_label: "SIN VID",
    vid_force_on_tooltip: "Ventana de video: FORZAR ACTIVADA en esta pista (clic para alternar)",
    vid_default_on_tooltip: "Ventana de video: ACTIVADA (predeterminado global — clic para alternar)",
    vid_force_off_tooltip: "Ventana de video: FORZAR DESACTIVADA en esta pista (clic para alternar)",
    vid_default_off_tooltip: "Ventana de video: DESACTIVADA (predeterminado global — clic para alternar)",
    mono_only_r_tag: "MONO (solo R)",
    pitch_drag_prefix: "Tono ",
    pitch_drag_tooltip: "Ajuste de tono por canción (-6 a +6 semitonos en Canal R, guardado en setlist .json)",

    video_unavailable_prefix: "Video no disponible (el audio continúa normal):",
    video_hover_hint: "F11: Pantalla completa • Espacio: Stop • Esc/F12: Panic Stop • H: Esperar • X: Ocultar solo el video",

    settings_dialog_title: "Configuración",
    settings_theme_section: "Tema de la Interfaz",
    settings_theme_desc: "Elige un tema de alto contraste adecuado para la iluminación del escenario o ensayo.",
    theme_system_label: "Seguir Sistema",
    theme_dark_label: "Oscuro",
    theme_light_label: "Claro",
    settings_language_section: "Idioma / Language",
    settings_language_desc: "Se aplica inmediatamente a la interfaz y a la prioridad de voz del anuncio en Click (TTS).",
    settings_saved_note: "Los cambios se aplican y guardan automáticamente.",
    close_btn: "Cerrar",
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_all_languages_have_non_empty_core_strings_and_formatters() {
        for lang in AppLanguage::ALL {
            let s = strings(lang);
            assert!(!lang.native_name().trim().is_empty());
            assert!(!s.app_window_title.trim().is_empty());
            assert!(!s.settings_dialog_title.trim().is_empty());
            assert!(!s.btn_play.trim().is_empty());
            assert!(!s.btn_panic_stop.trim().is_empty());
            assert!(!s.theme_system_label.trim().is_empty());
            assert!(!s.theme_dark_label.trim().is_empty());
            assert!(!s.theme_light_label.trim().is_empty());
            assert!(!s.show_total_label.trim().is_empty());
            assert!(!s.show_remaining_label.trim().is_empty());
            assert!(!s.show_eta_label.trim().is_empty());
            assert!(!s.export_pdf_btn.trim().is_empty());
            assert!(!s.export_pdf_tooltip.trim().is_empty());
            assert!(!s.dialog_pdf_filter.trim().is_empty());
            assert!(!s.pdf_col_number.trim().is_empty());
            assert!(!s.pdf_col_song.trim().is_empty());
            assert!(!s.pdf_pause_label.trim().is_empty());
            assert!(!s.pdf_default_title.trim().is_empty());
            assert!(!s.pdf_duration_label.trim().is_empty());
            assert!(!s.pdf_page_word.trim().is_empty());
            assert!(!s.pdf_no_songs_err.trim().is_empty());
            assert!(!s.pdf_dialog_title.trim().is_empty());
            assert!(!s.pdf_dialog_subtitle.trim().is_empty());
            assert!(!s.pdf_dialog_show_title_label.trim().is_empty());
            assert!(!s.pdf_dialog_show_title_placeholder.trim().is_empty());
            assert!(!s.pdf_dialog_confirm_btn.trim().is_empty());
            let page_str = s.format_pdf_page(1, 3);
            assert!(page_str.contains("1") && page_str.contains("3"));

            let h_all = s.format_setlist_heading(12, 12, false);
            assert!(h_all.contains("12"), "heading missing total count: {h_all}");
            let h_filt = s.format_setlist_heading(12, 3, true);
            assert!(h_filt.contains("3") && h_filt.contains("12"));

            let cpu = s.format_cpu(2.4, 5.1);
            assert!(cpu.contains("2.4") && cpu.contains("5.1"));

            let next = s.format_next_in(3.5);
            assert!(next.contains("3.5"));

            let up = s.format_up_next("Evidências");
            assert!(up.contains("Evidências"));

            let no_match = s.format_no_match("xyz");
            assert!(no_match.contains("xyz"));
        }
    }

    #[test]
    fn test_tts_voice_prefixes_cover_all_languages() {
        assert_eq!(AppLanguage::PtBr.tts_voice_prefixes(), ("pt-br", "pt"));
        assert_eq!(AppLanguage::En.tts_voice_prefixes(), ("en-us", "en"));
        assert_eq!(AppLanguage::Es.tts_voice_prefixes(), ("es-es", "es"));
    }
}
