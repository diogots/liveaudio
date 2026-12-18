<div align="center">

<img src="./assets/liveaudio-logo.png" alt="LiveAudio Logo" width="96" />

# LIVEAUDIO

### Player Desktop Nativo em Rust para Disparo de VS em Show (`L = Click/Guia` | `R = VS Mono`)

**Zero travamentos • Zero estalos • Zero vazamento de Click no PA • Executável único de 8,3 MB**

[![Release](https://img.shields.io/github/v/release/diogots/liveaudio?style=for-the-badge&color=22c55e&label=Download)](https://github.com/diogots/liveaudio/releases/latest)
[![Platform](https://img.shields.io/badge/Windows_10%2F11-x64_Standalone-0078D4?style=for-the-badge&logo=windows&logoColor=white)](https://github.com/diogots/liveaudio/releases/latest)
[![Rust](https://img.shields.io/badge/Built_with-Rust_Hard--RT-f97316?style=for-the-badge&logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![WASAPI](https://img.shields.io/badge/Audio-WASAPI_Exclusive_48kHz-38bdf8?style=for-the-badge)](#arquitetura-de-palco-e-isolamento-lr)
[![License](https://img.shields.io/badge/License-Dual_(GPLv3_%2B_Comercial)-a855f7?style=for-the-badge)](#licenciamento-dual-gplv3--comercial)

<br/>

[**⬇️ Baixar `liveaudio.exe` (v1.0.1 — 100% Portátil)**](https://github.com/diogots/liveaudio/releases/latest) • [**📖 Guia Rápido de Palco**](./docs/GUIA_DE_PALCO.md) • [**📋 Requisitos & Regras**](./docs/REQUISITOS.md) • [**💼 Licença Comercial**](./COMMERCIAL_LICENSE.md)

</div>

---

## ⚡ Por que o LiveAudio existe?

No palco, usar um player comum (VLC, Windows Media Player) ou abrir uma DAW pesada só para disparar **VS (Virtual Sound)** em estéreo dividido (**L = Click/Guia**, **R = VS**) é pedir para passar sufoco: um clique acidental corta a música no meio, o mixer do Windows vaza click pro PA, ou um pico de CPU gera um estalo no sistema de som.

O **LiveAudio** foi construído do zero em **Rust nativo** com uma única obsessão: **confiabilidade absoluta de palco**.

| Critério de Palco | Players Comuns | DAWs Completas | **🎚️ LiveAudio v1.0** |
| :--- | :---: | :---: | :---: |
| **Isolamento L/R via WASAPI Exclusive** | ❌ Mixer Windows | ⚠️ Config complexa | ✅ **Nativo + Botões Testar L / R** |
| **Clicar em outra música durante o show** | ❌ Corta a música atual! | ⚠️ Complexo | ✅ **Enfileira como PRÓXIMA sem corte** |
| **Segurar fila pro cantor falar** | ❌ | ❌ Manual | ✅ **Botão `ESPERAR / ▶ RETOMAR` (1 toque)** |
| **Formatos `WMA`, `MP3`, `WAV`, `FLAC`, `M4A`** | ✅ | ⚠️ Sem WMA nativo | ✅ **Todos nativos (incl. WMA via Media Foundation)** |
| **Proteção de PA contra clipping** | ❌ | ⚠️ Plugin manual | ✅ **Limiter `-1 dBFS` exclusivo no Canal R (VS)** |
| **Peso / Instalação no PC de palco** | Instalador + DLLs | Gigabytes + Licença | ✅ **1 único `.exe` portátil de 8,3 MB** |
| **Uso de CPU Real-Time (48 kHz / 256 frames)** | Instável | Alto | ✅ **`~1,6%` RT CPU • `0 XRUNs`** |

---

## 🎛️ Arquitetura de Palco e Isolamento L/R

```mermaid
flowchart LR
    A["🎵 VS Estéreo Splitado\nWAV • FLAC • MP3 • WMA • M4A"] --> B["⚙️ Decoder Background\nsymphonia + Media Foundation\n+ Resampler rubato (48 kHz)"]
    B --> C["🧠 Engine Hard-Real-Time Rust\nCallback Lock-Free (rtrb)\nRampas Cosseno Click-Free"]
    C -->|"Canal L (0.0 crosstalk)"| D["🎧 Canal L — Click / Guia\nFone / IEM da Banda\n(Sem compressão)"]
    C -->|"Canal R + Limiter -1.0 dBFS"| E["🔊 Canal R — VS Mono\nDirect Box → Mesa / PA (FOH)\n(Protegido contra clipping)"]
```

- **Zero alocações de memória, zero mutexes e zero leitura de disco** dentro da thread de áudio.
- **Prioridade Windows MMCSS (`"Pro Audio"`)** e bloqueio automático de suspensão/tela (`SetThreadExecutionState`).
- **Crosstalk digital rigorosamente `0.0` (`-∞ dBFS`)** validado por testes automatizados.

---

## 🚀 Principais Recursos

### 🎵 Operação Inteligente de Palco (Regra RN-02)
- **Padrão Singleton + Explorer (`Abrir com`)**: dê duplo clique em qualquer música no Windows Explorer — o LiveAudio **nunca abre uma segunda janela**:
  - **Se estiver parado**: adiciona à lista e **já inicia tocando imediatamente** com fade-in suave.
  - **Se já houver música tocando**: **nunca interrompe** a execução atual — coloca a faixa na fila como **`PRÓXIMA`** e já pré-decodifica em RAM em background.
- **Botão `⏸ ESPERAR / ▶ RETOMAR [H]`**: o cantor resolveu falar com a plateia durante uma sequência em modo *Auto-Próxima (Segue)*? Um toque em **ESPERAR** segura o disparo ao fim da música atual; outro toque em **RETOMAR** dispara a próxima na hora e volta para a sequência automática!
- **Cursor de Progresso Arrastável (*Click-Free Seek*)**: avance ou volte em qualquer ponto da música com o mouse ou dedo sem estalo no PA.
- **Panic Stop (`Esc` / `F12`)**: fade-out de emergência ultra-suave (`350 ms`) para cortar o VS com elegância em qualquer imprevisto.

### 🎚️ Interface 50/50 Otimizada para Touchscreen
- **Metade Esquerda (Execução)**: Saída WASAPI (`Exclusive`/`Shared`), botões de soundcheck **`TESTAR L (CLICK)`** e **`TESTAR R (VS)`**, telemetria RT ao vivo (`CPU %`, `XRUN`), **Trava de Palco (*Stage Lock*)**, display gigante de música atual/próxima, transporte touchscreen e Mixer L/R com medidores VU e LED de Clip.
- **Metade Direita (Lista de Execução / Setlist)**: botões com ícones vetoriais nítidos (`+`, Abrir, Salvar, `↑`, `↓`, `✕`), modo **Pausar ao Fim** vs **Auto-Próxima** global e **individual por música**, ajuste de trim VS (`-12` a `+6 dB`) por faixa e salvamento atômico em `.json`.
- **Memória de Sessão**: salva automaticamente sua placa de som, modo WASAPI, volumes L/R e último setlist em `%LOCALAPPDATA%\LiveAudio\config.json`.

### 📦 100% Portátil — Zero Dependências
Compilado com **`+crt-static`** (sem nem exigir `VCRUNTIME140.dll`). Copie somente o **`liveaudio.exe`** num pendrive e execute em qualquer Windows 10 ou 11 (64-bit), mesmo recém-formatado.

---

## ⬇️ Download e Uso Rápido

1. Baixe **`liveaudio.exe`** na página de [**Releases (v1.0.1)**](https://github.com/diogots/liveaudio/releases/latest).
2. Execute o `liveaudio.exe` *(na 1ª vez em outro PC, se o Windows SmartScreen aparecer, clique em **Mais informações → Executar assim mesmo**)*.
3. Selecione sua placa em **WASAPI Exclusive**, confira o cabeamento com **`TESTAR L (CLICK)`** e **`TESTAR R (VS)`** e adicione suas músicas (`.wav`, `.flac`, `.mp3`, `.wma`, `.m4a`).

👉 Veja o passo a passo completo de cabeamento, Direct Box e configuração do Windows em [**docs/GUIA_DE_PALCO.md**](./docs/GUIA_DE_PALCO.md).

---

## ⌨️ Atalhos de Teclado no Palco

| Tecla | Ação |
| :---: | :--- |
| **`Espaço`** | **PLAY / STOP** (com rampa suave *click-free* e debounce anti-duplo disparo) |
| **`Esc`** / **`F12`** | **PANIC STOP** (fade-out suave de emergência `350 ms`) |
| **`H`** / **`P`** | **ESPERAR / ▶ RETOMAR** (segura/retoma disparo automático entre músicas) |
| **`→`** / **`↓`** | Próxima música |
| **`←`** / **`↑`** | Música anterior |
| **`M`** | Mute / Unmute **Canal L (Click)** |
| **`Shift + M`** | Mute / Unmute **Canal R (VS)** |
| **`Ctrl + F`** | **Buscar música** no setlist (sem distinção de acentos; `Esc` limpa a busca) |

---

## 🛠️ Compilar do Código-Fonte & Testes

Pré-requisitos no Windows: **Rust (`rustup`)** + **Visual Studio 2022 C++ Build Tools** *(e `FFmpeg` no PATH apenas para rodar os testes sintéticos de decodificação WAV/MP3/WMA)*.

```powershell
# Clonar o repositório
git clone https://github.com/diogots/liveaudio.git
cd liveaudio

# Rodar todos os 13 testes (inclui soak test de 30 min = 86,4M frames @ 48 kHz + decode WAV/MP3/WMA)
cargo test --release

# Gerar o executável único 100% standalone (target\release\liveaudio.exe)
cargo build --release
```

> **Benchmark automatizado (`cargo test --release`)**: 13/13 testes aprovados sem warnings — o *soak test* de **30 minutos contínuos de DSP a 48 kHz** executa em `~4,8 s` (**< 0,3% de carga RT**).

---

## 📚 Documentação do Projeto

- 📄 [Termo de Abertura do Projeto (TAP)](./docs/TERMO_DE_ABERTURA.md)
- 📋 [Especificação de Requisitos de Software (ERS)](./docs/REQUISITOS.md)
- 🎤 [Guia Rápido de Palco & Soundcheck](./docs/GUIA_DE_PALCO.md)

---

## ⚖️ Licenciamento Dual (GPLv3 + Comercial)

Copyright © 2026 **Diogo Tavares**.

O **LiveAudio** segue o modelo de **Licenciamento Dual** (estilo JUCE / FFTW):

- 🟢 **Open Source — GNU GPLv3 (Gratuito)**: consulte [LICENSE](./LICENSE). Você pode usar, estudar, modificar e distribuir livremente, desde que qualquer obra derivada distribuída permaneça aberta sob a mesma licença **GPLv3**.
- 🔵 **Licença Comercial (Código Fechado / Proprietário)**: consulte [COMMERCIAL_LICENSE.md](./COMMERCIAL_LICENSE.md) para incorporar o LiveAudio em produtos proprietários, criar versões *white-label* fechadas ou contratar customizações (ASIO, pedal MIDI, multitrack).
