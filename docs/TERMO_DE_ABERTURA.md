# Termo de Abertura do Projeto (TAP) — LiveAudio

| Campo | Descrição |
| :--- | :--- |
| **Nome do Projeto** | **LiveAudio** — Player Desktop de VS (L/R) para Execução ao Vivo |
| **Versão do Documento** | `1.0` |
| **Data** | `17/12/2026` |
| **Patrocinador / Product Owner** | Diogo Tavares |
| **Público-Alvo** | Uso próprio / banda do projeto (operado no palco por músico ou técnico de som) |
| **Plataforma Alvo** | Windows 10/11 (x64) — aplicativo desktop nativo |
| **Stack Tecnológica** | **Rust** (`cpal`, `rtrb`, `symphonia` + **Windows Media Foundation** para WMA, `egui`/`eframe`) + `FFmpeg` (ferramenta auxiliar offline) |

---

## 1. Justificativa e Problema de Negócio

Durante shows ao vivo com uso de **VS (Virtual Sound / Playback)** no formato clássico estéreo dividido (**L = Click/Guia** para fone/IEM e **R = VS mono** para mesa de som/PA), players multimídia genéricos e DAWs completas apresentam problemas críticos de palco:

- **Risco de disparo acidental**: clicar em uma música para preparar o repertório frequentemente interrompe a faixa atual ou inicia reprodução imediata no PA.
- **Vazamento entre canais (L/R bleed)**: players comuns operam sobre o mixer compartilhado do Windows sujeito a aprimoramentos de áudio/espacialização que podem vazar o Click (L) para o PA (R).
- **Instabilidade e estalos**: interrupções por Garbage Collector, leitura bloqueante de disco ou cortes abruptos de buffer geram travamentos (dropouts/xruns) e estalos perigosos em sistemas de PA.
- **Interface inadequada para palco**: botões pequenos, baixo contraste e excesso de menus dificultam a operação rápida em touchscreen ou teclado sob pouca ou muita iluminação.

O **LiveAudio** nasce como um player nativo, dedicado, leve e previsível, projetado exclusivamente para entregar **confiabilidade de palco** na execução de VS em L/R.

---

## 2. Objetivos do Projeto

1. **Disparar trilhas de VS em L/R com isolamento total**: garantir que o canal **L (Click/Guia)** e o canal **R (VS)** permaneçam estritamente separados até a saída física da placa de áudio.
2. **Garantir execução estável e sem estalos**: operar com engine de áudio hard-real-time em Rust (callback sem alocações, sem locks e sem I/O de disco), com transições suaves (*click-free*) em Play, Stop, Mute e Panic Stop.
3. **Proteger a operação ao vivo contra interrupções acidentais**: implementar fila inteligente onde, se **não houver música tocando**, a música clicada/adicionada já pode tocar imediatamente; porém, se **já houver música tocando**, ela **nunca interrompe** a faixa atual e entra na fila como próxima.
4. **Facilitar operação sob pressão de palco**: oferecer interface de alto contraste, botões grandes otimizados para **touchscreen**, atalhos dedicados de **teclado** e ferramentas rápidas de **soundcheck** ("Testar L / Testar R" + medidores VU independentes).

---

## 3. Critérios de Sucesso (MVP v1.0)

O MVP será considerado pronto para estrear em show quando atingir todos os critérios abaixo:

- **Zero dropouts (`0 xruns`)** em teste contínuo (*soak test*) de 30 minutos em build Release com trocas de faixa, ajustes de volume/mute e inserção de músicas na fila.
- **Latência de disparo imperceptível (`< 15 ms`)** ao acionar Play na música armada.
- **Isolamento L/R comprovado**: ao mutar R ou clicar em "Testar L", nível medido no canal R igual a silêncio absoluto (`-∞ dBFS`), e vice-versa.
- **Zero estalos audíveis** ao iniciar, parar, mutar ou acionar **Panic Stop** durante sinal contínuo.
- **Regra de fila validada**: com o player parado, clicar/adicionar uma música inicia a reprodução imediatamente; enquanto há música tocando, adicionar/selecionar outra música nunca interrompe o áudio e a coloca na fila como próxima.
- **Operação completa via teclado e touchscreen** sem necessidade de menus escondidos durante o show.

---

## 4. Escopo do Projeto

### 4.1 Incluído no MVP (Versão 1.0)

- Importação e reprodução de **arquivos estéreo já splitados (`L = Click/Guia`, `R = VS mono`)** nos formatos **`WMA`, `MP3`, `M4A`, `WAV` e `FLAC`**, com decodificação nativa no Windows (`symphonia` + **Windows Media Foundation** para `.wma`) e pré-decodificação/resampling para `48 kHz` fora da thread de áudio.
- **Setlist salvável e editável**: criar, abrir, salvar, adicionar faixas, remover e reordenar repertórios de show em arquivo local (`.json`).
- **Regra de fila segura**: se não houver música tocando, clicar/adicionar a música pode iniciar a reprodução imediatamente; se já houver música tocando, ela entra na fila como próxima sem interromper a execução atual.
- **Modo de fim de faixa configurável**: `Stop at End` (pausa ao finalizar a música) ou `Segue / Auto-Próxima` (dispara a próxima música da fila ao terminar).
- **Controles independentes L e R**: faders de volume, botões de Mute e medidores VU em tempo real separados para **L (Click)** e **R (VS)**.
- **Ferramentas de Soundcheck**: seleção de dispositivo/modo de áudio (**WASAPI Exclusive** e **WASAPI Shared**) e botões **"Testar L"** / **"Testar R"** (tom/clique de teste isolado por canal).
- **Segurança de palco**: botão **Panic Stop** (fade-out suave de emergência), proteção contra duplo disparo acidental e bloqueio de suspensão/hibernação do Windows durante o show.
- **Controles de operação**: atalhos globais de **teclado + mouse** e interface otimizada para **touchscreen** (modo escuro de alto contraste e alvos de toque grandes).

