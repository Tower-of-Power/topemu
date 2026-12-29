---
system: arcade
component: "Mega Play shared RAM and three-CPU synchronization"
question: "How do IC3, IC36, IC37, and the MD EXP port synchronize the 68000, MD Z80, and BIOS Z80, and why do BIOS Ver. 2 and two games fail in MAME?"
impact: high
impact_note: "BIOS Ver. 2 bootability and Bio-Hazard Battle / Shinobi III stability"
filed_from: "[Sega Mega Drive-based arcade boards hardware research](../research/md-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6103 — Mega Play shared RAM arbitration, EXP port handshake, BIOS Ver. 2, and softlocks

## Question

What are the exact memory sizes, bus arbitration rules, and byte/word lane behaviors of shared `IC3` (`$6800–$77FF`), `IC36` (`$A02000–$A03FFF` on 68000 / `$2000–$3FFF` on MD Z80 / banked on BIOS Z80), and `IC37` on Mega Play? How does the MD EXP port (`$A10006–$A10007`, including `TH` bit 6) handshake with `CXD1095` #1/#2, and what missing hardware mechanism causes Mega Play BIOS Ver. 2 (`epr-a15294.ic2`) to fail to boot and *Bio-Hazard Battle* / *Shinobi III* to softlock?

## Why it matters

Inter-CPU communication between the BIOS Z80 and the 68000 governs credit transfer, Start forwarding, game-over detection, and continue prompts. Incomplete shared-RAM and EXP-port modeling leaves BIOS Ver. 2 unbootable and causes softlocks on coin-up or continue in commercial titles.

## What the references say

MAME `megaplay.cpp` (`7713cf7196a5f412c206117ce2c0d01320e5379f`, lines 26–30, 424–545, 728–732, 917–973, 1018–1022, `single-source`) explicitly notes that inter-CPU communication is not fully understood, leaves a `TODO` on EXP port `TH` bit 6 output, uses a 6000 Hz `maximum_quantum` for CPU sync, models 68000 word writes to `$A02000–$A03FFF` as writing only MSB to `IC36`, and marks BIOS Ver. 2 (verified against a second working PCB) non-booting and `mp_bio` / `mp_shnb3` `MACHINE_NOT_WORKING` due to softlocks.

## How it could be settled

Disassemble BIOS Ver. 1 and Ver. 2 startup and EXP-port routines alongside trace logs of `IC36`, `IC37`, `$A10006–$A10007`, and `TH` pin transitions on a live Mega Play board (including *Bio-Hazard Battle* continue and *Shinobi III* intro coin-up).

## Current implementation choice

No driver yet. Implement exact byte/word lane handling for `IC36` and raw pin-level EXP port hooks on `top-io`, targeting Ver. 1 BIOS first while keeping Ver. 2, `mp_bio`, and `mp_shnb3` unverified until the missing handshake is resolved.
