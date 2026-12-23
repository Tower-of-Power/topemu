---
system: mcd
component: "RF5C164 PCM"
question: "How does the RF5C164 differ internally from its documented relative the RF5C68A: address width, DAC width, and loop-end edge cases?"
impact: medium
impact_note: "PCM glitches trace to loop and width edges"
---
# U-0022 — RF5C164 internals versus the RF5C68A datasheet

- System: `mcd`
- Component: RF5C164 PCM
- Impact: **medium** — PCM glitches trace to loop and width edges
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

How does the RF5C164 differ internally from its documented relative the RF5C68A: address width, DAC width, and loop-end edge cases?

## Why it matters

The RF5C164 has no located datasheet; emulation leans on the sibling RF5C68A. Known-bugs RF5C164 records (first-sample skip, high-rate loop inaccuracy, PAL sync) sit exactly on the undocumented edges.

## What the references say

- **docs/research/docs-census.md, §12 and §5.14, §11 item 8** — `partial`: RF5C68A datasheet held, RF5C164 datasheet never located; SpritesMind t=3293 discusses DAC width.
- **docs/research/known-bugs.md, rows CD-033/CD-034/CD-042/CD-043** — sample-enable skip, loop inaccuracy above a rate threshold, historical PCM misses, PAL mix-buffer glitch (`single-source`; CD-043 reporter compared hardware recording, `hw-measured` element).
- **docs/research/test-rom-census.md, §2.3/§6 gap 3** — MDFourier sweeps cover linear response only; register-level PCM behaviour beyond that has no suite (`unknown`).

## How it could be settled

Document route: owner-acquire the RF5C164 datasheet (docs-census §11 item 8). In parallel, a self-measuring PCM ROM (E1.7): sweep loop-end addresses, rates and enable timing; store register-readback and timing results in backup RAM and keep the audio capture for MDFourier-style comparison on MCD1/MCD2 hardware.

## Current implementation choice

`crates/top-audio/src/rf5c164.rs` implements the PCM contract in `crates/top-core/src/mcd/pcm.rs`: enabled channels advance once per frame while global sound is on, and the loop-marker rules follow the reference implementations. No RF5C68A difference is modelled, and no hack is registered.
