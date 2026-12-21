# Especificação de Requisitos de Software (ERS) — LiveAudio v1.3.0

| Campo | Descrição |
| :--- | :--- |
| **Projeto** | **LiveAudio** — Player Desktop de VS em L/R para Show |
| **Versão** | `1.3.0` |
| **Data** | `20/12/2026` |
| **Referência** | [Termo de Abertura do Projeto](./TERMO_DE_ABERTURA.md) |

**Convenção de Prioridades (MoSCoW):**
- **Must**: Obrigatório para estabilidade e operação segura em show.
- **Should**: Muito desejável para agilidade e ergonomia de palco.
- **Could**: Planejado para evoluções futuras (`v1.4` / `v2.0`).

---

## 1. Regras de Negócio de Palco (RN — Invariantes)

Estas regras têm prioridade máxima sobre qualquer conveniência de interface:

- **RN-01 — Isolamento Estrito L/R**: O canal **Esquerdo (L)** destina-se exclusivamente ao **Click / Guia / Voz de Pré-roll** e o canal **Direito (R)** destina-se exclusivamente ao **VS mono**. O player **nunca** deve somar L+R para mono, aplicar pan cruzado ou enviar áudio do canal L para a saída R (e vice-versa).
- **RN-02 — Regra de Fila e Disparo Seguro**:
  - **Se nenhuma música estiver tocando (player parado)**: ao clicar, abrir pelo Explorer ou confirmar (`Enter`) uma música para execução, o player inicia a reprodução imediatamente (disparo ágil no palco). *(Exceção de segurança: abrir um arquivo de setlist `.json` salvo apenas carrega o repertório em estado parado.)*
  - **Se já houver uma música tocando**: clicar, adicionar ou confirmar (`Enter`) outra música **NUNCA** deve interromper, pausar ou causar glitch na música em execução — ela entra automaticamente na **fila como próxima** (*Up Next*).
