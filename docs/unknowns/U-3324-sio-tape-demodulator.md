---
system: a8
component: "Tape demodulator delay and jitter"
question: "How does the recorder turn tape signal into DATA IN?"
impact: resolved
impact_note: "retired: hardware out of scope since 2026-12-23"
filed_from: "Atari 8-bit SIO, disk drive and cassette specification (issue #1811) on 2026-12-22"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3324 — Recorder demodulator response

Retired: the Atari 8-bit computers left the product; the XEGS console does not have this hardware.

**Question** — What delay, noise floor and speed variation does the 410/1010 demodulator have between tape signal and DATA IN?

**Why it matters** — Tape loaders measure the baud rate from DATA IN, and protected tapes use tricks on the signal.

**What the references say** — References are numbered in the SIO specification. Altirra 4.40 uses a 16-sample window with 10/6 hysteresis, adds pseudo-random sample jitter, and hands bytes to its POKEY model from a second rate-dependent decoder (single-source, `cassette.cpp:1066-1095`, `1746-1766`).

**How it could be settled** — Capture DATA IN against the played tape signal on a real recorder.

**Current implementation choice** — The window and hysteresis of the header, no jitter, constant tape speed. The recorder only drives the line and POKEY frames the bytes.
