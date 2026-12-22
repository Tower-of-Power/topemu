---
system: md
component: "Miracle Piano"
question: "What is the original Genesis cable's reply line and complete wire exchange?"
impact: low
impact_note: one teaching cartridge
filed_from: "MD keyboard survey on 2026-12-11"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0597 — Genesis Miracle Piano cable and instrument replies

- **Question** — Which controller pin carries response data on the original
  Genesis cable, and what are the complete bit strobes, clock timing and
  instrument-identification replies?
- **Why it matters** — *The Miracle Piano Teaching System* uses a dedicated
  instrument on port 2.
- **What the references say** — The [Genesis manual](https://pianoeducation.org/SEGA%20Miracle%20User%20Guide.pdf#page=15)
  identifies the port (official). The [published cable table](https://www.pianoeducation.org/pnompcab.html)
  reports TR clock, TH latch and D0 data (single-source). [NESdev](https://www.nesdev.org/wiki/Miracle_Piano)
  describes the instrument's synchronous MIDI mode from a related platform.
  [MiSTer Genesis](https://github.com/MiSTer-devel/Genesis_MiSTer/blob/adc0c42cfb1fa5d484cc8566767f7d68982bc44a/Genesis.sv#L1150)
  and [GenX](https://github.com/GamesExObscura/GenX/blob/dafe6fcc6e694c6b4180f464972fe229b58d1393/src/genesis/miracle_piano.cpp)
  provide starter behavior for the Genesis software. Physical wiring and
  emulation conveniences need to be distinguished.
- **How it could be settled** — Verify connector continuity on an original
  cable. Record port direction, clock and reply bits during startup, self
  test, note and sustain events. Compare them with the public models and
  validate a lesson on the Genesis software.
- **Current implementation choice** — Separate musical peripheral. No
  keyboard substitution or hack.
