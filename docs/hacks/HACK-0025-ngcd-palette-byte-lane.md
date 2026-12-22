<!-- SPDX-License-Identifier: MPL-2.0 -->
# HACK-0025 — Neo Geo CD palette byte-write lane

- Status: replaced-by-model. See LSPC §4 (`crates/top-lspc/src/lib.rs`).
- Component: `top-core::ngcd`, `HackId::NgcdPaletteByteLane`. The ID stays reserved and never fires.
- Affects: Firmware and software that use byte writes to the palette aperture.
- Former symptom with the switch disabled: Strict execution stopped before the first palette byte write.
- Former interim model: Geolith's rule. The high half for even word indices, the low half for odd ones.
- Replacement: A byte write stores the byte in both halves of the word. The NeoGeo Development Wiki reports tied palette RAM /WE pins, and MAME's palette handler, shared by its CD driver, ignores the byte mask. This is documented for the shared Neo Geo design and inferred for the CD chips. Nobody has measured it on a CD board.
- Evidence that would confirm it: On GRC and GRZ boards, strobe each CPU byte lane at even and odd word indices and read back the words.
- Unknown: [U-0734](../unknowns/U-0734-lspc-palette-bus.md).
- Issue: #269 (legacy #732)
