# Licenciamento Dual — LiveAudio (GPLv3 + Licença Comercial)

**Copyright (c) 2026 Diogo Tavares (`tavareko@gmail.com`)**

O **LiveAudio** é distribuído sob um modelo de **Licenciamento Dual (Dual Licensing)**, semelhante ao adotado por projetos de áudio como JUCE e FFTW. Você pode escolher **uma** das duas opções abaixo conforme o seu caso de uso:

---

## Opção 1: Licença Open Source — GNU GPLv3 (Gratuita)

Você pode usar, estudar, modificar e redistribuir o **LiveAudio** gratuitamente sob os termos da **GNU General Public License v3.0** ([LICENSE](./LICENSE)), desde que cumpra integralmente todas as condições da GPLv3, incluindo:

- Manter todos os avisos originais de copyright e licença.
- Caso distribua o software (original ou modificado) ou incorpore partes do código em outro software, disponibilizar o **código-fonte completo** da obra derivada sob a **mesma licença GPLv3**.

---

## Opção 2: Licença Comercial (Código Fechado / Proprietário)

Se você ou sua empresa deseja:

- Incorporar o **LiveAudio** (ou módulos de sua engine/DSP) em um produto ou aplicativo de **código fechado / proprietário**;
- Redistribuir versões customizadas ou *white-label* sem a obrigação de abrir o código-fonte sob GPLv3;
- Contratar suporte dedicado, customizações (ex.: ASIO, MIDI, multitrack) ou licenciamento corporativo;

é necessário adquirir uma **Licença Comercial** diretamente com o detentor dos direitos autorais.

### Contato para Licenciamento Comercial
- **Autor / Detentor do Copyright**: Diogo Tavares
- **E-mail**: `tavareko@gmail.com`

---

## Aviso sobre Dependências de Terceiros

O LiveAudio utiliza crates Rust de código aberto com licenças permissivas/compatíveis (`MIT`, `Apache-2.0` e `MPL-2.0` no `symphonia`), além de APIs nativas do sistema operacional Windows (`WASAPI` e `Windows Media Foundation`). Em distribuições comerciais, os avisos de copyright das bibliotecas de terceiros permanecem aplicáveis conforme suas respectivas licenças.
