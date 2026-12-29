---
system: arcade
component: "RGB PPU timing and 3-bit DAC"
question: "Do all RP2C03, RP2C04, and RC2C05 revisions omit odd-frame dot skip, match RP2C02E or RP2C02G OAM/warm-up behaviour, and drive linear 3-bit RGB DAC levels?"
impact: medium
impact_note: "frame rate, OAM readback, and RGB colour accuracy across Vs. and PlayChoice-10"
filed_from: "[NES-based arcade boards hardware research](../research/nes-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6160 — RGB PPU timing, silicon revision, and 3-bit DAC linearity

## Question

Do all arcade Ricoh RGB PPUs (`RP2C03B`, `RP2C03G`, `RP2C04-0001..0004`, and
`RC2C05-01..05`) strictly omit the NTSC odd-frame pre-render dot skip, do early
dies behave like `RP2C02E` or `RP2C02G` for `$2004` reads and post-reset
warm-up, and what are the measured analog voltage levels of the on-die 3-bit
RGB DACs under normal and emphasis-saturated outputs?

## Why it matters

Frame length (`89,342` vs `89,341` dots) affects CPU/PPU phasing and audio
sync. `$2004` readback and warm-up write gating affect power-on initialization
and diagnostic ROMs, while DAC resistor-ladder non-linearity determines exact
RGB presentation on arcade monitors.

## What the references say

NESdev Wiki (`N1`, `N2`) and MAME (`M3`) agree (`consensus`) that `RP2C03`,
`RP2C04`, and Vs. `RC2C05-01..04` omit the odd-frame dot skip (unlike consumer
`RC2C05-99` in the Famicom Titler) and force channels to maximum level `7` when
emphasis bits are set. However, `$2004` readability and warm-up behaviour have
not been systematically tested across every `RP2C03`/`RP2C04`/`RC2C05` die lot,
and emulator RGB tables commonly assume uniform `0..=7` scaling (`single-source`).

## How it could be settled

Run PPU dot-count, `$2004` readback, and warm-up test ROMs on socketed
`RP2C03B`, `RP2C03G`, `RP2C04-0001..0004`, and `RC2C05-01..04` chips, and
measure all 8 DAC output voltages per channel into a 75-ohm load with an
oscilloscope.

## Current implementation choice

No driver yet. Plan adopts constant `89,342`-dot frames (no odd-frame skip),
`RP2C02G` base pipeline/warm-up rules, and uniform `0..=7` scaling with
full-scale emphasis saturation until measured per chip lot.
