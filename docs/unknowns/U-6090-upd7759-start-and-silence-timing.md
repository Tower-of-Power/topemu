---
system: arcade
component: "NEC uPD7759 startup latency and silence timing"
question: "What determines uPD7759 startup delay from /ST to first byte fetch, /DRQ pulse width, and silence-command base duration?"
impact: high
impact_note: "Ribbit! anti-tamper sample timing check and speech pacing"
filed_from: "[Sega Mega Drive-based arcade boards hardware research](../research/md-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6090 — NEC µPD7759 startup delay, /DRQ pulse width, and silence base period

## Question

In standalone (master) mode on a real NEC µPD7759 clocked at 640 kHz, what governs the exact cycle delay between `/ST` assertion and the first ROM read / `/BUSY` transition (observed to vary from 35 to ~24,000 clocks), what are the exact cycle counts of header fetches and block-header transitions, and what is the exact clock base of the `00dddddd` silence command?

## Why it matters

System C2 *Ribbit!* (routine `@1D8D2`) measures the playback duration of sample `#A` and resets the game to round 1 if playback finishes too quickly. Inaccurate header-fetch or silence timing also shifts lip-sync and voice-queue polling across System C2, System 16B, System 18, and Sega Pico.

## What the references say

MAME `upd7759.cpp` (`7713cf7196a5f412c206117ce2c0d01320e5379f`, lines 50–53, 370–387, 495–520, `single-source`, echoed in MAME-derived FBNeo `upd7759.cpp`) uses 70 clocks plus a per-driver `m_start_delay` (`250` for *Ribbit!* in `segac2.cpp:2017`), marks block-header and nibble-count delays (`36` clocks) as `"just a guess"`, fixes `/DRQ` pulse width at `21` clocks, and sets silence duration to `1024 * ((header & 0x3f) + 1)` clocks (~1.6 ms/unit) while commenting that the exact silence base speed is unknown.

## How it could be settled

Capture `/ST`, `/RESET`, `/BUSY`, `/DRQ`, `A16–A0`, `/OE`, and `DAOUT` on a real µPD7759 at 640 kHz with a logic analyzer across cold reset, standby wake-up, back-to-back triggers, and every command opcode (`00`, `00dddddd`, `01`, `10`, `11`).

## Current implementation choice

No `top-upd7759` crate yet. Model MAME's cycle state machine as the initial baseline in `top-upd7759`, expose no title-keyed start-delay hacks without a registered hack record, and gate *Ribbit!* timing on hardware measurement.
