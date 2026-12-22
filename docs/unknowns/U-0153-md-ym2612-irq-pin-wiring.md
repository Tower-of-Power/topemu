---
system: md
component: "YM2612 / YM3438 IRQ pin"
question: "Is the IRQ pin unconnected on every stock board? The pin equation is the OR of the sticky flags."
impact: low
impact_note: stock software polls status
filed_from: "YM2612 spec review on 2026-11-30"
---
# U-0153 — Is the YM2612 IRQ pin unconnected on every stock board?

- System: `md`
- Component: YM2612 / YM3438 IRQ pin
- Impact: **low** — stock software polls the status byte; a wired pin would be a new interrupt source
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

On a stock Mega Drive or Genesis, is the OPN2 IRQ pin left unconnected on every board revision that uses a discrete YM2612, a discrete YM3438, or integrated FM? The pin's logic equation is not the open question.

## Why it matters

If the pin is open on the boards the emulator claims to model, Timer A and Timer B must not be delivered as a 68000 or Z80 interrupt. A later revision that wires the pin would be a different machine. This is not the 68000 `RESET` question in [U-0086](U-0086-md-68k-reset-instruction-peripherals.md).

## What the references say

- **Nuked-OPN2 `335747d78cb0`** — `hw-measured` for the die. The pin is the real-time OR of the two sticky overflow flags and drops when the matching flag is cleared. A drive of that model matched the equation: the pin read 1 while a flag was set and 0 after the clear.
- **Nemesis, SpritesMind thread 386, page 28** — `hw-measured`, one board. He withdraws the page-6 handshake (assert only when the overflow bit was clear; a further overflow negates the pin). The corrected report is the same OR: the pin asserts when a timer overflows and stays asserted until that timer's reset bit is set. The page-6 statement that the pin is not connected to either CPU on that Mega Drive was not withdrawn.
- **Maxim, YM2612 notes** — `single-source`. The timers do not cause interrupts; software reads the status byte.
- **Yamaha chip manual, as cited by the YM2612 spec** — `official` for the existence of an IRQ pin on the part. It does not say how a Mega Drive board wires it.

Do not put the withdrawn page-6 handshake back into a model. The open item is continuity, not the waveform.

## How it could be settled

On one discrete-YM2612 board and one FC1004 board, check continuity from the IRQ pin (or the integrated equivalent, if the ball is documented) to the 68000 IPL pins and to the Z80 INT pin. A schematic for that revision is enough when the sheet shows the pin. Do not generalise one sheet to every ASIC. No software vector is implied by an open pin.

## Current implementation choice

none yet (no emulation code exists in this repository; no hack is registered for this behaviour).
