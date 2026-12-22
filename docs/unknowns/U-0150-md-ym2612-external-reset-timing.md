---
system: md
component: "YM2612 / YM3438 reset"
question: "What `/IC` width, first bus write and first FM frame are valid after reset, per discrete and integrated part?"
impact: medium
impact_note: a short pulse is not the reset image
filed_from: "YM2612 spec review on 2026-11-30"
---
# U-0150 — YM2612 /IC width and the first valid frame after reset

- System: `md`
- Component: YM2612 / YM3438 reset
- Impact: **medium** — a short reset pulse can leave timers, PCM or the envelope running
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

What are the minimum active `/IC` width, the first bus-write edge that is accepted, and the first FM frame whose pins are valid, on a discrete YM2612, a discrete YM3438, an FC1004-class integrated part, and FJ3002/FQ8007?

## Why it matters

The YM2612 spec gives the digital image after a completed reset, including the Z80 `RESET` path that the sound manual says also clears FM. It does not time the pin. A pulse that is too short, or a write that lands while the internal sequencer is still clearing, is a different state from that image. This is not [U-0086](U-0086-md-68k-reset-instruction-peripherals.md), which asks whether the 68000 `RESET` instruction reaches the chip at all.

## What the references say

- **Nuked-OPN2 `335747d78cb0`, reset image** — `hw-measured` for the die-derived defaults once reset has completed: EG in release at 1023, pan enabled, DAC off, timers and LFO clear. The host reset is one call. It does not publish a minimum `/IC` width.
- **Nuked-MD `594ca2a49410`, FM reset sequencer** — `single-source` for the FC1004 gate model. Synchronous internal reset has a propagation delay. Stopping a timer in that model zeros the main count; that is a different question from the pulse width.
- **Sega Genesis Sound Software Manual, p. 2, and the Z80 spec §13** — `official` that the Z80 reset path clears the FM source. No pulse width.
- **[U-0086](U-0086-md-68k-reset-instruction-peripherals.md)** — FC1004 `o_reset` does not reset the internal FM. Discrete MD1 wiring of the 68000 `RESET` pin is still open.

## How it could be settled

On one discrete YM2612 board and one FC1004 board, sweep `/IC` (or the board reset that drives it) from a few FM clocks up through several frames while PCM and both timers are running. Log the first status read that matches the idle image, the first accepted `$2A` or `$28` write, and the first FM frame whose pins sit at the reset code. Repeat on a discrete YM3438 and, if a board is on the bench, FJ3002 or FQ8007. Do not treat one ASIC as every later GOAC.

## Current implementation choice

none yet (no emulation code exists in this repository; no hack is registered for this behaviour).
