<!-- SPDX-License-Identifier: MPL-2.0 -->
# HACK-0018 — 32X pre-enable COMM writes

- Status: replaced-by-model. See **Before ADEN** in the [32X register specification](../../crates/top-core/src/x32/map.rs).
- Component: `top-core`, `HackId::X32PreEnableComm`. The ID stays reserved.
- Affects: 68000 access to the COMM words with ADEN clear, including the cold start of cartridge SHA-1 `9cf575feb036e2f26e78350154d5eb2fd3825325`.
- Former symptom with the switch disabled: the 68000 waits indefinitely for the first word of the longword clear at $A15128.
- Former interim model: the adapter acknowledged and stored byte and word writes to all eight COMM words. Reads kept the host decode.
- Replacement: COMM is readable and writable before ADEN, in every profile, with no switch and no strict stop.
- Evidence: ares, jgenesis and PicoDrive agree (`consensus`). Sega's initial program requires the clear to complete (`official`). Nobody has published a board measurement of retention.
- Evidence still wanted: /DTACK and lane strobes for each beat, then independent sentinels read across enable with both SH-2s held. Record ASIC and board revision.
- Unknown: [U-0201](../unknowns/U-0201-x32-system-decode-masks-holes.md).
- Issue: #255
