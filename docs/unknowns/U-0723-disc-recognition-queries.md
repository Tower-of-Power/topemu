---
system: ngcd
component: "Disc recognition"
question: "Which disc signal drives report 7, what do the extra protection command bytes request, and what is the failure code?"
impact: high
impact_note: "Protection On"
filed_from: "Neo Geo CD drive and media spec (the NGCD drive spec (`crates/top-core/src/ngcd/drive.rs`), crates/top-core/src/ngcd/drive.rs) on 2026-12-11"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0723 — disc recognition queries

- **Question** — Which disc signal drives report 7 and what do the extra protection command bytes request? What is the correct failure code when the signal is missing?
- **Why it matters** — Protection On needs a hardware-derived recognition response. Compatibility overrides can allow boot or mask a title-specific distinction.
- **What the references say** — `ref: geolith@b165a0d:src/geo_cd.c:474-480,617-625` returns fixed recognition and status-only extra replies (single-source (Geolith)). `ref: fbneo@c6e0c69:src/burn/drv/neogeo/neo_run.cpp:2857-2875` uses an extra title-specific value (single-source (FBNeo)). `ref: neocd_libretro@b1e04c7:src/cdromcontroller.cpp:171-179,309-322` reports candidate codes without a native derivation (single-source (NeoCD)).
- **How it could be settled** — Trace CDZ serial responses on originals, authored homebrew and CD-R reproductions with the same layout. Capture lead-in Q, sector reads and firmware state transitions.
- **Current implementation choice** — Use Geolith fixed recognition only under Off compatibility. On retains available evidence and returns provisional zero payload and an evidence diagnostic when a supported result is unavailable.

## Test design

Status: queued in the [hardware lab queue](HARDWARE-LAB-QUEUE.md#neo-geo-cd-ngcd). No console is available to the project, so issue
#270 stays open until a capture exists.

**Setup.** Use a stock CDZ. Record the PCB and controller markings and the
SHA-1 of the system ROM. Probe the drive command and reply lines with their
strobes, plus drive reset. Add the decoder interrupt as a time reference.

**Discs.** Use an original protected pressing, a CD-R written from a raw image
of that pressing with the same track layout, an authored homebrew CD-R with one
data track, and an audio CD. Record the track-1 hash of each data disc.

**Cases.** Capture from power-on, and again from lid close, until the firmware
starts loading or returns to the CD player. Repeat each case five times. Repeat
the original pressing with the lid opened before the recognition request.

**What to read.** Log every report 7 request with its reply packet, its position
relative to the lead-in and first data reads, and any further protection command
bytes with their replies. Compare the replies across the four discs.

**Decision.** If the reply follows the pressing and not the layout, the signal is
physical: Protection On then needs that evidence from the media. If the CD-R
gives the same reply as the original, generic recognition is drive behaviour,
and the recognition path of [HACK-0026](../hacks/HACK-0026-ngcd-protection-bypass.md) can become the model. The reply to a rejected
disc replaces the provisional zero payload.

See the NGCD drive spec (`crates/top-core/src/ngcd/drive.rs`) for the behaviour contract and pinned references.
