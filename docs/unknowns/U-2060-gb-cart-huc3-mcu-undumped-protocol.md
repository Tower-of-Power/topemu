---
system: gb
component: "HuC3 MCU protocol"
question: "What is the full behaviour of the undumped `HuC-3` 4-bit MCU (command `$2`, undocumented registers, semaphore `$D` busy timing, 4 piezo tone waveforms, unmapped modes)?"
impact: medium
impact_note: "*Pocket Family GB* 1/2 and *Robopon* rely on HuC3 RTC, alarms, IR and piezo tones."
filed_from: "[Game Boy cartridge](../../crates/top-core/src/gb/cart/mod.rs) and [cartridge resolver](../../crates/top-cart/src/gb/mod.rs) specifications (issue #762) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2060 — HuC3 undumped 4-bit MCU protocol, busy timing and speaker waveforms

- System — `gb`
- Impact — medium
- Source keys and contract — HuC1/HuC3 specification (`crates/top-core/src/gb/cart/huc.rs`), R-CART #762, M-GB epic #742

## Question

What is the complete behaviour of the undumped 4-bit microcontroller inside Hudson Soft's `HuC-3` ASIC: specifically command `$2` (observed in *Pocket Family GB2*), undocumented locations in the 256-nibble register space, exact semaphore `$D` busy cycle counts per command, piezo speaker waveforms/frequencies for the 4 tones (`$26`/`$27`/`$6E`), and reads in unmapped modes `$1–$9`/`$F`?

## Why it matters

*Pocket Family GB*, *Pocket Family GB2* and *Robopon* (Sun/Star/Moon/Comic) rely on HuC3 RTC, event alarms, IR and piezo tones; without an MCU ROM dump, edge commands and tone audio remain HLE approximations.

## What the references say

Pan Docs (`src/HuC3.md:1-166`, single-source via GBDev thread #744) documents the 256-nibble mailbox, modes `$0/$A/$B/$C/$D/$E`, commands `$1/$3/$4/$5/$6`, extended commands `$0/$1/$2/$E`, and explicitly marks command `$2` and many nibble locations unknown. SameBoy (`Core/memory.c:377-400,993-1054`) executes commands immediately on `$B` writes, omits the 256-nibble register file and tone generator, and returns `$01` on unsupported modes. mGBA (`src/gb/mbc/huc-3.c:55-156`) implements the full 256-nibble space with `$D` commit and alarm callback on `$6E`, returning `$FF` on unmapped modes. Gambatte (`huc3.cpp`) has an older incomplete model; ares (`board/huc3.cpp`) omits HuC3 RTC/IR/speaker entirely.

## How it could be settled

Decapping and dumping the internal 4-bit MCU program ROM of a `HuC-3` IC, or exhaustive black-box probing of all commands `$0–$7`, extended commands `$0–$F`, semaphore latencies and speaker output waveforms on a physical *Robopon* / *Pocket Family GB2* cartridge.

## Current implementation choice

Implement the 256-nibble MCU register file with mode `$D` semaphore commit (Pan Docs + mGBA), immediate ready after commit, minute-of-day scheduler advancement, deterministic IR transceiver in mode `$E`, and tone-trigger effect events on extended command `$6E`.

## CART2 implementation findings

The command table gives three live day nibbles, while the staging and legacy
save layouts allow four. The core uses `$13–$16` as a four-nibble day field
to preserve the full legacy day value and give all seven staging nibbles a
live counterpart. The ready semaphore completes synchronously. An enabled
event crossing produces a tone only when the tone generator is enabled.
