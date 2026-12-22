---
system: md
component: "Arbiter / I/O / TMSS decode"
question: "Which ASICs mirror the I/O tail, how do TMSS tails and wrong strobes terminate, and when is /DTACK sampled?"
impact: medium
impact_note: "hang versus a 4-clock or 5-clock beat"
---
# U-0141 — Per-ASIC decode, wrong-strobe termination, and /DTACK sample offset

- System: `md`
- Component: Arbiter / I/O / TMSS decode
- Impact: **medium** — a mirror or an early /DTACK changes which addresses hang and the cycle length of every acknowledged beat
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

Which discrete I/O ASICs mirror `$A10000–$A1001F` across `$A10020–$A100FF`? How do the TMSS page tails (`$A14004–$A140FF` and past the selector) and a transfer with the wrong byte strobe terminate: acknowledge, ignore, or open wait? At zero contention, on which 68000 clock edge does each provider (VDP, I/O, cartridge, expansion) assert /DTACK, and which edge does the CPU sample?

## Why it matters

The bus spec’s baseline follows the FC1004 die model: the I/O chip selects only `$A10000–$A1001F`, the arbiter still acknowledges the rest of the `$A100xx` page, and TMSS acknowledges only the signature word and the selector. A discrete board that mirrors the 32-byte I/O block, or that acknowledges the rest of `$A140xx`, executes a different program. The zero-contention sample offset is the difference between a 4-clock beat and a 5-clock beat on every ordinary access. The generic effect edge remains [U-0120](U-0120-all-bus-effect-edge.md). This question is the decode and the acknowledge edge.

## What the references say

- **Nuked-MD `594ca2a` arbiter, iochip and tmss** — The I/O page compare covers `$A10000–$A100FF`, while the I/O chip’s own select is only the first 32 bytes. TMSS signature compare requires both byte strobes at `$A14000–$A14003`. The selector requires `/LDS` at `$A14100/$A14101`. The arbiter’s `$A140xx` compare is not in the /DTACK equation. Confidence: `single-source` die model of one ASIC generation. It is not a discrete-board measurement, and the cart /DTACK path is a delay chain whose period was not taken as a hardware number.
- **SpritesMind thread t=3021 (IO)** — A5–A7 mirroring of the I/O block is offered as a hypothesis and left unverified. Confidence: `single-source`.
- **BlastEm `1935a96` and Genesis Plus GX `2499cd3`** — Both gate the 32-byte tail off. They disagree with each other on even-byte I/O writes. Confidence: `single-source` each.
- **../../crates/top-core/src/md/board.rs** — Baseline is float/discard on the I/O tail, open wait on the TMSS tails, and a four-clock beat when /DTACK is already valid at the first sample. The mirror is not promoted.

## How it could be settled

On each recorded board, sweep `$A10000–$A100FF` and `$A14000–$A141FF` with word, even-byte and odd-byte reads and writes, using a writable register or the TMSS boot source as the side effect. An external watchdog has to recover a hung 68000. A logic analyser on `/AS`, `/UDS`, `/LDS`, `/DTACK` and the address bus times the zero-contention assertion against the CPU clock for a cart read, an expansion read, an I/O read and a VDP read.

## Current implementation choice

none yet (no emulation code exists in this repository; no hack is registered for this behaviour).

The bus spec’s interim is the FC1004 select: no I/O mirror, TMSS only at the two recognised accesses, and a four-clock beat when the provider is already ready. Discrete boards stay on the unmeasured side of this question.
