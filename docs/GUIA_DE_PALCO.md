# Guia Rápido de Palco & Soundcheck — LiveAudio v1.5.0

Manual prático para preparar o notebook Windows, conferir o isolamento **L (Click) / R (VS)** na passagem de som e operar o show 100% pelo teclado ou touchscreen com máxima segurança.

---

## 1. Preparação do Notebook Windows (Antes do Show)

1. **Plano de Energia**: configure o Windows para **Alto Desempenho** (*High Performance*) e ligue o notebook na tomada (com bateria carregada como nobreak natural).
2. **Desativar Suspensão Seletiva de USB**: em *Opções de Energia → Configurações avançadas → Configurações USB → Configuração de suspensão seletiva USB → Desabilitado* (evita queda de interfaces USB).
3. **Desativar Aprimoramentos de Áudio do Windows** (crítico caso precise usar WASAPI Shared):
   - *Configurações → Sistema → Som → Propriedades da sua placa de saída*:
     - **Aprimoramentos de áudio**: **Desativado**
     - **Áudio espacial**: **Desativado**
   - Sempre dê preferência ao modo **WASAPI Exclusive** dentro do LiveAudio (ele ignora o mixer e os efeitos do Windows automaticamente).
4. **Modo Avião / Não Perturbe**: desative notificações do Windows e atualizações automáticas antes de subir no palco.
5. **Associar arquivos (Opcional)**: clique com o botão direito em um `.mp3`/`.wma`/`.wav` → *Abrir com → Escolher outro aplicativo → `liveaudio.exe`*. Como o LiveAudio opera em **Instância Única (Singleton)**, clicar em arquivos no Explorer adiciona/dispara direto na mesma janela!

---

## 2. Cabeamento Físico Recomendado (L = Click | R = VS)

- **Saída P2 estéreo do PC ou Interface USB (Out 1–2)**:
  - Use um **cabo Y estéreo (P2 TRS → 2x P10 TS mono)** ou cabos individuais da interface.
  - **Canal L (Ponta / Branco ou Azul)** → **Direct Box / Mesa de Fone (IEM)** do baterista/banda (**Click + Guia + Voz de Pré-roll**).
  - **Canal R (Anel / Vermelho)** → **Direct Box (com Ground Lift)** → **Mesa de Som / PA (FOH)** (**VS Mono**).
- *Dica*: sempre use Direct Box (passiva ou ativa com *Ground Lift*) na saída para a mesa de som para eliminar ruído de terra (`60 Hz` hum) e proteger a saída do notebook contra *phantom power* (+48V).

---

## 3. Checklist de Soundcheck (2 Minutos Antes do Show)

1. Abra o `liveaudio.exe` e selecione a placa de saída em **WASAPI Exclusive** → clique em **Aplicar**.
   - *(Opcional)* Clique em **`⚙ Configurações`** no topo esquerdo para ajustar o **Tema** (*Seguir Sistema*, *Escuro* para palco noturno ou *Claro* para shows de dia/ambientes bem iluminados) e o **Idioma** (*Português-BR*, *English* ou *Español* — atualiza a interface e a prioridade de voz do anúncio no Click).
2. Confirme no topo esquerdo: **`48000 Hz`** e **`XRUN: 0`**.
3. Clique em **`TESTAR L (CLICK)`**:
   - Confirme que o tom de `1 kHz` toca **somente nos fones (IEM)** e **zero som no PA**.
4. Pare o Teste L e clique em **`TESTAR R (VS)`**:
   - Confirme que o tom toca **somente no PA / mesa de som** e ajuste o ganho de entrada da mesa para deixar margem limpa (*headroom*).
5. Carregue seu setlist salvo (**Abrir Setlist `.json`**) ou adicione as faixas da noite.
   - *Portabilidade (Pendrive / Rede)*: ao salvar o `.json` na mesma pasta (ou pasta-irmã/pai) das músicas, o LiveAudio grava **caminhos relativos** a partir do `.json` com fallback automático. Você pode copiar a pasta inteira do show para um pendrive ou compartilhamento de rede (`\\servidor\pasta`) e abrir em qualquer notebook sem refazer o setlist.
   - *Controle de Duração do Show*: no topo da Lista de Execução, acompanhe em tempo real **`Show` (tempo total estimado)**, **`Restam` (tempo restante a partir da faixa atual)** e **`Termina ~HH:MM` (horário previsto de término)** — já considerando orientações L, silêncio final cortado e intervalos `Segue`, além da duração individual em cada card.
