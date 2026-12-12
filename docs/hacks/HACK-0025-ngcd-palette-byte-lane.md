<!-- SPDX-License-Identifier: MPL-2.0 -->
# HACK-0025 — Neo Geo CD palette byte-write lane

- Status: active. Enabled by default on all Neo Geo CD boards.
- Affects: Firmware and software that use byte writes to the palette aperture.
- Component: `top-core::ngcd` and `top-lspc`.
- Symptom without the hack: Strict execution stops on the first palette byte write.
- Hypothesis about the real hardware behaviour: Palette byte writes may select the lane from word-index parity. A physical capture is needed to distinguish this from A0 selection.
- What the hack does: Select the high byte for even word indices and the low byte for odd word indices. Strict mode stops before a palette byte write commits. The board records the ID and its firing tick.
- Evidence that would settle it: On GRC and GRZ, independently strobe both CPU byte lanes at even and odd word indices and read back the palette words.
- References: [Geolith at the pinned LSPC reference revision](https://github.com/libretro/geolith-libretro/tree/b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43), [LSPC §4](../specs/neogeo/lspc.md#4-palette-and-digital-output), [U-0734](../unknowns/U-0734-lspc-palette-bus.md).
- prior discussion.
