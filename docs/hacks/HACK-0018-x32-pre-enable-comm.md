<!-- SPDX-License-Identifier: MPL-2.0 -->
# HACK-0018 — 32X pre-enable COMM writes

- Status: active, default on for cartridge 32X. Owner: 32X board maintainers.
- Affects: MD-side COMM writes with ADEN clear, including the cold start of cartridge SHA-1 `9cf575feb036e2f26e78350154d5eb2fd3825325`.
- Component: `top-core`, `HackId::X32PreEnableComm`.
- Symptom: the MD waits indefinitely for the first word of the longword clear at $A15128.
- Hypothesis: the adapter acknowledges MD byte and word writes to all eight COMM words while ADEN is clear. Each word takes the ordinary MD COMM cycle. Enabled byte lanes reach the shared register and survive ADEN and SH reset release. Both CPUs can then read those bytes. Pre-enable COMM reads retain the existing host decode.
- Evidence: the mandatory Sega startup clear must complete both bus cycles. The listing writes zero and cannot distinguish retention from an ignored write. Extending the result to all COMM words, lane widths and normal timing is a hypothesis. [MAR-32-R4 p. 96](https://sega.manymanuals.com/internal-hard-drives/32x/manual-49907/96)
- Visibility: first use emits HACK-0018 and sets its saved firing bit. The strict configuration stops before the write effect. Disabling only this option restores the pre-enable host decode.
- Removal: measure /DTACK and the lane strobes, then read independent sentinels across enable with both SH CPUs held. Record ASIC and board revision. [U-0201](../unknowns/U-0201-x32-system-decode-masks-holes.md)
- prior discussion (`tech-debt:hack`).
