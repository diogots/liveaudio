# Especificação de Requisitos de Software (ERS) — LiveAudio v1.0

| Campo | Descrição |
| :--- | :--- |
| **Projeto** | **LiveAudio** — Player Desktop de VS em L/R para Show |
| **Versão** | `1.0 (MVP)` |
| **Data** | `17/12/2026` |
| **Referência** | [Termo de Abertura do Projeto](./TERMO_DE_ABERTURA.md) |

**Convenção de Prioridades (MoSCoW):**
- **Must**: Obrigatório para a Versão 1.0 (MVP de estreia em show).
- **Should**: Muito desejável na v1.0 caso não atrase a estabilidade de palco.
- **Could**: Planejado para evoluções futuras (v1.1 / v2.0).

---

## 1. Regras de Negócio de Palco (Invariantes)

Estas regras têm prioridade máxima sobre qualquer conveniência de interface:

- **RN-01 — Isolamento Estrito L/R**: O canal **Esquerdo (L)** destina-se exclusivamente ao **Click / Guia** e o canal **Direito (R)** destina-se exclusivamente ao **VS mono**. O player **nunca** deve somar L+R para mono, aplicar pan cruzado ou enviar áudio do canal L para a saída R (e vice-versa).
- **RN-02 — Regra de Fila e Disparo Seguro**:
  - **Se nenhuma música estiver tocando (player parado)**: ao clicar/adicionar uma música para execução, o player inicia a reprodução imediatamente (disparo ágil no palco). *(Exceção de segurança: abrir um arquivo de setlist `.json` salvo apenas carrega o repertório em estado parado.)*
  - **Se já houver uma música tocando**: clicar para adicionar ou selecionar outra música **NUNCA** deve interromper, pausar ou causar glitch na música em execução — ela entra automaticamente na **fila como próxima** (*Up Next*).
- **RN-03 — Transições 100% Sem Estalos (Click-Free)**: Toda mudança de estado de áudio (`Play`, `Pause`, `Stop`, `Mute L`, `Mute R`, `Panic Stop`) deve aplicar rampa suave de ganho (meio-cosseno de `5–20 ms` para ações normais e `300–500 ms` para `Panic Stop`), evitando qualquer descontinuidade abrupta no PA.
- **RN-04 — Disparo Instantâneo (Pré-Carregamento)**: A música armada / próxima da fila deve ter seu cabeçalho validado e os primeiros `1–2 s` pré-decodificados em RAM antes do disparo, garantindo início imediato no próximo callback de áudio.
- **RN-05 — Comportamento Explícito no Fim da Faixa**: O comportamento ao término de cada música deve ser sempre visível e previsível (`Stop at End` ou `Segue / Auto-Próxima`). O padrão de fábrica deve ser **`Stop at End`** para máxima segurança.
- **RN-06 — Proteção Contra Acionamento Acidental**: O comando de disparo (`Play` / `Próxima`) deve possuir debounce (`>= 300 ms`) para evitar disparos duplos acidentais em touchscreen ou teclado.

---

## 2. Requisitos Funcionais (RF)

### 2.1 Gestão de Mídia e Setlist