6. Configure suas opções de automação na coluna direita conforme o formato do show:
   - **Padrão ao fim**: `Pausar (Stop at End)` ou `Auto-Próxima (Segue)` + **`Intervalo`** (`0.0–30.0 s`) se quiser um respiro automático entre faixas emendadas.
   - **`Pular silêncio final (VS)`**: ativo para eliminar sobras longas de silêncio ou click-only no fim dos arquivos (com margem segura de `400 ms` no canal R).
   - **`Anunciar nome no Click (1,5x)`**: dê Play em uma faixa de teste e confirme que a voz falando o título toca **exclusivamente nos fones (L)** com **silêncio absoluto no PA (R)**.
   - **`Orientação L` (Avisos falados entre músicas)**: clique em **`Orientação L`** na barra da Lista de Execução para inserir avisos de palco entre faixas (ex.: *"Trocar violão para Ré, entrar direto no quatro"*), escolhendo velocidade (`1.0x`, `1.25x` ou `1.5x`) e ganho individual (`Guia L`). As orientações saem **100% no canal L (Fone)** com **silêncio absoluto no PA (R)**, pausam automaticamente ao fim (`Stop at End`, alternável para `Segue` respeitando o `Intervalo` configurado) e são salvas dentro do `.json` da setlist.
   - **`Tom VS (R)` (`-6` a `+6 st`)**: se o cantor precisar baixar ou subir o tom de alguma música, ajuste na linha da faixa (salvo no `.json`) ou no controle rápido `Tom VS (R)` **antes de dar Play** — apenas o Canal R (VS) é transposto, mantendo o Click (L) intacto e no mesmo BPM.
   - **`Exibir vídeo (MP4)`**: para playbacks `.mp4` com letra no monitor, mantenha a opção ativa (ou alterne individualmente em **`VID` / `SEM VID`** na linha da música). Dê Play em 1 `.mp4` no soundcheck, posicione/redimensione a janela sobreposta (ou aperte **`F11`** para tela cheia / arraste para um 2º monitor) — o LiveAudio lembra a posição automaticamente. Fechar no **`X`** oculta só o vídeo sem jamais cortar o áudio no PA!
7. Dê play em 1 música real com o **Mute L** e depois **Mute R** para confirmar isolamento total; se alguma faixa `.mp3`/`.wma` mostrar o aviso `Lossy`, confira no PA se não há leve vazamento de *Joint Stereo* no arquivo original.
8. Clique em **`Ocultar Saída`** e ative **`Travar Palco`** (*Stage Lock*) antes de iniciar o show!

---

## 4. Atalhos de Teclado no Palco (100% Sem Mouse)

| Tecla | Ação |
| :--- | :--- |
| **`Espaço`** | **PLAY / STOP** (com rampa suave *click-free* e proteção anti-duplo toque; durante intervalo dispara a próxima imediatamente) |
| **`Esc`** ou **`F12`** | **PANIC STOP** (fade-out suave de emergência `350 ms` sem estalo no PA / cancela contagem de intervalo) |
| **`H`** ou **`P`** | **ESPERAR / ▶ RETOMAR** (segura o disparo automático ao fim da música atual ou cancela o intervalo para o cantor falar; aperte de novo para retomar a fila) |
| **`↑`** / **`↓`** | **Deslizar pela playlist** (move o cursor visual de destaque e rola o setlist sem interromper a música atual) |
| **`PageUp`** / **`PageDown`** | **Deslizar rápido** pela playlist (5 músicas por vez) |
| **`End`** | **Ir para a última música** da playlist (destaca e rola até o fim) |
| **`Home`** | **Voltar para a música em execução** no topo da lista *(2º toque vai para a 1ª faixa)* |
| **`Enter`** | **Acionar música destacada**: toca imediatamente (se parado) ou coloca como `PRÓXIMA` (se tocando — RN-02) |
| **`→`** / **`←`** | **Próxima / Anterior** no transporte (avança/volta e posiciona a ativa no topo da lista) |
| **`M`** | **Mute / Unmute Canal L** (Click / Guia / Voz) |
| **`Shift + M`** | **Mute / Unmute Canal R** (VS Mono / PA) |
| **`Ctrl + F`** | **Buscar música** no setlist (ignora acentos; `↑`/`↓`/`End` + `Enter` já seleciona/enfileira e limpa; `Esc` cancela e volta à ativa) |
| **`F11`** | **Tela cheia / janela** na janela de vídeo MP4 *(todos os atalhos de palco acima continuam funcionando mesmo com foco no vídeo)* |

---

## 5. Preparação Opcional de Stems (Padronização 48 kHz WAV)

Embora o LiveAudio decodifique **`.wma`, `.mp3`, `.m4a`, `.wav`, `.flac`, `.ogg` e `.mp4`** nativamente, para máxima qualidade e zero *Joint Stereo* em shows importantes, você pode padronizar seus arquivos usando o `FFmpeg`:

```powershell
# Converter MP3/WMA para WAV 48 kHz 24-bit lossless
ffmpeg -y -i musica_original.wma -vn -af "aresample=resampler=soxr:osr=48000:precision=28" -c:a pcm_s24le musica_48k.wav
```
