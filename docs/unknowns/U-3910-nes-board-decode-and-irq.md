---
system: nes
component: "RAMBO-1, MMC3 and VRC4 board variants"
question: "Which latches and address lines remain active during bank changes and reset, and when do the clones assert IRQ?"
impact: medium
impact_note: "Affects PRG selection, interrupt timing, nametables and pattern RAM"
filed_from: "[Board specifications](../../crates/top-cart/src/nes/tier2/wired_boards.rs) (issue #2131)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3910 — Board address decoding and IRQ timing

## Questions and impact

Which CPU writes reach both the controller and the extra gates? Which
bank outputs drive CIRAM? On which M2 edge does the CPU see an interrupt?
These choices can change code fetches, tile updates and the scanline at
which the display splits.

## Evidence and current model

Numbers refer to the [module references](../../crates/top-cart/src/nes/tier2/wired_boards.rs).
The individual board descriptions are single-source. The database [10]
establishes chip populations. It gives no timing or reset evidence.

- Tengen 800037 [1] has RAMBO-1 banking. The wiki table leaves R7 at
  $A000 when the PRG mode changes. The existing RAMBO-1 contract [2]
  rotates RF, R6, R7 into the three windows. Use that contract for both
  boards, including the IRQ timing tracked in U-1149. Assume that A12
  still selects the upper pattern half for $3000–3EFF, as implied by
  the A13-independent wiring in [13].
- Cocoma Pack [3] and Jncota [5] do not identify the exact MMC3
  counter revision. Use standard enabled-zero IRQ behaviour [4].
  Retain the FS005 pad and register exchange assumptions in [6]
  (U-3480, U-3481). Assume the unconnected high RAM address lines on
  Jncota mirror the 8 KiB chip into every selected bank.
- On TF1201 [9] and 542 [11], follow the VRC4 register description [7]
  (lines 389, 435 and 438–439). Only chip $9000 selects mirroring.
  Assume $9001 does nothing, $9002 controls swap and the external
  select at $9003 has no load. The tier-1 model [14] instead pairs
  these ports by ignoring chip A0. The clone pages provide no direct
  traces of the two disputed ports.
- On 542 [11] assume the two overlay strobes also reach the ordinary
  VRC4 CHR latches [7]. Switching back exposes the last bank programmed
  for $0C00, including writes made while CIRAM was selected.
- FS306 [12] suggests an extra M2 of IRQ delay. Apply one cycle in
  both clock modes. Acknowledge and control writes cancel an outstanding
  delay. Use the external select output [7] to qualify the $9Cxx
  decodes in [12], so writes to other register groups cannot also
  change PRG bank 2 or the nametables. Ignore swap and WRAM control
  on this board with a third bank latch and fixed RAM.
- Use uncontended writes, zeroed latches, FS005 defaults [6] and the
  documented FS306 RAM selector [12]. Use the header's H/V setting
  for 516 and the fixed pads on 523. Reset clears IRQ state and retains
  all banking, mirroring and RAM latches. TF1201 acknowledge preserves
  enable [9], unlike the normal VRC4 sequence [8].

## How to settle it

Record the bank outputs at power-up and after console reset. Toggle P on
800037 with three distinct PRG banks, then trace CIRAM A10 across $2FFF.
On TF1201 and 542 write all four chip ports in the $9000 group and
trace CIRAM A10 and the PRG bank pins. Swap CPU A0 and A1 on TF1201.
Write to $D800 and $E800 on 542 and check the corresponding upper CHR
slots. On FS306 sweep aliases of $9C00 and $9C04 with A13 and A14 set,
then time IRQ assertion and cancellation around overflow in both modes.
On Cocoma and Jncota compare zero-latch reloads with normal decrements
after a qualified A12 rise. Vary the FS005 RAM and pad selects while
checking the same byte from both CPU windows.
