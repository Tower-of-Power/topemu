---
system: md
component: "Tec Toy keyboard"
question: "What does the original accessory put on the wire, and which clients accept it?"
impact: medium
impact_note: "Brazilian text input"
filed_from: "MD keyboard survey on 2026-12-11"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0593 — Tec Toy Mega Net keyboard wire protocol and compatibility

- **Question** — Which port, pins, ID, handshake, key codes and response timing
  does the original Teclado Mega Net use? Which model, PCB or cable variants
  exist, and when did retail sale begin? Does the same hardware work in Mega
  Net 2? The owner's software-specific question remains [U-0553].
- **Why it matters** — The physical device was advertised for the Brazilian
  Mega Net. Its protocol would also make the original accessory mode in Neto
  MD-DOS testable.
- **What the references say** — [Period keyboard report](https://fr.scribd.com/document/817477447/sgp-26),
  [Folha's April announcement](https://www1.folha.uol.com.br/fsp/1996/4/10/informatica/16.html)
  and [retrospective](https://comunidademegadrive.wordpress.com/2011/04/30/o-mega-drive-tambem-se-conecta-com-a-internet/)
  corroborate the Brazilian product (multi-source). [Datassette](https://datassette.org/pt-br/manuais/sega/mega-drive/hardware/br-brasil)
  lists a leaflet and PCB. Their item pages did not yield scans in this survey.
  [VGDB](https://www.vgdb.com.br/mega-drive/jogos/teclado-para-mega-net/)
  lists model 120020, barcode 7891196120022 and a May 1996 release
  (single-source catalog). It associates the unit with Mega Net 2.
  [Neto MD-DOS](https://www.neto-games.com.br/neto_md_dos/neto_md_dos.php)
  distinguishes the original device from his software-specific active AT
  adapter (firsthand, single-source). [The published Mega Net 2 keyboard
  summary](https://ktjdragon.com/nb/misc/atari_tectoy_keyboard) derives from
  Catapult's XBAND client research. Similarity to the original accessory
  is inferred.
- **How it could be settled** — Read the leaflet and trace the PCB to the
  connector. Capture idle, detection, key make/break (including accented
  layout keys), reset and LEDs on a classic MD. Name the board revision and
  compare XBAND, Brazilian Mega Net 2 and Neto's native input mode. Use the
  archived project notes whole-image result in [U-0553](U-0553-meganet-keyboard-identification.md) to identify the screened-out
  revision before looking for a distinct client that supports physical input.
- **Current implementation choice** — Mega Mouse and pad support the known
  on-screen path. No Tec Toy keyboard attachment or hack.

See the keyboard survey.