| ID | Requisito | Prioridade | Critério de Aceite |
| :--- | :--- | :---: | :--- |
| **RF-01** | **Importar arquivos de VS estéreo (L/R)** via seletor de arquivos ou arrastar e soltar (*drag & drop*), suportando **`WMA`, `MP3`, `M4A`, `WAV` e `FLAC`** nativamente no Windows (`symphonia` + Windows Media Foundation para `.wma`). | **Must** | Arquivo importado em qualquer um dos formatos acima (inclusive `.wma` e `.mp3`) carrega sem conversão manual prévia e exibe nome, duração, taxa de amostragem (`Hz`), canais e codec; arquivos mono (1 canal) exibem alerta claro de que não são split L/R. |
| **RF-02** | **Criar, editar, salvar e abrir setlists** em arquivo local estruturado (`.json`), preservando ordem das músicas, modo de fim de faixa e ganho individual por música. | **Must** | Fechar e reabrir o app restaurando um `.json` carrega exatamente a mesma lista e configurações; arquivos ausentes no disco são sinalizados em vermelho sem travar o app. |
| **RF-03** | **Reordenar e remover músicas do setlist** (botões Subir/Descer ou arrastar), inclusive enquanto outra música está tocando. | **Must** | Reordenar ou remover faixas fora de execução não gera xruns nem altera a faixa atualmente em reprodução. |
| **RF-04** | **Validação pré-show de metadados das faixas**: sinalizar visualmente faixas com taxa diferente da placa (ex.: `44.1 kHz` em saída `48 kHz`) ou formato lossy (`WMA`/`MP3`/`M4A`, que podem ter *Joint Stereo* com leve vazamento L/R se codificados em bitrate baixo). | **Should** | Selo/ícone discreto indica `OK (48k WAV)` ou aviso `Lossy (WMA/MP3)` / `Resample` na linha da música, sem impedir a reprodução. |
| **RF-05** | **Ajuste de ganho trim por música** (em dB, ex.: `-12 dB` a `+6 dB`) aplicado ao canal R (VS) para compensar diferenças de volume entre faixas do setlist. | **Should** | Trim salvo no setlist `.json` e aplicado sem alterar o volume do Click (L). |

### 2.2 Transporte, Fila e Execução em Show

| ID | Requisito | Prioridade | Critério de Aceite |
| :--- | :--- | :---: | :--- |
| **RF-06** | **Regra de fila e disparo seguro (RN-02)**: se não houver nenhuma música tocando, clicar/adicionar a música inicia a reprodução imediatamente; se já houver música tocando, a música entra na fila como próxima sem interromper a faixa atual. | **Must** | Com Música A tocando, clicar/adicionar Música B mantém Música A tocando normalmente e marca Música B como `PRÓXIMA` na fila. Sem nenhuma música tocando, clicar/adicionar Música B inicia a reprodução imediatamente com rampa suave (*click-free*). |
| **RF-07** | **Controles de transporte de palco**: `PLAY`, `STOP` (com retorno ao início da faixa armada), `PRÓXIMA` e `ANTERIOR`, além de barra de progresso com tempo decorrido e **tempo restante** em fonte grande. | **Must** | `PLAY` inicia a música armada em `< 15 ms`; tempo restante muda para cor de alerta nos últimos `15 s` da música. |
| **RF-08** | **Modo de fim de faixa (`Stop at End` vs `Segue / Auto-Próxima`)**: alternável globalmente e/ou por música no setlist. | **Must** | Em `Stop at End`, ao fim da faixa o player para limpo e arma automaticamente a próxima música da fila. Em `Segue`, inicia a próxima música da fila sem pausa manual. |
| **RF-09** | **Panic Stop (Fade-out de emergência)**: botão dedicado destacado que realiza fade-out suave (`300–500 ms`) e encerra a reprodução imediatamente com segurança. | **Must** | Acionar Panic Stop durante pico musical reduz o sinal a zero sem estalo audível e deixa o transporte em estado `PARADO`. |
| **RF-10** | **Pré-carregamento automático da próxima música** (*Up Next*) em background assim que a música atual começa a tocar ou a fila muda. | **Must** | Trocar para a próxima música não gera atraso perceptível de leitura de disco nem xrun no callback. |

### 2.3 Roteamento L/R, Mixagem e Soundcheck

