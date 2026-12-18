# LiveAudio v1.0

Player desktop nativo de baixa latência em **Rust** otimizado para execução ao vivo em show, projetado para disparo de **VS (Virtual Sound)** no formato estéreo split **L/R** (**`L = Click / Guia`** para IEMs, **`R = VS mono`** para mesa de som / PA).

## Recursos da Versão 1.0

- **Engine Hard-Real-Time Windows (`wasapi` + `rtrb`)**: suporte nativo a **WASAPI Exclusive** (bypassa mixer e efeitos do Windows para isolamento total L/R) com fallback automático para **WASAPI Shared**, prioridade MMCSS `"Pro Audio"`, zero alocações no callback e bloqueio de suspensão do Windows (`SetThreadExecutionState`).
- **Isolamento Estrito L/R & Proteção de PA**: `0.0` crosstalk digital entre L e R, rampas meio-cosseno *click-free* em Play/Stop/Mute/Seek, **Panic Stop** (`350 ms` fade-out suave) e **limiter de segurança `-1.0 dBFS`** exclusivo no canal **R (VS)**.
- **Decodificação Nativa Multi-Formato**: reproduz **`WAV`, `FLAC`, `MP3`, `M4A`, `OGG`** (`symphonia`) e **`WMA`** nativamente via **Windows Media Foundation** (`MFSourceReader`), com resampling de alta qualidade (`rubato`) para a taxa nativa da saída (`48 kHz`).
- **Padrão Singleton + Explorer IPC**: abrir ou dar duplo clique em arquivos no Windows Explorer reutiliza a instância única aberta — se estiver parado já inicia tocando; se já houver música tocando, entra na fila como **`PRÓXIMA`** sem interromper a faixa atual (**RN-02**).
- **Interface de Palco 50/50 Touchscreen (`egui`)**:
  - **Esquerda**: Saída/Soundcheck (**Testar L / Testar R**), telemetria RT (`CPU %`, `XRUN`), **Trava de Palco**, display `TOCANDO` / `PRÓXIMA`, **cursor de progresso clicável/arrastável**, transporte grande + botão **`ESPERAR / ▶ RETOMAR`** (para o cantor falar entre músicas) e Mixer L/R com medidores VU.
  - **Direita**: Lista de Execução / Setlist com ícones vetoriais nítidos, reordenação, trim individual de VS (`dB`), modo `Stop at End` vs `Segue` global e por faixa, pré-carregamento em RAM e persistência atômica `.json`.

## Compilar e Executar

```powershell
# Executar todos os testes (incluindo soak test de 30 min em --release e decode WAV/MP3/WMA)
cargo test --release

# Gerar o executável único otimizado (target\release\liveaudio.exe)
cargo build --release
```

## Documentação do Projeto

- [Termo de Abertura do Projeto (TAP)](./docs/TERMO_DE_ABERTURA.md)
- [Especificação de Requisitos (ERS)](./docs/REQUISITOS.md)
- [Guia Rápido de Palco & Soundcheck](./docs/GUIA_DE_PALCO.md)
- Skills de engenharia e QA de áudio do workspace em `.agents/skills/`

## Licença (Dual License: GPLv3 + Comercial)

Copyright (c) 2026 Diogo Tavares.

O **LiveAudio** é disponibilizado sob **Licenciamento Dual**:
- **Open Source (Gratuito)**: [GNU General Public License v3.0 (GPLv3)](./LICENSE) — livre para uso, estudo e modificação desde que obras derivadas distribuídas permaneçam abertas sob GPLv3.
- **Comercial / Código Fechado**: veja [COMMERCIAL_LICENSE.md](./COMMERCIAL_LICENSE.md) para incorporar em produtos proprietários ou contratar customizações sem as obrigações de copyleft da GPLv3.
