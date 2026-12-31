---
system: nes
component: "T9552, 93C66 Microwire, RacerMate, IR sensor and MMC3 variant wiring"
question: "Which reset edges, serial write delays, protection defaults and bank aliases do these seven boards use?"
impact: medium
impact_note: "Affects startup banking, serial save timing, IRQ reset and open-bus reads"
filed_from: "[Board compatibility](../compatibility/nes.md) (issue #2131)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3913 — T9552, 93C66 Microwire, RacerMate, IR sensor and MMC3 variant wiring

## Question and impact

How do these unlicensed boards behave on console reset, serial EEPROM write
cycles, unpopulated registers, and out-of-range outer banks? A wrong busy
interval or reset state can break save routines or early boot code. The
numbered references below match each linked module header.

## Evidence and current model

- [T9552 4.5](../../crates/top-cart/src/nes/tier2/t9552.rs) [2] documents
  `$5000` power-on as `0` and `$5000 = 2` as ROM order, but does not confirm
  whether console reset clears `$5000`, whether `$5000` aliases interact with
  PRG-RAM, or whether CHR-RAM boards exist. Clear only MMC3 IRQ state on
  M2-only reset and retain the `$5000` latch; fixed banks `$3E` and `$3F` stay
  invariant across all four PRG patterns. Mapper 249 is the same board with
  the ROM file in pattern-0 order. The documents do not say which file address
  bit is absent in an image with less than 256 KiB PRG-ROM or CHR-ROM, so the
  loader accepts only 256 or 512 KiB PRG-ROM with 256 KiB CHR-ROM.
- [PEC-9588 / cy2000-3 (164) and YC-03-09 (558)](../../crates/top-cart/src/nes/tier2/microwire_93c66.rs)
  [2, 3, 5] document 93C66 `ORG = GND` commands and `$5500` readback polarity
  but not the exact M2 write-busy polling delay or `$5500` behaviour without an
  EEPROM. On 558, the wiki ASCII bit diagram (`.... .AB.`) conflicts with its
  prose (`$5300.0` swap, `$5300.2` PRG A15/A16, `$07` dump register); follow
  the prose and shared 162/163 ASIC bit layout. Complete `WRITE`, `ERASE`,
  `WRAL` and `ERAL` immediately on the 8th data clock so `DO = 1` (ready),
  ignore the unpopulated second EEPROM CS bit on 164, return open bus on
  `$5500` when no 93C66 is populated on 558, and clear banking registers on
  reset while retaining EEPROM contents and `EWEN`. Apply 1 bpp substitution
  on 164 to both PPU reads and writes as on PEC-586.
- [RacerMate Challenge II (168)](../../crates/top-cart/src/nes/tier2/racermate.rs)
  [2] reports five reworked production boards using `D2` rather than the
  original `A7` trace for IRQ disable and RAM unlock, and documents the
  exercise-bike peripheral separately. Model `D2` as the control bit, return the
  low PPU address byte on protected battery CHR-RAM reads (gating the entire
  battery-backed region, including U1 under the J1+J4 64 KiB battery jumper),
  keep RAM protection across console reset, and restart the M2 IRQ counter
  enabled at zero. The exercise-bike expansion device (`0x2C`) remains
  unimplemented.
- [Waixing 178.1](../../crates/top-cart/src/nes/tier2/waixing.rs) documents
  the `$5000-$5FFF` IR sensor read bit and `$6000-$7FFF` bit-7 IRQ enable
  (set at power-on) without a live IR peripheral or reset rule. Return bit 0
  low (idle) with other bits open bus and preserve the enable latch across
  console reset.
- [Waixing 178.2](../../crates/top-cart/src/nes/tier2/waixing.rs) adds an LPC
  speech chip at `$5000-$5FFF`. The documents give the ready bit and the
  TMS5220C data format, but not the clock, the analogue mix or the time that
  the chip needs for each nibble. Keep the chip silent and always ready. The
  game runs without its voice.
- [Gouder 208.0/1 and Sachen SA-9602B (513)](../../crates/top-cart/src/nes/tier2/mmc3_extra.rs)
  [2, 3] do not specify cold protection-RAM bytes on 208.0, cold `R6` on
  208.1, or PPU-muxed outer PRG switching on 513 when `R0..R5` hold distinct
  bits `7..6`. Zero-initialize protection RAM and MMC3 banks, retain latches
  across reset (clearing IRQ only), latch 513's outer bank on any `R0..R5`
  write, and alias outer bank `3` to block `2` on 1536 KiB ROMs.

## How to settle it

Measure `$5000` on a T9552 cartridge across console reset. Capture 93C66 `DO`
busy duration and unpopulated `$5500` reads on cy2000-3 and YC-03-09 boards.
Verify RacerMate `$F080`/`$F000` behaviour on reworked vs original PCBs across
warm reset and protected CHR-RAM reads. Probe the 178.1 IR receiver idle level
and IRQ pulse polarity. Record the 178.2 speech output and its ready bit during
a phrase. Read cold `$5800-$5803` on Gouder 208.0 and test
mismatched `R0..R5` outer bits on SA-9602B.
