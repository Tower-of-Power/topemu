---
system: 32xcd
component: "EDCD launcher, Mode 1"
question: "Which guest operation first diverges before the solid red picture after EDCD startup?"
impact: medium
impact_note: single title kit does not reach gameplay
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0966 · EDCD red screen after startup

**Question.** Which guest operation first diverges after the EDCD launcher
starts in 32X CD Mode 1? The cause of the solid red picture is unknown.

**Why it matters.** The Tomb Raider kit identified by launcher SHA-1
`3d5ee3c13de4627ff5cd9345ec5ede66a31ba41c` pairs with its disc but did
not reach gameplay. A changing picture at startup is insufficient for a
compatibility pass.

**Evidence.** Local owner-media observation on macOS arm64, 2026-12-15,
single source. The [kit layout](../specs/m92-live.md#edcd-discovery) has
no custom RBF. At b927555 with the smoke test extended to 4800 fields and
host Start corrected to libretro bit 3, dark blue and red appeared by
field 446, a red bar was visible by 985, Start at 2104 did not visibly
advance the picture, and sampled frames from 3064 through 4882 were solid
red. Sampling was asynchronous. These are capture points, not exact
transition times. No guest error code or sector trace was available.
The control kit with CartFX-HUR reached Stage 1 after the same input.

**How to settle it.** Compare successful and failing runs with the same
disc identity, BIOS region and clean save directory. Log CD command,
requested LBA, completion, CDC transfer destination and Word RAM ownership
alongside PRO bank and write-enable transitions. At the first difference
record the issuing CPU and PC. Check whether a guest write selects the red
display and what condition precedes it. Keep traces private.

**Current choice.** Use the generic PRO mapper and the documented EDCD
pairing. No title-specific timeout bypass, fabricated disc completion or
special-case renderer.