| ID | Requisito | Prioridade | Critério de Aceite |
| :--- | :--- | :---: | :--- |
| **RF-11** | **Controles independentes de Volume e Mute para L (Click) e R (VS)** com suavização (*gain smoothing*) livre de ruído de zíper. | **Must** | Ajustar volume ou mutar L não afeta R, e vice-versa; movimentação rápida dos faders não produz cliques/zipper noise. |
| **RF-12** | **Medidores VU / Peak em tempo real separados para L (Click) e R (VS)** com indicador de *clipping* (pico `>= -0.5 dBFS`). | **Must** | Medidores atualizam suavemente (~60 FPS) via atomics/ring-buffer sem bloquear o callback de áudio, mostrando atividade independente em L e R. |
| **RF-13** | **Botões de Soundcheck "Testar L (Click)" e "Testar R (VS)"**: disparam um sinal de teste curto e controlado (ex.: pulso/tom de `1 kHz` a `-12 dBFS` por `1 s` ou toggle) isoladamente no canal escolhido. | **Must** | Só funcionam quando o transporte principal está parado (para não vazar durante música tocando); confirmam fisicamente o cabeamento L→Fone e R→Mesa no soundcheck. |
| **RF-14** | **Seleção de dispositivo de saída e modo de áudio (`WASAPI Exclusive` / `WASAPI Shared`)** diretamente na interface, exibindo taxa de amostragem e tamanho do buffer ativos. | **Must** | Permite escolher a interface de áudio correta, alternar entre WASAPI Exclusive (padrão recomendado) e Shared, e recuperar-se com aviso claro se o dispositivo falhar ou for desconectado. |

### 2.4 Controles de Entrada e Interface de Palco

| ID | Requisito | Prioridade | Critério de Aceite |
| :--- | :--- | :---: | :--- |
| **RF-15** | **Atalhos dedicados de teclado** (com opção de trava para evitar toques acidentais em busca/edição): `Espaço` = Play/Stop, `→`/`↓` = Armar Próxima, `←`/`↑` = Armar Anterior, `Esc` ou `F12` = Panic Stop, `M` = Mute Click (L), `Shift+M` = Mute VS (R). | **Must** | Atalhos respondem de forma consistente com debounce anti-duplo disparo; não disparam enquanto o usuário estiver digitando o nome de um setlist. |
| **RF-16** | **Interface otimizada para Touchscreen e palco**: tema escuro de alto contraste, tipografia grande para música atual (*NOW PLAYING*) e próxima (*UP NEXT*), e botões de ação com área mínima de toque `>= 52x52 px`. | **Must** | Todas as ações essenciais de show (Play, Stop, Panic, Próxima, Mute L/R, selecionar próxima da fila) são operáveis confortavelmente com o dedo em tela touch sem precisar de precisão de mouse. |

### 2.5 Segurança, Telemetria e Resiliência

| ID | Requisito | Prioridade | Critério de Aceite |
| :--- | :--- | :---: | :--- |
| **RF-17** | **Indicador de saúde do motor de áudio em tempo real**: exibir status `OK` / `XRUN` (contador de underruns), carga de CPU do callback (`%`) e modo ativo (`WASAPI Exclusive` / `Shared`). | **Must** | Qualquer underrun ocorrido acende alerta visual discreto com contador resetável para diagnóstico no ensaio. |
| **RF-18** | **Limiter de segurança no canal R (VS)** em `-1.0 dBFS` para impedir distorção digital/clipping na mesa de som caso uma faixa com trim positivo ultrapasse `0 dBFS`. | **Should** | Sinais com ganho excessivo em R são limitados abaixo de `-1.0 dBFS` sem distorcer o canal L (Click). |

---

## 3. Requisitos Não Funcionais (RNF)

