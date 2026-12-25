---
system: odyssey2
component: "Console board"
question: "Which crystal, video chip, colour encoder and firmware does the Brazilian Philips Odyssey (1983) use?"
impact: medium
impact_note: "the Brazilian model's clock rate, frame rate and firmware identity"
filed_from: "[board specification](../../crates/top-odyssey2/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4180 — Brazilian Philips Odyssey: board and firmware

- **Question** — Which crystal, video chip, colour encoder and firmware does the Brazilian Philips Odyssey (1983) use?
- **Why it matters** — The owner's reference console is the Brazilian one. If its crystal follows the PAL-M subcarrier (3.575611 MHz) instead of the NTSC one (3.579545 MHz), every clock is 0.11 % slower; if its firmware differs, the model needs its own dump.
- **What the references say** — [Odyssey² in Brazil](https://odyssey2.info/faq/brazil/) and [Bojogá](https://bojoga.com.br/acervo/consoles/geracao-2/odyssey-philips/) describe the launch, the library and the case (`corroborated`), and a collector page calls the hardware nearly identical to the North American machine with hardwired joysticks (`single-source`). No document read gives the crystal, the marking of the video chip, the encoder circuit or a firmware comparison. Brazil's colour system is PAL-M, 525 lines at 60 Hz, which makes an 8244 likely (`inferred`). [MAME's driver](https://github.com/mamedev/mame/blob/43299ee947b34307404b8c726a19cefd1357d1ad/src/mame/philips/odyssey2.cpp) (`:20`, `:908-916`) lists the Brazilian console among the models but gives it no machine or firmware hash of its own (only `o2bios.rom`, SHA-1 `b2e1955d957a475de2411770452eff4ea19f4cee`, for `odyssey2` and `videopac`).
- **How it could be settled** — Photographs of a Brazilian main board (crystal and chip markings), a Philips do Brasil service manual, or a firmware dump of a Brazilian unit compared by hash.
- **Current implementation choice** — North American clocks, video chip and firmware, under a model value of its own.
