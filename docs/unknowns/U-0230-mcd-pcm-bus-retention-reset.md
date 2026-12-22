---
system: mcd
component: "RF5C164 PCM"
question: "What does an underspaced PCM access do, and what are the high lane, CHOFF readback, pointer sample, retention and reset defaults?"
impact: medium
impact_note: "drivers that violate bulletin #2 or clear CTRL bit 7"
---
# U-0230 — PCM bus timing, retention and reset

- System: `mcd`
- Component: RF5C164 PCM
- Impact: **medium** — a driver that writes inside the bulletin spacing, or that stops the chip with CTRL bit 7, can lose samples or read a stale pointer
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

On a Mega CD, what does the sub-CPU bus do when a PCM access is closer than bulletin #2 allows? What data is driven on the undriven high lane, does CHOFF read back, when is the pointer sampled, which bank does a queued wave write use, does wave RAM survive CTRL bit 7 off, and what are PAN, CHOFF and RAM after reset?

## Why it matters

Bulletin #2 makes suspended wave access illegal and lengthens the sounding write gaps, but it does not say whether an early write is stretched, dropped or merged. Emulators already disagree on sound-on reads, CHOFF readback and reset PAN. Loop and address-width edges stay in [U-0022](U-0022-mcd-rf5c164-vs-rf5c68a-internals.md).

## What the references say

- **Sega technical bulletin #2** — replaces the appendix interface table: sounding external writes need 18 source clocks or more; sounding internal writes to `$0000–$0008` need 385 or more; suspended external read and write are Impossible; suspended internal writes need 49 or more. CTRL bit 7 off may drop wave retention. Translated notes p. 7 say "more than 18" and "more than 385", and ask for more than 30 µs after toggling sound before a RAM access (`official` for those sentences).
- **RF5C164 appendix §4-7** — asks for at least five cycles after a wave-RAM access before pointer data is valid, and exposes only the integer address (`official`). It does not define a latch.
- **GPGX and ares** — accept wave reads while sounding and freeze enabled pointers while globally off (`single-source` each).
- **BlastEm and jgenesis** — return `$FF` and zero, respectively, for a sounding wave read. jgenesis synthesizes a playing-channel mask at CHOFF (`single-source` each).
- **Reset models** — GPGX and MiSTer start PAN at `$FF`; ares starts PAN at 0; MiSTer leaves channel-off bits clear (`single-source` each). No console capture of the defaults was found.

## How it could be settled

Mode 1 probe on NTSC hardware. Sweep write strides 15/16/17/18 and 47/48/49/385 while recording DTACK or an equivalent ready indicator, both bus bytes, and the eight pointers. Repeat with CTRL bit 7 cleared and after a sub-CPU reset and a peripheral reset. Log the compiler and the clock. The Krikzz PCM helpers are a starting point; the default `main` leaves them commented out.

## Current implementation choice

none yet (no emulation code exists in this repository; no hack is registered for this behaviour).