### 4.2 Fora do Escopo do MVP (Roadmap Futuro — v1.1 / v2.0)

- Suporte a **controladores / pedais MIDI USB** (mapeamento de Play, Stop, Próxima, Panic via `midir`).
- Suporte a **dois arquivos mono separados** por música (`click.wav` + `vs.wav`) além do arquivo estéreo splitado.
- Roteamento **multitrack (4+ saídas)** via interfaces USB/ASIO.
- **Marcadores de seção, loop e jump ao vivo** (repetir Refrão, ir para Outro).
- **Metrônomo interno sintetizado por BPM** (independente de arquivo de click).
- **Controle remoto via celular/tablet** na rede local (OSC / Web UI local).
- **Suporte nativo a macOS / Linux** (a arquitetura em Rust já facilita portabilidade futura, mas o foco de testes da v1.0 é Windows).

---

## 5. Premissas e Restrições

### Premissas
- Os arquivos de VS da banda já estão renderizados em estéreo splitado com **Canal Esquerdo (L) = Click/Guia** e **Canal Direito (R) = VS mono**, podendo estar em formatos comuns como **WMA, MP3, M4A, WAV ou FLAC**.
- O player deve decodificar diretamente `WMA` e `MP3` no Windows sem exigir que o operador converta manualmente antes do ensaio/show, mantendo o processamento interno em `f32` na taxa nativa da placa (`48 kHz`).
- O computador de palco executará Windows 10/11 com plano de energia em **Alto Desempenho** e saída estéreo dedicada (placa de som/interface + cabo Y/Direct Box estéreo).

### Restrições
- Aplicativo distribuído como **executável desktop nativo** (sem dependência de navegador, servidor externo ou internet durante o show).
- Sem licenças pagas obrigatórias para uso pessoal/da banda (stack open-source MIT/Apache-2.0).
- A thread de callback de áudio **não pode** realizar alocações de memória, travamento de mutex ou leitura de disco.

---

## 6. Riscos Principais e Mitigações

| Risco | Impacto | Probabilidade | Estratégia de Mitigação |
| :--- | :---: | :---: | :--- |
| **Vazamento de Click (L) no PA (R)** por aprimoramentos do Windows ou *Joint Stereo* em MP3/WMA de baixo bitrate | Crítico | Média | Priorizar **WASAPI Exclusive**, disponibilizar botões **Testar L / Testar R** no soundcheck e exibir aviso em arquivos lossy (`MP3`/`WMA`) para conferência de vazamento no ensaio (e preferência por *Dual Mono* / bitrate alto ou WAV). |
| **Interrupção acidental no meio da música** | Crítico | Alta | Regra estrita de fila (se houver música tocando, adicionar/clicar enfileira como próxima sem interromper a execução atual) e debounce contra duplo disparo. |
| **Travamento / dropout (xrun) no show** por disco lento ou pico de CPU | Crítico | Média | Callback 100% lock-free em Rust (`cpal` + `rtrb`), leitura de disco em thread separada com ring buffer de 2–4 s e pré-carregamento da próxima faixa em RAM. |
| **Estalo alto no PA** ao parar ou mutar música | Alto | Média | Rampa suave (meio-cosseno `10–20 ms`) em Play/Stop/Mute e fade-out de `300–500 ms` no Panic Stop. |
| **Diferença brusca de volume** entre músicas do setlist | Médio | Alta | Padronização pré-show via skill `audio-loudness-and-restoration` + ganho por música no setlist + limiter de segurança no canal R (VS). |
| **Windows suspender tela/USB** durante intervalos | Alto | Média | Chamar `SetThreadExecutionState` enquanto o modo show estiver ativo. |

---

## 7. Marcos de Entrega (Roadmap v1.0)

| Marco | Entregável Principal | Critério de Saída |
| :--- | :--- | :--- |
| **M0 — Fundação** | Skills de áudio, ambiente Rust/FFmpeg/MSVC, TAP e Requisitos | `rustc` compila/linka binário nativo e docs versionados no Git |
| **M1 — Engine Real-Time L/R** | Motor `cpal` + `rtrb` + `symphonia`, WASAPI Exclusive/Shared, ganho/mute L/R, VU e Testar L/R | Reprodução estéreo isolada sem xruns e testes unitários de ganho/fade |
| **M2 — Fila, Transporte e Setlist** | Fila segura (toca se parado; enfileira se tocando), Stop at End vs Segue, Panic Stop, pré-carregamento e persistência JSON | Todos os cenários de fila e transição validados por testes |
| **M3 — Interface de Palco (egui)** | UI alto contraste otimizada para touchscreen + atalhos de teclado + painel de soundcheck | Fluxo completo operável por toque e teclado a 60 FPS |
| **M4 — Homologação de Palco (v1.0)** | Soak test 30 min, teste real com interface/cabo Y e checklist de soundcheck | Zero xruns, zero vazamento L/R, build Release pronto para show |

---

## 8. Stakeholders e Aprovação

| Papel | Responsável | Responsabilidade |
| :--- | :--- | :--- |
| **Patrocinador / Operador Principal** | Diogo Tavares | Definição de prioridades de palco, validação em ensaio/soundcheck e aprovação das entregas |
| **Desenvolvimento & Engenharia de Áudio** | Equipe LiveAudio / Assistente | Arquitetura Rust real-time, implementação, testes automatizados e empacotamento |
