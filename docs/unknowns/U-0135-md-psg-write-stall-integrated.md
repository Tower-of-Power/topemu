---
system: md
component: "Integrated PSG write timing and lane decode"
question: "Does the integrated PSG add write waits, and when and on which lanes does a bus write take effect?"
impact: medium
impact_note: "probe byte lanes, DTACK, arbiter waits and write-to-audio delay"
---
# U-0135 — Integrated PSG write timing and lane decode

- System: `md`
- Component: Integrated PSG write timing and lane decode
- Impact: **medium**

## Question

Does the integrated PSG add write waits, and when and on which lanes does a bus write take effect?

## Why it matters

Fast writes can race arbiter grants, DMA, the internal write pipeline and PSG channel visits. Accepting the wrong lane changes either the selected register or its value.

## What the references say

- [Sega Technical Overview §IV p. 92](https://www.backoldgaming.com/data/medias/files/documents/Genesis_Technical_Overview.pdf) gives the odd primary CPU addresses and tells software to coordinate access (`official`).
- GPGX@2499cd3e3d `core/memz80.c:95–112,187–194` and ares@1875ec6ec4 `ares/md/apu/bus.cpp:58–77` charge shared-bus delays. Their odd-lane requirement differs from BlastEm@930f80483cee `genesis.c:1119–1122,1147–1174` (even Z80 byte accepted, even 68000 byte routed with zero). The general bus rules are [U-0005](U-0005-md-bus-arbiter-waits-refresh-dma.md) and [U-0120](U-0120-all-bus-effect-edge.md).
- Nuked-PSG@d15a168c67 `ympsg.c:201–209,273–305` models a write pipeline downstream of the bus (`single-source`). Sega 32X Technical Bulletin #22 gives a Z80 PSG post-access bank-address precaution with 32X attached (`official`).
- 3de-spec (2026-11-30) phase sweep of Nuked-PSG@d15a168c67 (`t3-noise-write-phase` in the [PSG manifest](../../corpus/oracles/psg.sha256)): the reference model does not use a fixed delay. Register data lands on input clock 1 or 2 after the write, depending on where the register step falls. The LFSR clear lands 7, 8, 9 or 6 clocks after the write, with period 4. A pre-clear shift can fall before the clear. The schedule is in [Write pipeline phase](../../crates/top-psg/src/lib.rs) (`single-source`, die-derived). The 3d crate review (`docs/research/reviews/3d-psg-review-grok.md`, F1) measured the same values.

## How it could be settled

Extend [U-0009](U-0009-md-fm-psg-register-timing-truth.md) with isolated and back-to-back 68K and Z80 writes. Use different sentinels per lane, probe DTACK/grants/waits with DMA off and on, and correlate register effect with audio or internal debug observations. Sweep relative input-clock phase.

## Current implementation choice

The composition owns odd-byte decode and shared-bus timing. The PSG accepts
routed bytes on the following input clock. In the TPOT noise tests in the
[PSG manifest](../../corpus/oracles/psg.sha256), the LFSR clears six clocks after
the register accepts the write (single-source model observation). The original tests
exercise writes aligned to the same eight-clock phase. The 3d implementation
uses that delay at every phase. That is an approximation of the reference
model, exact on one of its four phases. The spec now states the four-phase
reference schedule, and `t3-noise-write-phase` traces it. Silicon latency
remains the open question here.
