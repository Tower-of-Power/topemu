---
system: md
component: "MC68000 address error / bus pins"
question: "Is /AS briefly asserted during an address-error cycle, or kept negated?"
impact: low
impact_note: "software-visible writes already suppress /UDS and /LDS"
filed_from: "MD specs and ADR-0002 on 2026-11-29"
---
# U-0087 — Is /AS asserted during an MC68000 address-error cycle?

- System: `md`
- Component: MC68000 address error / bus pins
- Impact: **low** — software-visible writes already suppress /UDS and /LDS; this is the /AS pin
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

On real NMOS MC68000 and CMOS MC68HC000 silicon, is `/AS` briefly asserted during an address-error bus cycle (with `/UDS` and `/LDS` held inactive), or is `/AS` kept negated for the whole cycle?

## Why it matters

Memory and VDP writes need a data strobe, so either answer commits no write. An `/AS`-only decoder can still see the cycle. On the Mega Drive that includes the arbiter's `/VPA` qualify (`/AS` low and `FC1 = FC0 = 1`) and a cartridge `/TIME` decode. A bus sniffer that trusts the SingleStepTests README will disagree with one that trusts the FX68K netlist.

## What the references say

- **crates/top-m68000/src/lib.rs §9 item 2** — SingleStepTests README (`SingleStepTests/m68000@64b2531:README.md:8`) says the cycle still happens and "AS just isn't asserted, so the results aren't committed." FX68K (`fx68k@0602ee4:fx68k.sv:2393-2410`) drives `rAS <= 0` on S0 and suppresses only `/UDS` and `/LDS`. MC68000UM §6.3.10 says the cycle is aborted and does not say whether `/AS` pulses. Confidence: `single-source` on each side; silicon waveform `unknown`.
- **docs/research/reviews/spec-m68000-review-sol.md, errata item 2** — FX68K `fx68k.sv:2393-2414` reproduces the "AS without the error guard" side. "The corpus has abstract fault transactions without pin samples, so it cannot settle the waveform."
- **crates/top-m68000/src/group0.rs §6.2.4** — `/UDS` and `/LDS` are suppressed when `A0` is set on a word or long cycle (`fx68k.sv:2402-2410`). That part is the specified software-visible rule and is not this question.

## How it could be settled

Logic-analyser capture of `/AS`, `/UDS`, and `/LDS` on a real MC68000 (and a MC68HC000) during an odd word read and an odd word write. A full netlist trace of `Nuked-MD` `as_l1`/`as_l2` answers only the FC1004 cone, not the discrete Motorola part. The corpus cannot settle it.

## Current implementation choice

none yet (no emulation code exists in this repository; no hack is registered for this behaviour).

Spec interim (`crates/top-m68000/src/lib.rs` §9 item 2 and §6.2.4): suppress `/UDS` and `/LDS` and do not commit a write. Do not treat either `/AS` story as measured. Software tests must not depend on the pin.
