---
system: msm6295
component: MSM6295 commands and playback
question: "How does the MSM6295 handle out-of-spec commands and changes to SS or ROM banking during playback?"
impact: low
impact_note: "Nonstandard sound drivers and mid-sample switching"
filed_from: "[MSM6295 specification](../../crates/top-msm6295/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6295 — MSM6295 command and playback edges

## Question

Does any voice win a multi-bit start? What happens on a busy voice, phrase zero,
a reversed address pair or attenuation 9–15? Does the part read the ROM again
for a low nibble, and what happens to a partial sample period when SS changes?

## Why it matters

Drivers that stray outside the documented command set may lose a sound, play
one too many or poll busy for the wrong duration. Switching banks or rates in
the middle of a byte could change a sample.

## What the references say

OKI Semiconductor, [MSM6295](https://www.datasheetarchive.com/datasheet/MSM6295/OKI-Semiconductor?term=msm6295&version=1)
(official), pp. 65–69 and 73, gives fixed SS rates, phrases 1–127, one-hot
starts, nine gains, and a stop-to-restart interval. It gives no priority for
multiple starts, response to invalid parameters, live SS transition rule or
bank-switch contract. The exact internal gain rounding is also unspecified.

## How it could be settled

Drive a QFP part with a synthetic constant-level passage and a second distinct
phrase. Vary one command field at a time and capture I0–I3 and DAO. Toggle SS
at successive clock offsets and switch the ROM data between nibble times while
recording A0–A17 and the output.

## Current implementation choice

Consume a complete start pair, ignore zero, non-one-hot masks, busy targets
and reversed bounds. Reserved attenuation codes advance silently. Read through
the board on every nibble. A change of SS begins a full new period. The gain
fractions and timing precision are documented in the chip header.
