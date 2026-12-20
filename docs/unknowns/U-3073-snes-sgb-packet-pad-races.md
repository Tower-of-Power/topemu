<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3073 — Concurrent packet receipt and reserved pad mode

- **System** — Super NES / Super Famicom Super Game Boy and Super Game Boy 2.
- **Impact** — medium — packet overrun cases and unofficial multiplayer requests.
- **Source keys and contract** — [X9-SNES-SGB](../../crates/top-core/src/snes/chips/sgb.rs), quirk 5, references 1–6 and 10.

## Question

Can the S-CPU see partly overwritten packet bytes while ready from a previous packet remains set? Which latch result wins when acknowledgement and a new stop pulse are close together? What happens on physical ICD2 when $6003 D5..4 is 2?

## Evidence and settlement

Mesen2 and ares expose a single receive store and clear ready on byte-zero reads. bsnes v115 consumes a software queue on status reads. Pan Docs lists command values 0, 1 and 3 for one, two and four pads. Mesen2 models field 2 as four pads at the register level. Sweep the timing of SNES read strobes relative to known alternating packet bytes and stop pulses, and independently drive each pad mode from an S-CPU fixture while logging GB JOYP IDs.

## Current implementation choice

Use the #951 single-latch receiver, SNES access before a tied GB edge and the four-pad baseline for direct register mode 2. Retail BIOS command handling runs as firmware.