- **RN-03 — Transições 100% Sem Estalos (Click-Free)**: Toda mudança de estado de áudio (`Play`, `Stop`, `Mute L`, `Mute R`, `Seek`, corte de silêncio final e `Panic Stop`) deve aplicar rampa suave de ganho (meio-cosseno de `5–20 ms` para ações normais, `6 ms` para *seek* e `350 ms` para `Panic Stop`), evitando qualquer descontinuidade abrupta no PA ou no fone.
- **RN-04 — Disparo Instantâneo (Pré-Carregamento)**: A música armada e a próxima da fila devem ser pré-decodificadas em RAM (junto com o buffer de pré-roll TTS, quando ativo) antes do disparo, garantindo início imediato no próximo callback de áudio sem bloqueio de disco.
- **RN-05 — Comportamento Explícito no Fim da Faixa**: O comportamento ao término de cada música deve ser sempre visível e previsível (`Stop at End` ou `Segue / Auto-Próxima`), com opção de sobrescrita individual por música. O padrão de fábrica deve ser **`Stop at End`** para máxima segurança.
- **RN-06 — Proteção Contra Acionamento Acidental**: Os comandos de disparo (`Play`, `Próxima`, `Anterior`, `Enter`, clique na lista e `ESPERAR / RETOMAR`) devem possuir debounce (`>= 300 ms`) para evitar disparos duplos acidentais em touchscreen ou teclado.
- **RN-07 — Fim Efetivo pelo Conteúdo Musical (Canal R / VS)**: O término efetivo de uma faixa considera exclusivamente o áudio musical destinado ao PA (canal R), ignorando sobras de silêncio ou trechos somente de click no canal L, preservando a cauda sonora final (reverb/pratos) e nunca truncando faixas cujo canal R não possua sinal musical.
- **RN-08 — Anúncio Restrito ao Fone e Regra de Título Curto**: O anúncio falado do nome da música serve exclusivamente para orientação da banda no canal L (fone/IEM), jamais podendo ser audível pelo público (canal R / PA). Para agilidade no palco, deve pronunciar somente o título principal da música — removendo prefixos numéricos (`01 - `, `02. `) e **cortando na primeira vírgula `,` ou traço `-`/`–`/`—`**, descartando nomes de artistas e tags técnicas de playback.
- **RN-09 — Preservação do Histórico da Setlist e Navegação Não Destrutiva**: Músicas já executadas **nunca** são excluídas da setlist ao avançar — permanecem acessíveis no repertório (para consulta ou bis) enquanto o foco visual acompanha a faixa ativa no topo. Explorar a setlist pelo teclado **nunca** interrompe ou substitui a faixa em execução sem confirmação explícita (`Enter`, obedecendo à **RN-02**).
- **RN-10 — Espontaneidade para Fala do Cantor entre Músicas**: Mesmo em sequências automáticas (*Segue*) ou durante contagem de intervalo entre faixas, o operador deve poder segurar o avanço da próxima música a qualquer instante sem interromper a faixa em execução, garantindo liberdade para o cantor falar espontaneamente com o público e retomando o fluxo automático assim que sinalizado.
- **RN-11 — Transposição Exclusiva do VS (Canal R) com Preservação de Andamento e Ajuste Pré-Execução**: O ajuste de tom em semitons aplica-se exclusivamente ao conteúdo musical destinado ao PA (Canal R / VS), mantendo o Click, Guia e Voz de pré-roll (Canal L) 100% inalterados e sincronizados no mesmo andamento original (*0-sample drift*). A alteração de tom é permitida apenas antes do disparo da música (faixa parada), jamais modificando o tom durante a execução ao vivo.
- **RN-12 — Áudio Soberano e Vídeo Não-Bloqueante (MP4)**: Em arquivos de vídeo (`.mp4`/`.m4v`), o áudio do show tem prioridade absoluta sobre o vídeo — todo o som continua obedecendo integralmente ao isolamento L/R (**RN-01**) e o relógio do áudio é o mestre de sincronismo; fechar manualmente a janela de vídeo ou ocorrer falha de decodificação de vídeo **jamais** pode interromper, pausar ou atrasar a execução musical no PA.
- **RN-13 — Visibilidade Automática e Contínua da Letra no Palco**: Quando a exibição de vídeo estiver ativa para a faixa, a janela de vídeo deve abrir automaticamente sobreposta ao iniciar a música, permanecer aberta sem piscar ao emendar dois vídeos seguidos (*Segue* sem intervalo) e fechar automaticamente ao término, pausa, intervalo ou transição para uma faixa sem vídeo, mantendo sempre ativos os comandos de operação e emergência do show.

---

## 2. Requisitos Funcionais (RF)

### 2.1 Gestão de Mídia, Setlist e Busca

