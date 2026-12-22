---
system: gb
component: "Super Game Boy boot"
question: "What are the header-dependent CPU cut and SNES host acceptance/reset times?"
impact: medium
impact_note: affects packet and host alignment
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2047 — SGB boot packet timing and host handover

- System — `gb`
- Impact — medium
- Source keys and contract — [R-BOOT #766](https://github.com/Tower-of-Power/topemu/issues/766), [SGB oracle boundary](../../firmware/gb-boot/README.md#official-boot-sequence)

## Question

For a fixed cartridge header, what are the exact SGB/SGB2 packet straddle
times, LCD line/dot and full divider phase at the first cartridge fetch?
On each SNES host revision, what is the delay from packet completion to
acceptance or reset?

## Why it matters

The header changes the durations of the JOYP pulses, so a timing fixture
that uses only a single DIV byte can miss a difference. GB-only handover
does not establish that the SNES host accepted the cartridge.

## What the references say

Pan Docs (`728441ad`, `Power_Up_Sequence.md:49–62`) and the independent
SGB annotations (`e10154ee`, `src/sgb.asm:66–172`) explain the
bit-dependent timing and four VBlank waits after each packet. Whichboot
(`137c95da`, `README.md:174–204`) publishes a range and treats the
exact phase as a function of the header. Mooneye's `boot_div-S`
(`31510e12`, `acceptance/boot_div-S.s`) tests the phase under one
fixed header checksum pair. The existing SameBoy tester oracle uses the
built-in host model.

## How it could be settled

Use a passive trace of JOYP, LCD sync and CPU reset on SGB and SGB2.
Vary the header bit count, including global checksum bytes, with paired
valid and invalid headers. Record clock/phase separately for the SNES
host and the cartridge CPU.

## Current implementation choice

Execute the GB firmware and follow the existing SGB host reference for
host-side validation. Compare timings by fixed header and host profile.
