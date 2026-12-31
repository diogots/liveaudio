<div align="center">

<img src="./assets/liveaudio-logo.png" alt="LiveAudio Logo" width="96" />

# LIVEAUDIO

### Player Desktop Nativo em Rust para Disparo de VS em Show (`L = Click/Guia` | `R = VS Mono`)

**Zero travamentos • Zero estalos • Zero vazamento de Click no PA • Executável único de 8,9 MB**

[![Release](https://img.shields.io/github/v/release/diogots/liveaudio?style=for-the-badge&color=22c55e&label=Download)](https://github.com/diogots/liveaudio/releases/latest)
[![Platform](https://img.shields.io/badge/Windows_10%2F11-x64_Standalone-0078D4?style=for-the-badge&logo=windows&logoColor=white)](https://github.com/diogots/liveaudio/releases/latest)
[![Rust](https://img.shields.io/badge/Built_with-Rust_Hard--RT-f97316?style=for-the-badge&logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![WASAPI](https://img.shields.io/badge/Audio-WASAPI_Exclusive_48kHz-38bdf8?style=for-the-badge)](#arquitetura-de-palco-e-isolamento-lr)
[![License](https://img.shields.io/badge/License-Dual_(GPLv3_%2B_Comercial)-a855f7?style=for-the-badge)](#licenciamento-dual-gplv3--comercial)

<br/>

[**⬇️ Baixar `liveaudio.exe` (v1.5.1 — 100% Portátil)**](https://github.com/diogots/liveaudio/releases/latest) • [**📖 Guia Rápido de Palco**](./docs/GUIA_DE_PALCO.md) • [**📋 Requisitos & Regras**](./docs/REQUISITOS.md) • [**💼 Licença Comercial**](./COMMERCIAL_LICENSE.md)

</div>

---

## 🎤 Os Perrengues Reais do Show ao Vivo — e Como o LiveAudio Resolve Cada Um

Quem toca ao vivo usando **VS (Virtual Sound)** em estéreo dividido (**L = Click/Guia no fone**, **R = VS mono no PA**) sabe que o problema quase nunca é "tocar um MP3": o problema são os **imprevistos de palco** que transformam um player comum (VLC, Windows Media Player) ou uma DAW pesada em uma armadilha.

Cada funcionalidade do **LiveAudio** nasceu diretamente de um problema chato que acontece na hora do show:

---

### 1. 🔇 *"A música acabou no PA, mas o arquivo tem 15 segundos de silêncio ou click sobrando..."*
- **O perrengue**: Muitos playbacks e VS vêm com longas sobras de silêncio — ou compassos extras só com click — no final do arquivo. No modo automático, a banda fica parada no palco olhando um para o outro esperando a faixa terminar de verdade para a próxima entrar.
- **Como o LiveAudio resolve → `Pular silêncio final (VS)`**: Ao decodificar cada faixa em background, o motor varre **exclusivamente o canal R (VS)** do fim para o começo em janelas RMS de `50 ms` (`-45 dBFS`) e adiciona uma **margem de segurança de `400 ms`** para nunca cortar a cauda de um prato ou reverb. Assim que o VS termina, ele faz fade-out sem estalo e já avança para a próxima música (e se o arquivo for só click sem VS no R, um *fail-safe* preserva a duração inteira).

### 2. 🗣️ *"Qual é a próxima música que vai disparar agora?!"*
- **O perrengue**: Em shows corridos ou com setlist alterado na hora, o baterista ou a banda entra no susto sem lembrar qual música vai começar — especialmente quando o VS já entra direto na contagem `"1, 2, 3, 4"`.
- **Como o LiveAudio resolve → `Anunciar nome no Click (1,5x)` (Pré-roll isolado no canal L)**: Antes de tocar o frame `0` da música, o LiveAudio anuncia o nome da faixa em velocidade `1,5x` **exclusivamente no canal L (Click)** enquanto mantém o canal R (PA) em silêncio absoluto (`0.0`).
  - **Leitura inteligente de título**: ignora números de faixa (`01 - `) e corta na primeira **vírgula `,`** ou **traço `-`** (ex.: `Parece Castigo - João Bosco e Vinicius (Playback)...` vira apenas **`Parece Castigo`**; `Peão todo tatuado, Playback original...` vira **`Peão todo tatuado`**).
  - **100% offline e zero vazamento**: sintetizado em memória usando as vozes nativas do Windows (WinRT OneCore, sem tocar no mixer do Windows e sem conflito com *WASAPI Exclusive*).

### 3. ⏱️ *"As músicas emendadas entram coladas demais — sem nem 2 segundos para a banda respirar..."*
- **O perrengue**: No modo contínuo (*Segue*), terminar uma música e disparar a próxima no milissegundo seguinte nem sempre dá tempo de trocar de instrumento, virar a folha ou deixar a plateia aplaudir.
- **Como o LiveAudio resolve → `Intervalo` configurável (`0.0` a `30.0 s`)**: Defina o tempo exato de respiro entre as músicas. Ao fim da faixa atual, o LiveAudio já **arma e pré-carrega** a próxima música em RAM e exibe a contagem regressiva ao vivo (**`⏳ PRÓXIMA EM 2.4s`**). Precisou disparar antes? Um toque em `▶ PLAY` pula o resto do intervalo na hora.

### 4. 🎙️ *"O cantor resolveu conversar com a plateia no meio de uma sequência automática..."*
- **O perrengue**: O show está no modo *Auto-Próxima (Segue)* e, no final da música, o vocalista começa a falar com o público. Se ninguém correr para parar o player, a próxima música atropela a fala dele.
- **Como o LiveAudio resolve → Botão `⏸ ESPERAR / ▶ RETOMAR [H]`**: Um único toque em **ESPERAR** (mesmo no meio da música ou durante o intervalo) segura o disparo automático ao fim da faixa atual sem cortar nada. Quando o cantor terminar de falar, outro toque em **RETOMAR** dispara a próxima imediatamente e retoma a sequência automática.

### 5. 💥 *"Alguém clicou na próxima música (ou abriu um arquivo no Explorer) — e cortou o show no meio!"*
- **O perrengue**: No player comum, dar um clique na música seguinte para deixá-la pronta corta instantaneamente a música que está tocando no PA — ou pior, abre uma segunda janela tocando duas músicas juntas!
- **Como o LiveAudio resolve → Regra de Fila Segura (RN-02) + Instância Única (Singleton)**:
  - **Se estiver parado**: clicar em uma música (na lista ou no Windows Explorer via *Abrir com*) já inicia a reprodução imediatamente com fade-in suave.
  - **Se já houver música tocando**: **jamais interrompe a execução atual** — insere a faixa clicada logo abaixo como **`PRÓXIMA`** e já pré-decodifica tudo em RAM em background para disparo instantâneo.

### 6. 🔎 *"Pediram uma música fora da ordem num repertório gigante..."*
- **O perrengue**: Rolar uma lista de 60–100 músicas procurando um nome com acento enquanto a banda espera.
- **Como o LiveAudio resolve → Busca Rápida no Setlist (`Ctrl + F`)**: Filtro instantâneo sem distinção de acentos ou maiúsculas (`coracao` encontra `Coração Partido`), pesquisando tanto no título quanto no nome do arquivo — `Esc` limpa a busca na hora.

### 7. 🔌 *"O Click vazou pro PA — ou o técnico inverteu L e R na passagem de som!"*
- **O perrengue**: O mixer do Windows aplica "melhorias de áudio", equalização espacial ou soma canais, fazendo o click vazar na mesa de som; ou na correria do soundcheck ninguém sabe qual cabo da placa é o Fone e qual é o VS.
- **Como o LiveAudio resolve → `WASAPI Exclusive` + Botões `TESTAR L (CLICK)` / `TESTAR R (VS)`**:
  - Passa por fora do mixer do Windows com **crosstalk digital rigorosamente `0.0` (`-∞ dBFS`)**.
  - Na passagem de som (com o transporte parado), os botões de soundcheck disparam um tom limpo de `1 kHz` isoladamente no canal L ou no canal R para conferir o cabeamento em 2 segundos — bloqueados automaticamente durante a execução.

### 8. 🚨 *"Deu um imprevisto no palco (corda estourou, entrada errada) e precisa cortar o VS sem estalo no PA!"*
- **O perrengue**: Apertar Stop seco em um player comum corta a onda de áudio no meio e dispara um estalo alto (*pop*) nos subwoofers do PA; ou uma faixa mais alta distorce a entrada da mesa.
- **Como o LiveAudio resolve → `⚠ PANIC STOP [Esc / F12]` + Rampas *Click-Free* + Limiter de PA**:
  - **Panic Stop** executa um fade-out cosseno ultra-suave de `350 ms`.
  - Todas as transições (`Play`, `Stop`, `Mute L/R` e `Seek` arrastável na barra de progresso) usam rampas suaves sem descontinuidade.
  - O canal **R (VS)** passa por um **Limiter de Segurança em `-1,0 dBFS`** (sem jamais comprimir ou alterar o canal L do Click).

### 9. 🗂️ *"O repertório está misturado entre `.wma`, `.mp3`, `.wav` 44.1 kHz e `.flac` — com volumes diferentes!"*
- **O perrengue**: DAWs não abrem `.wma`, arquivos de origens diferentes vêm em taxas de amostragem misturadas (`44.1 kHz` vs `48 kHz`) e uma música entra muito mais alta ou mais baixa que a outra.
- **Como o LiveAudio resolve → Decoder Nativo Multi-Formato + Trim VS por Música**:
  - Abre `.wav`, `.flac`, `.mp3`, `.m4a`, `.ogg` (`symphonia`) e **`.wma` nativamente** (Windows Media Foundation), convertendo automaticamente em background (`rubato`) para a taxa nativa da placa (`48 kHz`).
  - Permite ajustar **Trim VS (`-12` a `+6 dB`)** e modo **Pausar / Auto-Próxima** individualmente por música, salvando tudo em setlists `.json` com escrita atômica.

### 10. 🎼 *"O cantor está com a voz cansada hoje — precisa baixar 1 ou 2 semitons sem regravar o VS!"*
- **O perrengue**: Mudar o tom de um VS antes do show normalmente exige abrir uma DAW, exportar tudo de novo e rezar para não desincronizar o Click nem alterar o BPM.
- **Como o LiveAudio resolve → `Tom VS (R)` (`-6` a `+6 semitons`, Off-RT em Rust Puro)**:
  - Ajuste em semitons **exclusivamente no Canal R (VS)** — por música no setlist `.json` ou pelo controle rápido no painel esquerdo **antes de dar Play** (bloqueado durante a execução e sob *Travar Palco*).
  - **Click (L) 100% intacto e `0-sample drift`**: Phase Vocoder STFT (`realfft` com *Identity Phase Locking*) + resampling *windowed-sinc* (`rubato`) em worker dedicado fora da thread RT, compartilhando o canal L via `Arc` sem cópia (**`0%` de carga na thread WASAPI RT** e **`0 ms`** de latência extra no disparo).

### 11. 🎬 *"O cantor usa playbacks em `.mp4` para ler a letra no monitor — mas precisa manter toda a segurança de palco!"*
- **O perrengue**: Muitos cantores usam playbacks `.mp4` com vídeo da letra no próprio notebook de palco (sem um 2º monitor). Abrir o `.mp4` no VLC ou Media Player faz perder o isolamento L/R, o *Panic Stop*, a fila segura e deixa janelas abertas na frente do setlist quando a música acaba.
- **Como o LiveAudio resolve → `Exibir vídeo (MP4)` (Janela Separada Sobreposta, teto 720p)**:
  - **100% do áudio segue no motor WASAPI L/R** (com isolamento L/R, Limiter `-1 dBFS`, silêncio final, pré-roll TTS e Pitch Shifter com `0-sample drift`).
  - **Abre e fecha automaticamente**: abre sobreposta (`AlwaysOnTop`, com `F11` tela cheia e memória de posição/tamanho) assim que o `.mp4` inicia, **troca sem fechar/piscar** entre dois `.mp4` seguidos em *Segue*, e **fecha automaticamente** ao fim/parar/intervalo ou ao entrar numa faixa só de áudio.
  - **Configurável nos dois níveis**: checkbox global `Exibir vídeo (MP4)` + botão **`VID` / `SEM VID`** individual por música no setlist `.json`. Fechar no `X` esconde apenas o vídeo **sem jamais parar o som**, e todos os atalhos de palco (`Espaço`, `Esc`/`F12`, `H`, `M`) continuam ativos mesmo com foco na janela de vídeo.
  - **Streaming nativo leve**: decodificação via Windows Media Foundation (`MFSourceReader`) limitada a **`1280×720` (720p)** em thread separada (**`0%` CPU RT**, zero FFmpeg/VLC externo).

### 12. 💻 *"A tela do notebook apagou no meio do show — ou o PC principal falhou na hora H!"*
- **O perrengue**: Economia de energia suspende o notebook no palco, alguém esbarra na tela touch durante a música, ou você precisa rodar o show num notebook reserva recém-formatado sem tempo para instalar programas.
- **Como o LiveAudio resolve → Anti-Suspensão + Trava de Palco + `.exe` 100% Portátil**:
  - Bloqueia automaticamente suspensão e desligamento de tela enquanto aberto (`SetThreadExecutionState`).
  - **Travar Palco (*Stage Lock*)** bloqueia alterações de dispositivo, reordenação e configurações contra toques acidentais.
  - Compilado com **`+crt-static`** em **1 único `liveaudio.exe` de `8,9 MB`**: jogue num pendrive e rode em qualquer Windows 10/11 (64-bit) sem instalador, sem DLLs extras e sem internet.
  - **Setlists Portáveis (Pendrive e Rede)**: salva **caminhos relativos** a partir do `.json` com fallback bidirecional (relativo ↔ absoluto) e suporte a compartilhamentos UNC (`\\servidor\pasta`) — copie a pasta do show para outro PC e tudo abre sem refazer a lista.

### 13. 🌗 *"Show de dia / notebook em tema claro (ou equipe em inglês/espanhol) — e a tela fica ilegível!"*
- **O perrengue**: Instalar um player pensado apenas para tema escuro em um Windows configurado no tema claro (ou tocar em palco aberto sob luz solar) costuma deixar textos invisíveis ou com contraste péssimo. Além disso, bandas e técnicos fora do Brasil precisam operar na própria língua.
- **Como o LiveAudio resolve → Diálogo `⚙ Configurações` (Temas Claro / Escuro / Sistema + PT-BR / EN / ES)**:
  - **Alto contraste garantido (WCAG 2.1 AA)** nos modos **Seguir Sistema**, **Escuro** (palco noturno) e **Claro** (dia / ambientes iluminados), com validação automatizada em testes unitários para todos os textos, badges, cards da fila, botões, *hover*, scrubber e VU meters (mantendo a janela de vídeo MP4 sempre em preto para projeção).
  - **Internacionalização instantânea**: alterne entre **Português (Brasil)**, **English** e **Español** em tempo real — atualizando toda a interface, títulos das janelas e até a prioridade de voz do pré-roll falado no Click (TTS).
  - Acessível pelo botão **Configurações** no cabeçalho (inclusive sob *Travar Palco*, sem nunca bloquear `Panic Stop`), com salvamento automático em `config.json`.

### 14. 🎧 *"A banda precisa lembrar de trocar o violão, mudar afinação ou dar um aviso entre duas músicas — sem o público ouvir!"*
- **O perrengue**: Entre uma música e outra, sempre há recados técnicos críticos (*"trocar violão para Ré"*, *"falar com o público agora"*, *"entrar direto no 4"*). Falar no microfone vaza pro PA, e gravar arquivos de áudio separados para cada aviso toma tempo.
- **Como o LiveAudio resolve → `Orientação L` (Avisos falados via TTS exclusivos no Canal L)**:
  - Insira, edite e reordene cartões diferenciados **`[GUIA L]`** diretamente entre as músicas da setlist, digitando livremente o recado (lido integralmente sem cortar em vírgulas ou traços), com velocidade configurável (`1.0x`, `1.25x` ou `1.5x`) e ajuste de ganho individual **`Guia L` (`-12` a `+6 dB`)**.
  - **100% isolado no fone (L)**: sintetizado offline em memória (WinRT) com o canal **R (PA) em silêncio absoluto (`0.0` / `-∞ dBFS`)**.
  - **Pausa segura por padrão**: cada orientação entra configurada em **`Pausar (Stop at End)`** (aguarda `PLAY` para a próxima música), podendo ser alternada individualmente para **`Segue`** (respeitando o `Intervalo` configurado) e salva dentro do próprio `.json` da setlist.

### 15. ⏳ *"Quanto tempo de show ainda falta — e que horas a gente vai terminar?!"*
- **O perrengue**: O contratante deu 1h30 de palco e, no meio do repertório, ninguém sabe se precisa cortar músicas ou colocar bis para fechar no horário combinado.
- **Como o LiveAudio resolve → Tempo Estimado de Show, Restante e Horário de Término (ETA)**:
  - No cabeçalho da Lista de Execução, o LiveAudio exibe ao vivo **`Show: HH:MM:SS • Restam: MM:SS • Termina ~HH:MM`**, atualizando em tempo real conforme a faixa avança, considerando músicas (com silêncio final cortado), orientações L e intervalos em modo `Segue`.
  - **Sondagem ultrarrápida (*header-only*) em background**: um worker dedicado (`liveaudio-probe-worker`) lê apenas os cabeçalhos dos arquivos (`symphonia` + Media Foundation `MF_PD_DURATION`, **`0` decodificação PCM** e **`0%` CPU RT**), exibindo a duração individual em cada card da lista quase instantaneamente.

---

## ⚡ Comparativo Rápido

| Critério de Palco | Players Comuns | DAWs Completas | **🎚️ LiveAudio v1.5** |
| :--- | :---: | :---: | :---: |
| **Isolamento L/R via WASAPI Exclusive** | ❌ Mixer Windows | ⚠️ Config complexa | ✅ **Nativo + Botões Testar L / R** |
| **Orientações faladas entre músicas (só no L)** | ❌ | ⚠️ Gravar áudio à mão | ✅ **Cartões `[GUIA L]` via TTS offline (`R = 0.0`)** |
| **Tempo de show, tempo restante e horário de término** | ⚠️ Só duração simples | ⚠️ Manual na timeline | ✅ **Total + Restante ao vivo + `Termina ~HH:MM` (Probe *header-only*)** |
| **Setlists portáveis (Pendrive / Rede UNC)** | ❌ Caminhos absolutos | ❌ Projetos pesados | ✅ **Caminhos relativos + fallback bidirecional** |
| **Vídeo `.mp4` com letra (janela automática)** | ⚠️ Perde isolamento/fila | ❌ Pesado / complexo | ✅ **Sobreposta (720p) sincronizada ao WASAPI (`0%` RT)** |
| **Ajuste de tom (`-6..+6 st`) só no VS (R)** | ❌ Muda BPM / distorce Click | ⚠️ Complexo / pesado | ✅ **Phase Vocoder Off-RT (`0%` CPU RT, `0` drift)** |
| **Temas Claro / Escuro (WCAG AA) + Idiomas** | ⚠️ Contraste inconsistente | ⚠️ Complexo | ✅ **Claro / Escuro / Sistema + PT-BR / EN / ES** |
| **Pular silêncio / click sobrando no fim (VS)** | ❌ | ⚠️ Edição manual | ✅ **Detecção automática no R (`-45 dBFS` + `400 ms`)** |
| **Anunciar nome da música no Click (1,5x)** | ❌ | ⚠️ Gravar áudio à mão | ✅ **Pré-roll offline em memória (só no L, multi-idioma)** |
| **Intervalo em segundos entre músicas (Segue)** | ❌ | ⚠️ Manual na timeline | ✅ **Configurável (`0.0–30.0 s`) com contagem** |
| **Navegação 100% sem mouse + auto-scroll** | ❌ | ❌ | ✅ **`↑`/`↓`/`End`/`Home`/`Enter` + ativa no topo** |
| **Clicar em outra música durante o show** | ❌ Corta a música atual! | ⚠️ Complexo | ✅ **Enfileira como PRÓXIMA sem corte** |
| **Segurar fila pro cantor falar** | ❌ | ❌ Manual | ✅ **Botão `ESPERAR / ▶ RETOMAR` (1 toque)** |
| **Formatos `WMA`, `MP3`, `WAV`, `FLAC`, `M4A`, `MP4`** | ✅ | ⚠️ Sem WMA/MP4 leve | ✅ **Todos nativos (Symphonia + Media Foundation)** |
| **Peso / Instalação no PC de palco** | Instalador + DLLs | Gigabytes + Licença | ✅ **1 único `.exe` portátil de 8,9 MB** |
| **Uso de CPU Real-Time (48 kHz / 256 frames)** | Instável | Alto | ✅ **`< 1%` RT CPU • `0 XRUNs`** |

---

## 🎛️ Arquitetura de Palco e Isolamento L/R

```mermaid
flowchart LR
    A["🎵 VS Estéreo Splitado\nWAV • FLAC • MP3 • WMA • M4A • MP4"] --> B["⚙️ Decoder Background\nsymphonia + Media Foundation\nResampler rubato (48 kHz)\nDetecção de Silêncio Final (só R)"]
    A -->|"Trilha de vídeo .mp4\n(streaming sob demanda)"| V["🎬 Video Worker (Media Foundation)\nTeto 720p • Frame Drop • Seek\nJanela Separada Sobreposta (F11)"]
    B -->|"pitch != 0 st\n(só R; L zero-copy)"| P["🎼 Pitch Worker Off-RT\nPhase Vocoder STFT (realfft)\n+ SincFixedIn (0-sample drift)"]
    T["🗣️ Worker TTS Offline\nWinRT OneCore em memória\nPré-roll 1,5x + Orientações L"] -->|"Exclusivo L (R = 0.0)"| C
    PR["⏱️ Probe Worker (Header-Only)\nDuração Total • Restante • ETA"] -.->|"Metadados (0 PCM)"| A
    B -->|"pitch == 0 st (bypass)"| C["🧠 Engine Hard-Real-Time Rust\nCallback Lock-Free (rtrb)\nMaster Clock WASAPI"]
    P --> C
    C -.->|"position_frames (lock-free)"| V
    C -->|"Canal L (0.0 crosstalk)"| D["🎧 Canal L — Click / Guia + Voz\nFone / IEM da Banda\n(Tom intacto • Sem compressão)"]
    C -->|"Canal R + Limiter -1.0 dBFS"| E["🔊 Canal R — VS Mono\nDirect Box → Mesa / PA (FOH)\n(Tom ajustável • Zero vazamento L)"]
```

- **Zero alocações de memória, zero mutexes e zero I/O de disco** dentro da thread de áudio real-time (`liveaudio-wasapi-rt`).
- **Prioridade Windows MMCSS (`"Pro Audio"`)** e reciclagem de buffers *off-thread* via ring buffers lock-free (`rtrb`).
- **Crosstalk digital rigorosamente `0.0` (`-∞ dBFS`)** validado por testes automatizados.

---

## ⬇️ Download e Uso Rápido

1. Baixe **`liveaudio.exe`** na página de [**Releases (v1.5.1)**](https://github.com/diogots/liveaudio/releases/latest).
2. Execute o `liveaudio.exe` *(na 1ª vez em outro PC, se o Windows SmartScreen aparecer, clique em **Mais informações → Executar assim mesmo**)*.
3. Se quiser ajustar o **Tema** (*Seguir Sistema*, *Escuro* ou *Claro*) ou o **Idioma** (*Português-BR*, *English* ou *Español*), clique em **`⚙ Configurações`** no topo esquerdo.
4. Selecione sua placa em **WASAPI Exclusive**, confira o cabeamento com **`TESTAR L (CLICK)`** e **`TESTAR R (VS)`**, escolha suas opções de automação (*Pular silêncio final*, *Anunciar nome no Click*, *Intervalo*) e adicione suas músicas.

👉 Veja o passo a passo completo de cabeamento, Direct Box e configuração do Windows em [**docs/GUIA_DE_PALCO.md**](./docs/GUIA_DE_PALCO.md).

---

## ⌨️ Atalhos de Teclado no Palco (100% Sem Mouse)

| Tecla | Ação |
| :---: | :--- |
| **`Espaço`** | **PLAY / STOP** (com rampa suave *click-free* e debounce anti-duplo disparo) |
| **`Esc`** / **`F12`** | **PANIC STOP** (fade-out suave de emergência `350 ms` / cancela contagem) |
| **`H`** / **`P`** | **ESPERAR / ▶ RETOMAR** (segura/retoma disparo automático entre músicas) |
| **`↑`** / **`↓`** | **Deslizar pela playlist** (navega e rola o setlist sem interromper a música atual) |
| **`PageUp`** / **`PageDown`** | **Deslizar rápido** pela playlist (5 músicas por vez) |
| **`End`** | **Ir para a última música** da playlist (destaca e rola até o fim) |
| **`Home`** | **Voltar para a música em execução** no topo da lista *(2º toque vai à 1ª faixa)* |
| **`Enter`** | **Acionar música destacada**: toca imediatamente (se parado) ou coloca como `PRÓXIMA` (se tocando) |
| **`→`** / **`←`** | **Próxima / Anterior** no transporte (avança/volta e mantém a ativa no topo) |
| **`M`** | Mute / Unmute **Canal L (Click)** |
| **`Shift + M`** | Mute / Unmute **Canal R (VS)** |
| **`Ctrl + F`** | **Buscar música** no setlist (`↑`/`↓` + `Enter` seleciona direto; `Esc` limpa e volta à ativa) |
| **`F11`** | **Tela cheia / janela** na janela de vídeo MP4 *(todos os atalhos de palco continuam ativos com foco no vídeo)* |

---

## 🛠️ Compilar do Código-Fonte & Testes

Pré-requisitos no Windows: **Rust (`rustup`)** + **Visual Studio 2022 C++ Build Tools** *(e `FFmpeg` no PATH apenas para rodar os testes sintéticos de decodificação WAV/MP3/WMA)*.

```powershell
# Clonar o repositório
git clone https://github.com/diogots/liveaudio.git
cd liveaudio

# Rodar todos os 42 testes (soak test 30 min @ 48 kHz, WAV/MP3/WMA/MP4 decode + probe, silêncio R, TTS WinRT + Orientações L, Pitch, Vídeo 720p, portabilidade, duração/ETA, WCAG Claro/Escuro e i18n)
cargo test --release

# Gerar o executável único 100% standalone (target\release\liveaudio.exe)
cargo build --release
```

> **Benchmarks automatizados (`cargo test --release`)**: **42/42 testes aprovados** sem warnings — validação matemática WCAG 2.1 AA de todos os pares de cor nos temas Claro e Escuro, integridade das traduções PT-BR/EN/ES, portabilidade relativa/UNC e retrocompatibilidade de `.json`, sondagem *header-only* de duração (`WAV`/`MP3`/`WMA`/`MP4`) e cálculo de ETA com virada de meia-noite, varredura de 10 s de silêncio final em **`~1,4 ms`**, síntese TTS em memória (pré-roll e orientações L com `R = 0.0`), decodificação de vídeo H.264 1080p→720p em streaming (`3,5 MB`/frame, `0%` CPU RT), transposição de 4 min @ 48 kHz mono em background (`0%` CPU RT, `0-sample drift`), e *soak test* de **30 minutos contínuos de DSP a 48 kHz** abaixo de **`< 0,3%` de carga RT**.

---

## 📚 Documentação do Projeto

- 📄 [Termo de Abertura do Projeto (TAP)](./docs/TERMO_DE_ABERTURA.md)
- 📋 [Especificação de Requisitos de Software (ERS)](./docs/REQUISITOS.md)
- 🎤 [Guia Rápido de Palco & Soundcheck](./docs/GUIA_DE_PALCO.md)

---

## 🎸 Origem do Projeto & Créditos

O **LiveAudio** nasceu de uma demanda real de palco e é validado continuamente em produção, **show a show**:

- **Ideia inicial e desenvolvimento:** **Prof. Me. Diogo Tavares**, unindo a experiência como professor de Desenvolvimento de Software, Sistemas de Informação e Ciência da Computação à vivência como cantor e músico profissional no **José & Diogo – Explosões Sertanejas**.
- **Testes, QA e ideias de novas features:** **Djoan Daniel Santos**, analista de infraestrutura e baixista profissional no **José & Diogo – Explosões Sertanejas**.

---

## ⚖️ Licenciamento Dual (GPLv3 + Comercial)

Copyright © 2026 **Diogo Tavares**.

O **LiveAudio** segue o modelo de **Licenciamento Dual** (estilo JUCE / FFTW):

- 🟢 **Open Source — GNU GPLv3 (Gratuito)**: consulte [LICENSE](./LICENSE). Você pode usar, estudar, modificar e distribuir livremente, desde que qualquer obra derivada distribuída permaneça aberta sob a mesma licença **GPLv3**.
- 🔵 **Licença Comercial (Código Fechado / Proprietário)**: consulte [COMMERCIAL_LICENSE.md](./COMMERCIAL_LICENSE.md) para incorporar o LiveAudio em produtos proprietários, criar versões *white-label* fechadas ou contratar customizações (ASIO, pedal MIDI, multitrack).