| ID | Categoria | Requisito | Métrica / Critério Verificável |
| :--- | :--- | :--- | :--- |
| **RNF-01** | **Tempo Real (Hard RT)** | Callback de áudio 100% determinístico em Rust (`cpal` + `rtrb`). | Zero alocações de heap, zero `Mutex`/`RwLock` e zero I/O de disco dentro do callback de saída. |
| **RNF-02** | **Estabilidade / Confiabilidade** | Ausência de falhas em execução prolongada de show. | `0` xruns (underruns) durante 30 min contínuos de reprodução em build `--release` com buffer de `256` samples @ `48 kHz` (`5.33 ms`). |
| **RNF-03** | **Desempenho & Latência** | Resposta imediata de disparo e baixo uso de CPU. | Tempo entre clique/tecla `PLAY` e saída de áudio `< 15 ms`; uso de CPU do callback `< 30%` do período do buffer. |
| **RNF-04** | **Qualidade de Áudio e Decodificação** | Decodificação nativa multi-formato e precisão interna `f32`. | Decodificar `WAV`/`FLAC`/`MP3`/`M4A` via `symphonia` e **`WMA`** nativamente via **Windows Media Foundation** (`MFSourceReader`) na thread de background (nunca no callback RT), convertendo para `f32` na taxa nativa da saída (`48000 Hz` via `rubato` ou resampler nativo) para disparo instantâneo sem travamentos. |
| **RNF-05** | **Isolamento L/R** | Separação total dos canais de saída. | Crosstalk digital de software rigorosamente `0.0` (`-∞ dBFS`) entre canal L e canal R. |
| **RNF-06** | **Usabilidade em Palco** | Legibilidade e ergonomia para Touchscreen. | Modo escuro de alto contraste (WCAG AA+), botões primários `>= 52 px`, atualização de UI suave a `60 FPS` sem interferir no áudio. |
| **RNF-07** | **Prevenção de Interrupções do SO** | Impedir economia de energia durante o show. | Invocar `SetThreadExecutionState` (Windows) enquanto a janela/show estiver ativo para bloquear desligamento de tela e suspensão do PC. |
| **RNF-08** | **Persistência Segura** | Evitar corrupção de setlists ao salvar. | Escrita atômica de `.json` (escreve arquivo temporário e renomeia) + restauração da última sessão/configuração de dispositivo ao abrir. |
| **RNF-09** | **Portabilidade / Distribuição** | Instalação simples no PC de palco. | Executável único nativo Windows x64 (`liveaudio.exe`, `< 20 MB`), sem necessidade de runtime Python, JVM, Node.js ou conexão com internet. |
| **RNF-10** | **Manutenibilidade** | Arquitetura modular separando Engine de Áudio e UI. | Módulos desacoplados (`engine`, `decoder`, `setlist`, `ui`) permitindo adicionar MIDI/multitrack na v1.1 sem reescrever o motor real-time. |

---

## 4. Evoluções Futuras (Fora da v1.0 — Backlog)

| ID | Funcionalidade Futura | Versão Alvo |
| :--- | :--- | :---: |
| **FUT-01** | Mapeamento de pedal / controlador **MIDI USB** (`midir`) para Play, Stop, Próxima e Panic | `v1.1` |
| **FUT-02** | Suporte a **2 arquivos separados por música** (`click.wav` → L, `vs.wav` → R) | `v1.1` |
| **FUT-03** | **Marcadores de seção, loop e jump ao vivo** quantizado por compasso | `v1.2` |
| **FUT-04** | **Metrônomo interno por BPM** + suporte a **4+ canais via ASIO** (multitrack) | `v2.0` |
| **FUT-05** | Controle remoto via tablet/celular na rede local (**OSC / HTTP local**) | `v2.0` |

---

## 5. Checklist de Testes de Aceite (Homologação Pré-Show)

Antes de levar a v1.0 para um show real, todos os testes abaixo devem passar:

1. **Teste de Isolamento L/R**: Ligar fone no canal L e monitor/mesa no canal R; disparar **Testar L** (somente fone toca) e **Testar R** (somente PA toca); reproduzir faixa L/R real e mutar L e R alternadamente confirmando silêncio absoluto no canal mutado.
2. **Teste da Regra de Fila (RN-02)**: Com o player parado, clicar/adicionar a Música 1 e confirmar que inicia a reprodução imediatamente com rampa suave. Com a Música 1 tocando, clicar para adicionar a Música 2 e a Música 3; validar que a Música 1 não sofre corte/estalo e que a Música 2 aparece imediatamente como `PRÓXIMA` na fila.
3. **Teste de Fim de Faixa**: Validar que em `Stop at End` o player encerra limpo e arma a próxima faixa sem tocar; validar que em `Segue` a próxima faixa inicia automaticamente sem gap perceptível.
4. **Teste de Panic Stop**: Acionar `Panic Stop` (botão touch e tecla `Esc`/`F12`) no trecho mais alto da música e confirmar fade-out suave sem estalo no PA.
5. **Soak Test de Estabilidade**: Executar 30 minutos contínuos em build `--release` com `WASAPI Exclusive` (`256` samples @ `48 kHz`) confirmando `xruns = 0` e carga de CPU do callback `< 30%`.
