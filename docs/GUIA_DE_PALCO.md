# Guia Rápido de Palco & Soundcheck — LiveAudio v1.0

Manual prático para preparar o notebook Windows, conferir o isolamento **L (Click) / R (VS)** na passagem de som e operar o show com máxima segurança.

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
5. **Associar arquivos (Opcional)**: clique com o botão direito em um `.mp3`/`.wma`/`.wav` → *Abrir com → Escolher outro aplicativo → `liveaudio.exe`*. Como o LiveAudio é **Singleton**, clicar em arquivos no Explorer adiciona/dispara direto na mesma janela!

---

## 2. Cabeamento Físico Recomendado (L = Click | R = VS)

- **Saída P2 estéreo do PC ou Interface USB (Out 1–2)**:
  - Use um **cabo Y estéreo (P2 TRS → 2x P10 TS mono)** ou cabos individuais da interface.
  - **Canal L (Ponta / Branco ou Azul)** → **Direct Box / Mesa de Fone (IEM)** do baterista/banda (**Click + Guia**).
  - **Canal R (Anel / Vermelho)** → **Direct Box (com Ground Lift)** → **Mesa de Som / PA (FOH)** (**VS Mono**).
- *Dica*: sempre use Direct Box (passiva ou ativa com *Ground Lift*) na saída para a mesa de som para eliminar ruído de terra (`60 Hz` hum) e proteger a saída do notebook contra *phantom power* (+48V).

---

## 3. Checklist de Soundcheck (2 Minutos Antes do Show)

1. Abra o `liveaudio.exe` e selecione a placa de saída em **WASAPI Exclusive** → clique em **Aplicar**.
2. Confirme no topo esquerdo: **`48000 Hz`** e **`XRUN: 0`**.
3. Clique em **`TESTAR L (CLICK)`**:
   - Confirme que o tom de `1 kHz` toca **somente nos fones (IEM)** e **zero som no PA**.
4. Pare o Teste L e clique em **`TESTAR R (VS)`**:
   - Confirme que o tom toca **somente no PA / mesa de som** e ajuste o ganho de entrada da mesa para deixar margem limpa (*headroom*).
5. Carregue seu setlist salvo (**Abrir Setlist `.json`**) ou adicione as faixas da noite.
6. Dê play em 1 música real com o **Mute L** e depois **Mute R** para confirmar isolamento total; se alguma faixa `.mp3`/`.wma` mostrar o aviso `Lossy`, confira no PA se não há leve vazamento de *Joint Stereo* no arquivo original.
7. Clique em **`Ocultar Saída`** e ative **`Travar Palco`** (*Stage Lock*) antes de iniciar o show!

---

## 4. Atalhos de Teclado no Palco

| Tecla | Ação |
| :--- | :--- |
| **`Espaço`** | **PLAY / STOP** (com rampa suave *click-free* e proteção anti-duplo toque) |
| **`Esc`** ou **`F12`** | **PANIC STOP** (fade-out suave de emergência `350 ms` sem estalo no PA) |
| **`H`** ou **`P`** | **ESPERAR / ▶ RETOMAR** (segura o disparo automático ao fim da música atual para o cantor falar; aperte de novo para retomar a fila) |
| **`→`** ou **`↓`** | Avançar / armar **Próxima** música |
| **`←`** ou **`↑`** | Voltar / armar música **Anterior** |
| **`M`** | **Mute / Unmute Canal L** (Click / Guia) |
| **`Shift + M`** | **Mute / Unmute Canal R** (VS Mono / PA) |
| **`Ctrl + F`** | **Buscar música** na lista do setlist (ignora acentos; `Esc` limpa/sai da busca) |

---

## 5. Preparação Opcional de Stems (Padronização 48 kHz WAV)

Embora o LiveAudio decodifique **`.wma`, `.mp3`, `.m4a`, `.wav` e `.flac`** nativamente, para máxima qualidade e zero *Joint Stereo* em shows importantes, você pode padronizar seus arquivos usando o `FFmpeg` instalado:

```powershell
# Converter MP3/WMA para WAV 48 kHz 24-bit lossless
ffmpeg -y -i musica_original.wma -vn -af "aresample=resampler=soxr:osr=48000:precision=28" -c:a pcm_s24le musica_48k.wav
```
