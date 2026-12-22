---
system: a5200
component: 5200 console audio
question: "Does the GTIA speaker pin reach the 5200 audio output?"
impact: low
impact_note: a title that toggles bit 3 is either silent or clicks
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1926 — Whether `CONSOL` bit 3 is audible on a 5200

- System — `a5200`
- Impact — low — a title that toggles bit 3 is either silent or clicks
- Source keys and contract — Model 5200 Field Service Manual PDF p. 14; MAME `atari400.cpp`; Altirra 4.40 `pokey.cpp:572`; `crates/top-gtia/src/lib.rs` note 28

## Question

Does the GTIA speaker pin reach the 5200 audio output?

## Why it matters

It decides whether the board mixes the console bit into the sound stream.

## What the references say

The service manual pin list marks `S3` as not used (official), and the console has no speaker. MAME connects no sound to the bit on the 5200 (single-source). Altirra mixes it in every hardware mode (single-source).

## How it could be settled

Trace pin `S3` on both board revisions, or record the audio output of a console while a program toggles the bit.

## Current implementation choice

The chip reports bit 3; the 5200 board mixes it, following the reference emulator. The pin list suggests the opposite, so the board spec should keep the mix easy to remove.
