---
system: nes
component: "Unlicensed MMC3 variants"
question: "Which lines select RAM and banks on the Xiangfeng, Kasheng and Sachen boards, and what survives reset?"
impact: medium
impact_note: "Affects graphics, startup banks and the split work RAM on mapper 198"
filed_from: "[Board specifications](../../crates/top-cart/src/nes/tier2/mmc3_variants.rs) (issue #2131)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3909 — Unlicensed MMC3 board wiring and reset

## Questions and impact

Can a bank change move the pattern RAM pages? Do writes to aliased
addresses reach two chips? Which latches survive a mode change or reset?
An incorrect answer can change boot vectors, interrupt timing, text tiles
or the contents of a saved game.

## Evidence and current model

Numbers refer to the [module references](../../crates/top-cart/src/nes/tier2/mmc3_variants.rs).
Each board description is single-source. The database [8] gives populated
chips, with no register or timing information.

- The six board pages [2–7] describe MMC3-compatible registers. Their
  IRQ revision, power-on register contents and CPU reset effects are
  unverified. Use standard MMC3 counting [1] and uncontended writes.
  Initialize latches to zero except as below. Start with the header
  mirroring and clear only the IRQ unit on CPU reset.
- Xiangfeng [3] specifies the two PRG chips and separate RAM windows.
  Assume PRG bank bit 6 selects the small ROM and that its four bank
  address inputs ignore higher bits. For the unlisted $A001 behaviour
  and CHR addressing use the same always-accessible RAM and flat pattern
  memory as the related reissue [9]. The 4 KiB at $5000 is volatile.
- A9461 [4] gives the outer bank at power-up as 3. It does not describe
  how extended and normal registers interact on a mode change. Keep
  separate bank sets and a persistent CHR latch, with extended PRG banks
  initially 0, 0, 14 and 15. Only $8002 changes mode. Apply the outer
  register mask below $8000 and leave $8000–$FFFF to the mapper chip.
- Sachen [5, 7] calls the $C100 mask probable. Apply it throughout
  $4000–$7FFF where the console selects the cartridge. On 512 this lets a
  decoded write reach both the latch and work RAM. Keep the low three
  MMC3 pattern address outputs connected in RAM mode and use the 8 KiB
  population in [8]. On SHERO choose the low jumper position, with D6–0
  open. On 512 use mode 2 for mode 3 as suggested in [7], with RAM at
  $6000 always readable and writable, including after writes to $A001.

## How to settle it

Record the chip selects and address pins on cold start and CPU reset.
Compare zero-latch IRQ behaviour after a qualified A12 rise with and
without a reload request. Write one-hot values to R6 and R7 on Xiangfeng,
then vary $A001 while reading and writing both RAM windows. Alternate the
A9461 modes between the CHR latch and data writes and read all windows.
Sweep the Sachen $4100 aliases, check work RAM under the same addresses,
and vary the bank registers while reading distinct bytes from each RAM
page. Probe both jumper positions with opposite bus precharge values.