| ID | Requisito | Prioridade | Critério de Aceite |
| :--- | :--- | :---: | :--- |
| **RF-01** | **Importar arquivos de VS estéreo (L/R)** via seletor de arquivos, arrastar e soltar (*drag & drop*) ou Explorer (*Abrir com*), suportando **`WMA`, `MP3`, `M4A`, `WAV`, `FLAC`, `OGG`, `MP4` e `M4V`** nativamente no Windows (`symphonia` + Windows Media Foundation). | **Must** | Arquivo importado em qualquer um dos formatos acima carrega sem conversão manual prévia e exibe nome, duração, taxa de amostragem (`Hz`), canais e codec; em `.mp4` seleciona exclusivamente a trilha de áudio no motor L/R; arquivos mono exibem alerta claro e são roteados com segurança apenas para R. |
| **RF-02** | **Criar, editar, salvar e abrir setlists** em arquivo local estruturado (`.json`), preservando ordem das músicas, modo de fim de faixa e ganho individual por música. | **Must** | Fechar e reabrir o app restaurando um `.json` carrega exatamente a mesma lista e configurações em estado parado; arquivos ausentes no disco são sinalizados em vermelho (`AUSENTE`) sem travar o app. |
| **RF-03** | **Reordenar e remover músicas do setlist** (botões Subir/Descer/Remover), inclusive enquanto outra música está tocando. | **Must** | Reordenar ou remover faixas fora de execução não gera xruns nem altera a faixa atualmente em reprodução; a faixa em execução não pode ser removida enquanto toca. |
| **RF-04** | **Validação pré-show de metadados das faixas**: sinalizar visualmente faixas com taxa diferente da placa (`44.1 kHz` → `48 kHz`), arquivos mono ou formato lossy (`WMA`/`MP3`/`M4A`, risco de *Joint Stereo*). | **Should** | Selo colorido na linha da música indica codec/taxa, aviso `Lossy` ou `MONO (só R)` sem impedir a reprodução. |
| **RF-05** | **Ajuste de ganho trim por música** (`-12.0 dB` a `+6.0 dB`) aplicado exclusivamente ao canal R (VS) para nivelar diferenças de volume entre faixas. | **Should** | Trim salvo no setlist `.json` e aplicado em tempo real sem alterar o volume do Click (L). |
| **RF-19** | **Busca textual rápida no setlist (`Ctrl + F`)**: filtro em tempo real por múltiplos termos, insensível a maiúsculas e acentos (`coracao` encontra `Coração Partido`), pesquisando em título e nome de arquivo. | **Should** | Filtra instantaneamente sem travar áudio; permite navegar pelos resultados com `Cima`/`Baixo`/`End`, acionar com `Enter` (limpando a busca) e cancelar com `Esc`. |
| **RF-22** | **Integração com Windows Explorer (*Abrir com* / duplo clique)**: receber arquivos abertos externamente na janela já ativa do player seguindo **RN-02** e **RNF-16**. | **Must** | Duplo clique em arquivos no Windows Explorer traz a janela existente ao foco e dispara/enfileira as faixas conforme RN-02, sem abrir segunda janela. |

### 2.2 Transporte, Fila e Automação de Palco

