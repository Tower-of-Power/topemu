---
system: md
component: "PSG reset latch and reset domains"
question: "What PSG state and first-data-byte target follow each board's reset sources?"
impact: medium
impact_note: capture reset nets, first data byte and initial sound
---
# U-0130 — PSG reset latch and reset domains

- System: `md`
- Component: PSG reset latch and reset domains
- Impact: **medium**

## Question

What PSG state and first-data-byte target follow each board's reset sources?

## Why it matters

A bare data byte can affect a different channel depending on the retained register. A CPU-only reset must not silence or rephase the generator if its VDP reset line stays inactive.

## What the references say

- GPGX@2499cd3e3d `core/sound/psg.c:115–137` reports general startup tests on 315-5313A and 315-5660, and register 3 latch verification on **315-5313A alone** (`single-source`). The stored software attenuation is zero while channel output/gain starts at zero.
- ares@1875ec6ec4 `ares/component/audio/sn76489/sn76489.cpp:74–79` and Nuked-PSG@d15a168c67 `ympsg.c:256–270` initialise the latch to register 0. The R42 bare-data vector follows that rule in Nuked-PSG (`single-source` for each model).
- [68000 reset](../../crates/top-m68000/src/lib.rs) cites Nuked-MD's FC1004 system reset wiring (`single-source`). [Z80 §13](../../crates/top-z80/src/lib.rs) scopes `$A11200` to Z80/FM without resetting the PSG (`consensus` among system models).
- 3de-spec (2026-11-30), `t5-ic-writes` on Nuked-PSG@d15a168c67: a byte written while the reset data mask is active is neither latched nor applied. It is retained and broadcast at the next IC assertion. A byte presented on the assert clock is applied first. After release the mask clears 5 or 9 input clocks later, by phase. The trace's split of writes 0–6 lost and 7 on applied is a mix of phases. PSG-IC-Q (2026-11-30) replaced it with per-phase rules: lost at w ≤ 3 (mask ends on clock 5) or w ≤ 7 (clock 9). See [Writes around an IC pulse](../../crates/top-psg/src/lib.rs) (`single-source`).

## How it could be settled

Capture the reset nets and PSG audio around cold power-up, console reset, 68000 RESET and Z80 reset. On each board, control for firmware activity before the first test write. Use a bare data byte followed by channel-isolation writes to identify its target.

## Current implementation choice

The PSG exposes IC to the composition and uses quiet initial output and a
315-5313A-specific register-3 latch. The TPOT test T5 in the
[PSG manifest](../../corpus/oracles/psg.sha256) is a single-source model
observation. During its IC pulse, the retained data byte briefly affects all
registers before they clear. The channel-visit phase changes on release.
The implementation follows that reference pulse. Relative phase coverage and
silicon behavior remain open. See the [PSG spec](../../crates/top-psg/src/lib.rs).
