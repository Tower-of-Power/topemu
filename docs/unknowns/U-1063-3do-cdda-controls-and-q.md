---
system: tdo
component: "CD-DA and Q"
question: "What are the original direct playback controls, gain behavior, and Q framing and index transitions?"
impact: medium
impact_note: "CD player and music"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1063 — direct CD-DA controls and subcode Q

- **Question** — Which mechanisms support direct play, pause/resume, stop and stereo volume commands, and what are their gain curves, subcode Q reply shape and position at gap and index boundaries?
- **Why it matters** — These details affect CD players, mixed-mode media and debugger reports for Q and the current track. Digital extraction and the guest mixer also need independent coverage.
- **What the references say** — The [FZ-1 Technical Guide](https://3dodev.com/_media/documentation/manuals/panasonic_fz-1_-_technical_guide_us.pdf) confirms a digital audio path (official). The [drive survey](https://3dodev.com/documentation/hardware/opera/cdrom#commands) labels the pause form tentatively and describes volume bytes and untagged Sub-Q. Opera simulates a playback position and returns a tagged Q response. MAME routes direct audio separately and leaves Q unimplemented (single-source for each). See drive note 6.
- **How it could be settled** — Blocked on hardware. Use an authored mixed-mode disc with distinct audio tones, pre-index positions and more than one index. Capture command/status traffic and digital audio across play, pause, resume, stop, gain changes and Q queries.
- **Current implementation choice** — Spec only. Use normal digital extraction and the pinned Opera baseline for the implemented command/position surface. Treat tentative MEI pause and gain semantics as unqualified.