| ID | Requisito | Prioridade | Critério de Aceite |
| :--- | :--- | :---: | :--- |
| **RF-06** | **Regra de fila e disparo seguro (RN-02)**: se parado, clicar/adicionar/confirmar inicia reprodução imediatamente; se tocando, insere como `PRÓXIMA` sem interromper a faixa atual. | **Must** | Com Música A tocando, selecionar ou adicionar Música B mantém Música A intacta e coloca Música B como `PRÓXIMA` já em pré-carregamento. |
| **RF-07** | **Controles de transporte de palco**: `PLAY`, `STOP` (com retorno ao início da faixa armada), `PRÓXIMA` e `ANTERIOR`, além de tempo decorrido e **tempo restante** em fonte grande. | **Must** | `PLAY` inicia música pré-carregada em `< 15 ms`; tempo restante muda para cor de alerta nos últimos `15 s` da faixa. |
| **RF-08** | **Modo de fim de faixa (`Stop at End` vs `Segue / Auto-Próxima`)**: alternável globalmente e individualmente por música no setlist. | **Must** | Em `Stop at End`, encerra limpo e arma a próxima sem tocar; em `Segue`, dispara a próxima automaticamente (respeitando eventual intervalo configurado). |
| **RF-09** | **Panic Stop (Fade-out de emergência)**: botão dedicado destacado (`Esc` / `F12`) que realiza fade-out suave (`350 ms`) e encerra reprodução/contagens imediatamente. | **Must** | Acionar `Panic Stop` durante pico musical ou pré-roll reduz o sinal a zero sem estalo audível e deixa o transporte em `PARADO`. |
| **RF-10** | **Pré-carregamento automático da próxima música** (*Up Next*) em background assim que a faixa atual carrega ou a fila muda. | **Must** | Trocar para a próxima música não gera atraso perceptível de leitura de disco nem xrun no callback. |
| **RF-20** | **Controle de Espera de Palco (`ESPERAR / ▶ RETOMAR [H]`) — implementa RN-10**: pausar o avanço automático (`Segue`) ao fim da faixa atual ou cancelar uma contagem de intervalo para o cantor falar com a plateia. | **Must** | Ativar `ESPERAR` segura o show em `AGUARDANDO FALA` ao fim da música; clicar novamente (`RETOMAR FILA`) dispara a música armada na hora e retoma o `Segue`. |
| **RF-21** | **Cursor de progresso interativo (*Click-Free Seek Scrubber*)**: clicar ou arrastar na barra de progresso para saltar a qualquer ponto da música com pré-visualização do tempo. | **Should** | *Seek* aplica micro-fade cosseno de `6 ms` sem estalo e pula automaticamente o pré-roll TTS (tocando direto a partir do ponto escolhido). |
| **RF-24** | **Remoção automática de silêncio final no canal R (`Pular silêncio final (VS)`) — implementa RN-07**: varredura reversa em janelas RMS de `50 ms` (`-45 dBFS`), margem de cauda de `400 ms` e corte mínimo de `1,0 s`. | **Should** | Elimina sobras longas de silêncio ou click-only no fim do arquivo; exibe duração efetiva economizada na lista (ex.: `03:42 (-14s)`); aplica fade-out de `15 ms` antes de disparar o fim da faixa; toggle persistido em `config.json`. |
| **RF-25** | **Pré-roll falado do nome da música exclusivo no canal L (`Anunciar nome no Click (1,5x)`) — implementa RN-08**: síntese offline em memória via WinRT (`1,5x`, normalizado `-5 dBFS`, respiro `100 ms`), aplicando regra de corte por `,` ou `-`. | **Should** | Anuncia o título limpo apenas no fone (L) com `R = 0.0` (zero vazamento no PA) antes do frame `0`; pré-sintetizado em background no preload; toggle persistido em `config.json`. |
| **RF-26** | **Intervalo configurável entre músicas (`Intervalo: 0.0–30.0 s`)**: pausa cronometrada entre o fim de uma faixa e o disparo automático da próxima em modo `Segue`. | **Should** | Arma e pré-carrega a próxima faixa imediatamente exibindo `⏳ PRÓXIMA EM X.Xs`; `PLAY`/`Espaço` dispara antes, `STOP`/`Panic` cancela, `ESPERAR [H]` converte em espera de fala; salvo em `config.json`. |
| **RF-28** | **Ajuste de tom em semitons (`-6` a `+6 st`) por música e controle rápido — implementa RN-11**: ajuste individual `Tom -6..+6 st` na Lista de Execução (salvo no setlist `.json`) e controle rápido `Tom VS (R)` no painel esquerdo sincronizado com a faixa ativa. | **Should** | Bloqueado durante reprodução e sob *Travar Palco*; pré-processado automaticamente no preload da próxima faixa; exibe indicador `⏳ Ajustando tom (VS)...` enquanto processa; dispara automaticamente se `PLAY` for acionado durante o ajuste. |
| **RF-29** | **Janela separada sobreposta de vídeo MP4 sincronizada ao áudio — implementa RN-12 e RN-13**: exibe vídeo de faixas `.mp4`/`.m4v` em janela separada (`AlwaysOnTop`, tela cheia `F11`, memória de posição/tamanho/fullscreen em `config.json`), com toggle global `Exibir vídeo (MP4)` e override individual `VID / SEM VID` salvo no setlist `.json`. | **Should** | Abre automaticamente ao iniciar `.mp4` (inclusive exibindo frame 0 durante pré-roll TTS), ressincroniza em *Seek* e *Pitch Shifter*, troca sem fechar/piscar entre dois `.mp4` em `Segue` sem intervalo, fecha automaticamente ao fim/parar/intervalo/faixa sem vídeo, e fechar no `X` oculta só o vídeo sem parar o áudio. |

### 2.3 Roteamento L/R, Mixagem e Soundcheck

