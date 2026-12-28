---
system: saturn
component: "CD block authentication"
question: "What does E1 report on hardware for each medium before, during and after E0, and which commands are accepted?"
impact: medium
impact_note: "boot of discs and of audio CDs"
filed_from: "[CD block](../../crates/top-cdblock/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4863 — Results of the CD block authentication commands

- **Question** — What are the result, duration and command restrictions
  with an empty drive, audio CD, ordinary data CD, ringless Saturn-format
  disc or original Saturn disc?
- **Why it matters** — The boot ROM must distinguish game launch, audio
  playback and failure. A pass flag loses distinctions between media.
- **What the references say** — Sega documents the system ID and security
  code separately (official, Disc Format Standards pp. 25–26, 30). E0/E1
  are absent from the CD function list on pp. 74–75.
  [R-10](../research/saturn/cd-block.md#authentication-result) records
  Mednafen's CR2 values of 0 at power-up or removal, 1 for an audio first
  track, 2 for unmatched data and 4 for a matching identifier. Ymir returns
  4 for CD authentication regardless of medium. Both are single-source.
  Neither settles E0 with no disc or the physical ring check.
- **How it could be settled** — On a named console and drive revision, log
  E1 before E0 and after EFLS for each case. Timestamp CMOK, CSCT and EFLS.
  In separate runs sample status, E1 and data command acceptance during
  the check. Distinguish open tray from closed and empty. Identify media
  by hash only.
- **Current implementation choice** — Follow the image model in R-10.
  The drive reads the identifier in the first data sector, separately from
  the BIOS checks of the code that follows. The data check uses the FAD
  seek model and schedules EFLS 60 clocks after delivery. The physical
  ring and the file worker polling phase remain unmeasured.
