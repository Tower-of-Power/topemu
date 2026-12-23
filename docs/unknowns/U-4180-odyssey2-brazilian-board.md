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
- **What the references say** — [Odyssey² in Brazil](https://odyssey2.info/faq/brazil/) and [Bojogá](https://bojoga.com.br/acervo/consoles/geracao-2/odyssey-philips/) describe the launch, the library and the case (`corroborated`), and a collector page calls the hardware nearly identical to the North American machine with hardwired joysticks (`single-source`). No document read gives the crystal, the marking of the video chip, the encoder circuit or a firmware comparison. Brazil's colour system is PAL-M, 525 lines at 60 Hz, which makes an 8244 likely (`inferred`).
- **How it could be settled** — Photographs of a Brazilian main board (crystal and chip markings), a Philips do Brasil service manual, or a firmware dump of a Brazilian unit compared by hash.
- **Current implementation choice** — `top-odyssey2` has a separate `OdysseyBrazil` model with a `PalM` video standard that uses the NTSC clock grid and the standard firmware.
