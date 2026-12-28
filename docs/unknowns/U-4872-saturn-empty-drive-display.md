---
system: saturn
component: "Board and video output"
question: "Which images and track digits appear during an empty-drive cold start on stock consoles?"
impact: medium
impact_note: "unverified startup sequence and regional CD player differences"
filed_from: "[Saturn compatibility](../compatibility/saturn.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4872 — Empty-drive startup and CD player display

- **Question** — On a stock North American console, when does the first
  animated image appear relative to the sound, and what does the player
  show in the track window with no disc?
- **Why it matters** — The logo and controls appearing does not establish
  that all earlier pictures or the track digits were drawn correctly.
- **What the references say** — The [firmware census](../research/saturn/README.md)
  establishes revisions, without a field-by-field hardware recording.
  In the model with North American 1.01a, counting the first field as 1,
  fields 122 through 460 were black. Samples of the VDP1 list at fields
  161–163 ended after system clipping and local coordinates. The track
  window was blank on 1.01a and showed zeroes on Japanese 1.01. The
  difference was already present before VDP2 rotation. These are emulator
  observations only, with no hardware confidence assigned.
- **Disc control** — A second headless 1.01a run with a resident Mode 1
  disc reached Get Hardware Info in nominal field 47. The next CD command,
  Abort File, came in field 544, followed by Get TOC in field 545. The
  master was executing in high work RAM at the 50-field samples from 100
  through 450. Thus no outstanding CD command spanned the black interval
  reported above. This counts nominal field lengths from reset, without
  measuring pixels or establishing the intended track display.
- **How it could be settled** — Capture both consoles from power-on with
  the same initial battery status, empty drive, closed lid and no buttons
  held. Compare the picture against the onset of sound, then the track
  window after the menus settle. Record the board and drive revisions.
- **Current implementation choice** — Present the machine's native fields.
  Leave the BIOS in control of the drawing commands and player state.