| ID | Requisito | Prioridade | Critério de Aceite |
| :--- | :--- | :---: | :--- |
| **RF-11** | **Controles independentes de Volume e Mute para L (Click) e R (VS)** com suavização (*one-pole smoothing*) livre de *zipper noise*. | **Must** | Ajustar volume ou mutar L não afeta R, e vice-versa; movimentação rápida dos faders não produz cliques/estalos. |
| **RF-12** | **Medidores VU / Peak em tempo real separados para L (Click) e R (VS)** com indicador de *clipping* (pico `>= -0.5 dBFS`). | **Must** | Medidores atualizam a ~60 FPS via atomics sem bloquear o callback de áudio, mostrando atividade independente em L e R. |
| **RF-13** | **Botões de Soundcheck `TESTAR L (CLICK)` e `TESTAR R (VS)`**: disparam tom senoidal de `1 kHz` a `-12 dBFS` isoladamente no canal escolhido. | **Must** | Só funcionam quando o transporte principal está parado (desligam automaticamente ao dar `PLAY`); confirmam fisicamente L→Fone e R→Mesa no soundcheck. |
| **RF-14** | **Seleção de dispositivo de saída e modo WASAPI (`Exclusive` / `Shared`)** na interface, exibindo taxa de amostragem e tamanho do buffer ativos com fallback automático. | **Must** | Permite escolher a interface correta, alternar Exclusive/Shared e recuperar-se com aviso claro se Exclusive estiver indisponível ou o dispositivo for desconectado. |

### 2.4 Controles de Entrada, Navegação Sem Mouse e Interface de Palco

| ID | Requisito | Prioridade | Critério de Aceite |
| :--- | :--- | :---: | :--- |
| **RF-15** | **Atalhos completos de teclado para operação sem mouse**: `Espaço` = Play/Stop, `Esc`/`F12` = Panic Stop, `H`/`P` = Esperar/Retomar, `←`/`→` = Transporte Anterior/Próxima, `↑`/`↓` = Deslizar playlist, `PageUp`/`PageDown` = Deslizar 5 faixas, `End` = Última música, `Home` = Voltar à ativa no topo (2º toque: 1ª faixa), `Enter` = Tocar/Enfileirar selecionada (RN-02), `M` / `Shift+M` = Mute L / R, `Ctrl+F` = Buscar, `F11` = Tela cheia da janela de vídeo. | **Must** | Todos os fluxos de palco operáveis 100% no teclado, inclusive com o foco na janela de vídeo sobreposta; atalhos globais não disparam durante digitação (exceto `↑`/`↓`/`End`/`Enter`/`Esc` integrados à caixa de busca). |
| **RF-16** | **Interface 50/50 otimizada para Touchscreen e palco**: tema escuro de alto contraste, coluna esquerda (Execução/Soundcheck/Mixer) e direita (Lista de Execução), tipografia grande e botões com alvo mínimo `>= 52 px`. | **Must** | Todas as ações essenciais de show são operáveis confortavelmente em touchscreen ou teclado com leitura clara sob luz de palco. |
| **RF-23** | **Trava de Palco (*Stage Lock*)**: alternador `Travar Palco` / `Palco Travado` na barra superior. | **Should** | Quando travado, bloqueia troca de dispositivo, abertura de setlist, reordenação/remoção, trim VS, tom e opções de automação (silêncio, TTS, intervalo e vídeo), evitando toques acidentais. |
| **RF-27** | **Auto-scroll automático da setlist (faixa ativa no topo) e navegação visual por cursor**: rolagem acompanha automaticamente o avanço das músicas mantendo a faixa em execução no topo (sem excluir as anteriores), com borda ciano de destaque ao navegar via teclado. | **Must** | Ao avançar de música (inclusive nas últimas faixas da lista), a música ativa sobe automaticamente ao topo da área visível; músicas anteriores continuam acessíveis acima via `↑` ou rolagem; `End` leva ao fim sem espaço vazio desperdiçado. |

### 2.5 Segurança, Telemetria e Resiliência

| ID | Requisito | Prioridade | Critério de Aceite |
| :--- | :--- | :---: | :--- |
| **RF-17** | **Indicador de saúde do motor de áudio em tempo real**: exibir contador `XRUN`, carga de CPU do callback (`%` atual e pico) e modo WASAPI ativo com botão `Reset`. | **Must** | Qualquer underrun acende alerta visual vermelho com contador resetável para diagnóstico no soundcheck. |
| **RF-18** | **Limiter de segurança no canal R (VS)** em `-1.0 dBFS` (ataque instantâneo, release suave `60 ms`) para impedir clipping digital na mesa de som. | **Should** | Sinais com ganho/trim excessivo em R ficam estritamente limitados `<= -1.0 dBFS` sem comprimir ou afetar o canal L (Click). |

