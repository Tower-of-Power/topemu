<!-- SPDX-License-Identifier: MPL-2.0 -->
# HACK-0019 — 32X adapter reset readiness

- Status: active, default on for cartridge 32X. Owner: 32X board maintainers.
- Affects: MD reads of the adapter-control low byte or word, including the cold start of cartridge SHA-1 `9cf575feb036e2f26e78350154d5eb2fd3825325`.
- Component: `top-core`, `HackId::X32ResetEnable`.
- Symptom: the initial program polls REN indefinitely before it can enable the adapter.
- Hypothesis: the powered adapter is ready by the first MD access after power-on or reset. The low lane returns REN=1 independent of ADEN and the software-controlled RES line. REN reads take the board-crossing path regardless of ADEN. Writes cannot change REN. No arbitrary clock delay is added.
- Evidence: Sega defines REN as read-only and waits for bit 7 before ADEN. This establishes eventual readiness. The assertion edge and reset-domain dependencies are unknown. [MAR-32-R4 p. 21](https://sega.manymanuals.com/internal-hard-drives/32x/manual-49907/21) and [initial program, p. 96](https://sega.manymanuals.com/internal-hard-drives/32x/manual-49907/96)
- Visibility: first use emits HACK-0019 and sets its saved firing bit. The strict configuration stops before the first MD read of the REN lane. Disabling only this option restores zero readback.
- Removal: sample REN alongside MD and adapter reset on a cold start, front-panel reset, and software RES transition. Identify both board revisions and measure the first readable high. [U-0201](../unknowns/U-0201-x32-system-decode-masks-holes.md)
- prior discussion (`tech-debt:hack`).
