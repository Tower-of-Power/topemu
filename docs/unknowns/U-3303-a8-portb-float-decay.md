---
system: a8
component: "PORTB inputs"
question: "How do pull-up population and decay vary across boards and RAM expansion kits?"
impact: low
impact_note: affects unused pin readback
---
# U-3303 — Unused PORTB input decay on unmeasured Atari boards

**Question** — What cycle ranges and pull-up masks apply to unused PORTB
inputs on different XL, 64 KiB XE and XEGS boards and with individual
RAM expansion kits?

**Why it matters** — Software can read a different PORTB value after making
an unused output an input. An accidentally floating bank-select input
would also alter memory mappings at boot or after a DDR write.

**What the references say** — The Altirra Hardware Reference Manual
(2026-01-02, §2.5) reports that unused inputs can decay from high to low,
and that timing varies by bit and board (hardware observations without
a revision-level map). Altirra 4.40 uses measured ranges as proxies for
related hardware, including an explicit placeholder on XEGS. Some of
its expansion readback masks also differ from the actual bank bits in
its MMU model (`src/Altirra/source/simulator.cpp:5247–5347` and
`src/Altirra/source/mmu.cpp:122–235`, single-source).

**How it could be settled** — Drive each candidate pin high and low,
switch its DDR to input and log the readback and effective bank against
machine cycles. Repeat on identified boards and expansion kits.

**Current implementation choice** — Pull up the defined mapping signals.
Use deterministic Altirra-style decay for unused inputs and the stock
board masks in the [board spec](../../crates/top-machine-a8/src/lib.rs).
For deadlines, use the reference XL range of 1206–1436 pairs of scanlines
for the 600XL, 800XL, 65XE, 800XE and XEGS, and 1939–3604 pairs of
scanlines for the 130XE. These are model defaults, with the exact decay
of a physical board still unmeasured.
