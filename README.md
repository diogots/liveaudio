# LiveAudio

Player desktop nativo de baixa latência em **Rust** otimizado para execução ao vivo em show, com foco em disparo de **VS (Virtual Sound)** em modo split **L/R** (`L = Click/Guia`, `R = VS mono`).

## Stack Planejada

- **Engine de Áudio Real-Time**: Rust (`cpal` + `rtrb` + `symphonia` / `hound`), callback lock-free e isolamento L/R via **WASAPI Exclusive** (com evolução opcional para **ASIO**).
- **Interface Desktop**: `egui` / `eframe` (executável único, alto contraste de palco, setlist, medidores L/R, atalhos de teclado e suporte a controle MIDI via `midir`).
- **Ferramentas Auxiliares**: `FFmpeg` / `FFprobe` para preparação e validação pré-show de stems (`48 kHz` lossless).

## Skills de Áudio do Workspace

As skills de desenvolvimento e QA de áudio estão organizadas em `.agents/skills/`:

- `audio-env-prerequisites` — Verificação de ambiente (Rust, C++, FFmpeg, drivers).
- `audio-ffmpeg-transcode-and-edit` — Inspeção e padronização de stems/trilhas.
- `audio-loudness-and-restoration` — Nivelamento LUFS de setlist e proteção de PA.
- `audio-dsp-and-spectral-analysis` — DSP nativo, filtros e análise de sinal.
- `audio-realtime-engine-and-io` — Engine hard-real-time, ring buffers SPSC e roteamento de saída.
- `audio-live-show-playback-and-sync` — Transporte de palco, setlist/cues, crossfades e validação pré-show.