---

## 3. Requisitos Não Funcionais (RNF)

| ID | Categoria | Requisito | Métrica / Critério Verificável |
| :--- | :--- | :--- | :--- |
| **RNF-01** | **Tempo Real (Hard RT)** | Callback de áudio 100% determinístico em Rust (`wasapi` nativo + `rtrb` + MMCSS `"Pro Audio"`). | Zero alocações/desalocações de heap, zero `Mutex`/`RwLock` e zero I/O de disco dentro da thread RT (`liveaudio-wasapi-rt`); buffers descartados reciclados via ring buffers lock-free. |
| **RNF-02** | **Estabilidade / Confiabilidade** | Ausência de falhas em execução prolongada de show. | `0` xruns durante 30 min contínuos de reprodução em build `--release` (`256` frames @ `48 kHz` = `5,33 ms`), validado por soak test automatizado (`86,4M` frames). |
| **RNF-03** | **Desempenho & Latência** | Resposta imediata de disparo e baixíssimo uso de CPU RT. | Tempo entre `PLAY` e áudio `< 15 ms` (faixa em cache); carga média de CPU do callback `< 30%` do período do buffer (soak `--release` medido `< 1%`). |
| **RNF-04** | **Qualidade de Áudio e Decodificação** | Decodificação nativa multi-formato e pipeline interno `f32`. | Decodificar `WAV`/`FLAC`/`MP3`/`M4A`/`OGG` (`symphonia`) e **`WMA`** nativamente via **Windows Media Foundation** (`MFSourceReader`) em thread de background, reamostrando para a taxa nativa da saída (`rubato` FFT) sem travar a UI ou o áudio. |
| **RNF-05** | **Isolamento L/R** | Separação absoluta entre canais de saída (música, soundcheck e pré-roll TTS). | Crosstalk digital de software rigorosamente `0.0` (`-∞ dBFS`) entre L e R, validado por testes automatizados. |
| **RNF-06** | **Usabilidade em Palco** | Legibilidade, ergonomia Touchscreen e consistência de renderização. | Modo escuro de alto contraste (WCAG AA+), botões primários `>= 52 px`, atualização suave a `60 FPS` e zero caracteres Unicode sem glifo na fonte embutida do `egui`. |
| **RNF-07** | **Prevenção de Interrupções do SO** | Impedir economia de energia durante o show. | Invocar `SetThreadExecutionState` (`ES_CONTINUOUS \| ES_SYSTEM_REQUIRED \| ES_DISPLAY_REQUIRED`) enquanto o app estiver aberto. |
| **RNF-08** | **Persistência Segura e Retrocompatível** | Evitar corrupção de setlists e configurações ao salvar ou atualizar versão. | Escrita atômica (`.json.tmp` + rename) para setlists e `%LOCALAPPDATA%\LiveAudio\config.json`, com `#[serde(default)]` garantindo retrocompatibilidade total entre versões (`v1.0.x` → `v1.3.x`). |
| **RNF-09** | **Portabilidade / Distribuição** | Instalação zero no PC de palco. | Executável único nativo Windows x64 (`liveaudio.exe`, `< 20 MB`, atual `~8,65 MB`), sem runtime Python/JVM/Node.js e sem necessidade de internet. |
| **RNF-10** | **Manutenibilidade** | Arquitetura modular desacoplada. | Separação limpa entre `audio` (`dsp`, `engine`, `pitch`), `decoder` (`symphonia_dec`, `wma_mf`), `video`, `tts`, `setlist`, `ipc`, `config` e `ui_widgets`, com suíte automatizada (`25/25` testes sem warnings). |
| **RNF-11** | **Isolamento e Baixo Custo de Workers (Silêncio & TTS)** | Execução de análises e síntese fora da thread RT e sem bloquear o decode. | Varredura de `10 s` de silêncio final no canal R em `< 5 ms` (medido `~1,2 ms` em `--release`); síntese TTS em thread dedicada (`liveaudio-tts-worker`) com *warm-up* assíncrono no startup (`~27–41 ms`/faixa após aquecido) e `0%` de carga extra no callback WASAPI. |
| **RNF-12** | **Orçamento Controlado de Memória (RAM)** | Evitar crescimento ilimitado de memória em shows longos e custo zero quando recurso está desativado. | Cache LRU de áudio limitado (`MAX_DECODED_CACHE = 4`, preservando atual + próxima); cache TTS limitado (`MAX_TTS_CACHE = 64`, `~160–200 KB`/fala ≈ `~12 MB`); inicialização *lazy* do motor WinRT TTS (**0 MB** adicionais quando desligado). |
| **RNF-13** | **Resiliência e Portabilidade Offline do TTS** | Garantir funcionamento em qualquer PC Windows 10/11 sem nunca travar o show. | Usa WinRT OneCore nativo do Windows (100% offline, `+< 0,5 MB` no binário), seleção automática `pt-BR` → `pt-*` → voz padrão do SO, e *timeout fail-safe* não bloqueante (`750 ms`) que dispara a música sem pré-roll caso o SO não possua vozes ou falhe. |
| **RNF-14** | **Empacotamento Standalone e Metadados Nativos** | Zero dependências externas de runtime e identidade visual no Windows. | Linkagem com CRT estático (`+crt-static`, dispensa `VCRUNTIME140.dll`), ícone de aplicativo e recurso `VERSIONINFO` embutidos automaticamente no `.exe` via `build.rs`. |
| **RNF-15** | **Operabilidade 100% Sem Mouse** | Permitir execução completa de show apenas com teclado. | Todas as operações de repertório, busca, navegação até o fim da lista, enfileiramento, transporte, espera e mute acessíveis por atalhos diretos sem exigir ponteiro de mouse. |
| **RNF-16** | **Instância Única (Singleton) e IPC Local** | Evitar múltiplos processos concorrentes pelo dispositivo WASAPI Exclusive na sessão Windows. | Aquisição de mutex nomeado de kernel (`Local\LiveAudio_SingleInstance_v1`) e servidor IPC TCP loopback (`127.0.0.1:0` com porta persistida em `%LOCALAPPDATA%\LiveAudio\ipc_port`), encaminhando argumentos CLI da instância secundária e encerrando-a de forma limpa. |
| **RNF-17** | **Motor de Pitch Shifting Off-RT em Rust Puro com Compartilhamento Zero-Copy** | Permitir transposição de tom sem comprometer determinismo RT, memória ou licenciamento dual. | Phase Vocoder STFT (`realfft`, janela Hann `N=2048`, overlap `75%`, *Identity Phase Locking*) + resampling `rubato::SincFixedIn` em worker dedicado (`liveaudio-pitch-worker`) com coalescência *latest-wins*; **`0%` de carga na thread RT WASAPI**, **`0 ms` de latência extra no disparo**, canal L compartilhado via `Arc<Vec<f32>>` (`+0 bytes` copiados), cache LRU limitado (`MAX_PITCHED_CACHE = 4`; **`0 MB`** extras quando `0 st`) e precisão `< 1%` com `0-sample drift`. |
| **RNF-18** | **Decodificação de Vídeo Streaming Nativa (Teto 720p) Sem Impacto RT e Zero Dependências** | Exibir vídeo `.mp4` com baixo consumo de recursos, sem FFmpeg/VLC externo e sem risco ao áudio. | Streaming sob demanda via Windows Media Foundation (`MFSourceReader`) em thread dedicada (`liveaudio-video-worker`), teto proporcional **`1280×720`** (720p) com recorte automático de abertura H.264 (*display aperture*) e *frame dropping* automático; **`0,0%` de carga na thread RT WASAPI** (sincronismo lock-free), **`0 MB`** de RAM extra quando fechada/desativada (`~25–40 MB` em uso liberados ao fechar) e `+< 150 KB` no binário standalone. |

