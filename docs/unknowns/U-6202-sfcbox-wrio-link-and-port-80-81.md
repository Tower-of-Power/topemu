---
system: arcade
component: "Super Famicom Box WRIO link and ports $80/$81"
question: "What signals connect to the unresolved bits of SFC Box ports $80.W, $81.W and $81.R, and what is the timing of the WRIO/RDIO serial link?"
impact: high
impact_note: "ATROM boot and menu selection rely on the bit-banged WRIO/RDIO handshake with the HD64180."
filed_from: "[SNES arcade hardware study](../research/snes-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6202 — Super Famicom Box WRIO link and ports $80/$81

## Question

Which board signals attach to `$80.W` bits 7, 5 and 4, `$81.W` bits 5, 4, 2
and 1, and `$81.R` bits 7 (VSync source), 5–4 and 3 (boot mode/watchdog)?
And what exact electrical polarity and open-drain behaviour govern the
`WRIO`/`RDIO` (`$4201`/`$4213`) serial link between `HD64180` and `ATROM`?

## Why it matters

`ATROM-4S-0` exchanges 32-bit command packets with `KROM` over `WRIO`/`RDIO`
bits 1–5. MAME currently ignores `$80.W` bits 7/5/4, `$81.W` bits 7–1, and
uses `m_screen->vblank()` for `$81.R.7` despite `fullsnes.htm` observing a
100–200 Hz toggle.

## What the references say

- `single-source` (MAME `sfcbox.cpp:193–239`): maps `$80.W` bits 2/1/0 to
  `WRIO` bits 1/5/2, `$81.R` bits 2/1 to `WRIO` bits 4/3, `$81.R.7` to SNES
  `vblank()`, and `$81.W.0` to `5A22` + `S-SMP` `/RESET` (ignoring bits 1–6).
  (Note: MAME uses `|=` without clearing masked bits first on lines 206–207,
  a latent bug in the stub.)
- `single-source` (`fullsnes.htm:24107–24125,24208–24247`): documents
  `$81.R.7` toggling at ~100–200 Hz, `$81.W.6` watchdog reload, `$81.W.3`
  `INT1` ack, `$81.W.2` possibly SNES `/HALT`, and notes `WRIO` bit 0 defaults
  low (`00E6h` default value).

## How it could be settled

Capture `WRIO`/`RDIO`, `$80.W`, `$81.W`, `$81.R` and `5A22` `/RESET`/`/HALT`
on a real `MAIN 0871-100A` during power-on boot through the `ATROM` menu.

## Current implementation choice

No SFC Box driver yet. Wire `$80.W` bits 2/1/0 and `$81.R` bits 2/1 cleanly
via separate bidirectional line latches (never overwriting CPU `WRIO` output
bits), leaving unresolved bits logged without guessed actions.
