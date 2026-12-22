---
system: mcd
component: "CD-DA fader / DAC"
question: "What do EFDT duration, bit-15/over-range writes, de-emphasis response, reset attenuation and analog level look like per board?"
impact: medium
impact_note: "fades and CD-DA/PCM balance"
---
# U-0212 — CD-DA fader, de-emphasis and analog path per board

- System: `mcd`
- Component: CD-DA control path (gate `$FF8034` → LC7883 or other DAC/filter → analog mix)
- Impact: **medium** — fades, music muting during data reads, and CD-DA/PCM balance in every disc title
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).
- Filed by: R-MCD-CD review (opus-5.5), 2026-11-30, from spec item N3 of [`crates/top-core/src/mcd/cdd.rs`](../../crates/top-core/src/mcd/cdd.rs)

## Question

For each board:

1. How long does EFDT stay busy?
2. What does the gate drive onto LC7883 A15 and A0?
3. What happens on a write with bit 15 set, or with FD > 400h?
4. What are the de-emphasis impulse response and any automatic de-emphasis or mute control? At which sample edge do data/pause muting take effect?
5. What attenuation does the DAC hold at power-on and after a warm reset?
6. What is the analog CD-DA level relative to PCM and the MD sound?

## Why it matters

The register layout and the 1024-sample soft-mute law are documented. The analog result and the board-specific filter chips are not, and Wondermega/X'Eye boards use different filter parts.

## What the references say

- **Sega Mega-CD Software Development Manual `$FF8034` and Hardware Manual p.31** (`official`) — EFDT is bit 15 (busy), FD10–FD0 are bits 14–4, DEF1–0 are bits 3–2 and SSF is bit 1. There are about 22 µs per attenuation step, and software must not write the register directly.
- **Sanyo LC7883 datasheet, serial mode** (`official`) — A15–A4 hold 12 attenuation bits. Only the upper 10 are used unless they are all zero, in which case A5–A4 drive a barrel shifter. Soft mute from 400h to 0 takes 1024/Fs. De-emphasis is a first-order IIR. There is a 384 Fs input option.
- **Genesis Plus GX @2499cd3, scd.c:1492–1527; cdd.c:229–230, 1539–1591** (`single-source`) — treats written bits 15–4 as 12-bit volume, so it diverges from SDM on bit 15. It resets to full volume, and models CXD2554M and SM5841A scaling on Wondermega and X'Eye.
- **ares @1875ec6, cdd-dac.cpp:14–39** (`single-source`) — uses different scaling and an approximate filter.

## How it could be settled

Use an E1.7 probe that, through the BIOS fader call or a direct write in a test harness, steps the attenuation through 0–7FFh with and without bit 15 and switches DEF. Record line-out with an audio interface while authored sweeps and impulses play from a test disc. Poll EFDT against the stopwatch. Repeat on MCD1, MCD2, CDX, Wondermega and X'Eye. Probe the LC7883 SHIFT/LATCH/ATT pins for the serial word.

## Current implementation choice

The digital fixture starts at unity, uses one attenuation step per 44.1 kHz edge and holds the attenuated stereo pair until the next sample. The 48 kHz MD output interval-averages that hold at unit gain before the final mix clipping, using the drive epoch (`crates/top-core/src/mcd/cdd.rs` §4, engineering choice). Strict execution reports the unresolved board control path at a fader access. Non-strict profile v4 stores DEF without a filter on the default board, per [`crates/top-core/src/mcd/cdd.rs` §4](../../crates/top-core/src/mcd/cdd.rs) / `crates/top-core/src/mcd/cdd.rs` §6 (`single-source`, G). Above-unity codes still report this file. The 48 kHz MD output grid and its plain-cartridge digest are independent of the drive clock.