---

## 4. Evoluções Futuras (Backlog — v1.4 / v2.0)

| ID | Funcionalidade Futura | Versão Alvo |
| :--- | :--- | :---: |
| **FUT-01** | Mapeamento de pedal / controlador **MIDI USB** (`midir`) para Play, Stop, Próxima, Esperar e Panic | `v1.4` |
| **FUT-02** | Suporte a **2 arquivos separados por música** (`click.wav` → L, `vs.wav` → R) | `v1.4` |
| **FUT-03** | **Marcadores de seção, loop e jump ao vivo** quantizado por compasso | `v1.5` |
| **FUT-04** | **Metrônomo interno por BPM** + suporte a **4+ canais via ASIO** (multitrack) | `v2.0` |
| **FUT-05** | Controle remoto via tablet/celular na rede local (**OSC / HTTP local**) | `v2.0` |

---

## 5. Checklist de Testes de Aceite (Homologação Pré-Show)

Antes de levar uma nova release para um show real, todos os testes abaixo devem passar:

1. **Teste de Isolamento L/R (RN-01 / RN-08)**: Ligar fone no canal L e monitor/mesa no canal R; disparar **Testar L** e **Testar R**; ativar **Anunciar nome no Click (1,5x)** e confirmar que a voz toca exclusivamente no fone (L) com silêncio absoluto no PA (R).
2. **Teste da Regra de Fila & Singleton (RN-02 / RF-22 / RNF-16)**: Com o player parado, clicar/abrir a Música 1 e confirmar início imediato com rampa suave. Com a Música 1 tocando, clicar, dar `Enter` ou abrir a Música 2 no Explorer; validar que a Música 1 não sofre corte/estalo e que a Música 2 entra como `PRÓXIMA` sem abrir segunda janela.
3. **Teste de Fim de Faixa, Silêncio Final, Intervalo e Espontaneidade (RN-05 / RN-07 / RN-10 / RF-20 / RF-24 / RF-26)**: Validar `Stop at End`, `Segue` com `Intervalo > 0` (contagem regressiva + `ESPERAR [H]` segurando para fala do cantor + `RETOMAR` + `PLAY` antecipado) e uma faixa com longa sobra de silêncio/click no final (confirmando corte limpo no canal R com margem de `400 ms` e fade-out sem estalo no Click).
4. **Teste de Operação 100% Sem Mouse (RN-09 / RF-19 / RF-27 / RNF-15)**: Carregar setlist grande (> 15 faixas), avançar músicas validando auto-scroll mantendo a faixa ativa no topo sem excluir as anteriores; navegar com `↑`/`↓`, `PageUp`/`PageDown`, `End`, `Home`, `Ctrl+F` e acionar com `Enter` sem tocar no mouse.
5. **Teste de Panic Stop e Seek (RN-03 / RF-09 / RF-21)**: Acionar `Panic Stop` (`Esc`/`F12`) e arrastar o cursor de *Seek* durante pico musical, confirmando transições suaves sem estalo no PA.
6. **Teste de Ajuste de Tom em Semitons (RN-11 / RF-28 / RNF-17)**: Transpor uma música real em `-2 st` e `+2 st` (parado) e confirmar que apenas o Canal R (VS) muda de tom preservando o BPM, o Canal L (Click) permanece 100% intacto e em sincronismo exato, o controle fica bloqueado enquanto toca e o valor é preservado ao salvar/reabrir o setlist `.json`.
7. **Teste de Vídeo MP4 em Janela Separada (RN-12 / RN-13 / RF-29 / RNF-18)**: Reproduzir dois `.mp4` seguidos em `Segue` e um `.mp3` depois; confirmar abertura automática sobreposta, sincronismo da letra com Seek e Pitch Shifter, troca contínua sem piscar entre os dois `.mp4`, fechamento automático ao entrar no `.mp3`/parar, fechamento manual no `X` sem cortar o áudio, operação de `Espaço`/`Esc`/`F11` com foco na janela de vídeo e respeito ao toggle global e `VID / SEM VID` por música.
8. **Soak Test & Suíte Automatizada (RNF-02 / RNF-11 / RNF-17 / RNF-18)**: Executar `cargo test --release` confirmando `25/25` testes aprovados, `0` warnings, soak test de 30 minutos com carga RT `< 1%` e `liveaudio.exe` standalone `< 20 MB`.
