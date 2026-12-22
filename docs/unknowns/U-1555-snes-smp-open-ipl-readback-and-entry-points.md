---
system: snes
component: "S-SMP open IPL"
question: "Which titles or tests read/checksum $FFC0–$FFFF with CONTROL.7=1, jump into non-$FFC0 stock IPL offsets, or omit $2140 polling during upload?"
impact: medium
impact_note: "governs open-IPL qualification under Epic #651 D5."
filed_from: "[S-SMP (SPC700)](../../crates/top-spc700/src/lib.rs) and [S-DSP](../../crates/top-sdsp/src/lib.rs) specifications (issue #852) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1555 — Open-IPL qualification boundaries (readback, mid-ROM entry points, upload timing)

- System — `snes`
- Impact — medium
- Source keys and contract — S-SMP specification (`crates/top-spc700/src/lib.rs` §5), S-SNES-APU #852, M-SNES epic #651 (D5), C-SNES-APU #887

## Question

Which licensed SNES / Super Famicom titles or test ROMs (a) read or checksum bytes in `$FFC0–$FFFF` while `CONTROL.7 = 1`, (b) jump directly to an internal offset inside the stock 64-byte IPL ROM rather than `$FFC0`, or (c) omit `$2140` echo polling during upload and therefore depend on the stock IPL's exact per-byte cycle count?

## Why it matters

Per Epic #651 decision D5, TopEmu ships a clean-room open 64-byte IPL as the default for ordinary play and supports a user-supplied stock IPL as a distinct boot identity, keeping the open IPL out of Hardcore, Ranked, and Verify tiers until ADR #869 defines qualification criteria. Knowing every game-visible incompatibility determines both open-IPL design constraints and whether open IPL can ever qualify for stricter claim tiers.

## What the references say

Public documentation (Fullsnes, SNESdev Wiki, SNESLab) specifies the public `$FFC0` entry point, `SP = $EF`, `$0000–$00EF` zero-fill, `$AA`/`$BB` ready signature, `$CC` trigger, multi-block `$0000–$0001` pointer and `$F4` counter-echo protocol, and `$F5 = $00` indirect jump to `[$0000]`. Community notes also mention that a small number of commercial audio drivers jump directly into internal offsets of the stock ROM (skipping the zero-page clear loop) or read `$FFC0–$FFFF` to verify boot state. Mesen2 (`20ba206c`: `Core/SNES/Spc.h:57–122`) and ares (`f14ca405`: `ares/sfc/smp/smp.cpp:32–34`) run the stock 64-byte ROM image directly (ares loads external `ipl.rom`), so neither emulator tests an open IPL replacement.

## How it could be settled

Audit the commercial game corpus during compatibility sweeps (#971) using read/exec breakpoints on `$FFC0–$FFFF` (flagging any non-`$FFC0` entry PC, any data read from `$FFC0–$FFFF` while `CONTROL.7 = 1`, and any S-CPU upload loop that fails against the clean-room open IPL).

## Current implementation choice

Implement the clean-room open 64-byte IPL strictly from the public `$FFC0` protocol specification (`crates/top-spc700/src/lib.rs` §5.2–§5.3) as a separate boot identity from user-supplied stock IPL; exclude open IPL from Hardcore/Ranked/Verify until ADR #869 evaluates qualification evidence.
