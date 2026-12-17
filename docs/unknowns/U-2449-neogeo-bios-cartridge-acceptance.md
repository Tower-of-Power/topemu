<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2449 — What the BIOS requires of a cartridge header before it starts the game

- System — `neogeo`
- Impact — medium
- Source keys and contract — oracle qualification (`crates/top-content/tests/neogeo_oracle.rs`), I-NG-ORACLE0 #831, M-NG epic

## Question

Which bytes of the cartridge header and which checks does the MVS and AES BIOS need before it calls the cartridge's entry points? The synthetic cartridge has the `NEO-GEO` tag at `$100` and entry jumps at `$122`, `$128`, `$12E` and `$134`, and the BIOS never reaches them.

## Why it matters

The synthetic cartridge is meant to run on the oracle and on the core. Its program, the mailbox and the Z80 handshake have never executed on MAME, so U-2415 cannot be settled. A core that boots it today would be ahead of the oracle, and a core that copied the oracle's refusal would hide a BIOS check that real cartridges pass.

## What the references say

Observed on MAME 0.289 (one MVS BIOS, `euro`, and one AES BIOS, `asia`): neither starts the cartridge within 60 emulated seconds, while a retail set reaches its first entry at `$122` after 4.73 s with the same probe. An exploratory read watch over `$100..$2FF` showed the MVS BIOS reading `$100..$106` one byte at a time, then `$182` and `$184`, and, when the word pair at `$182` held a pointer into P, one read at that address, with no start. The fixture's `$182` is `$FF`. The watch was not repeated on the AES board and is not in the manifest. Confidence: one observation per board. No source, hardware or documentation was consulted for the content of the check.

## How it could be settled

A written specification of the header layout and of the BIOS check from sources that may be used under the clean-room policy, then a fixture header that satisfies it and a run on the oracle that reaches the mailbox with status 1. A vendor-supplied block that the BIOS compares against must not be copied into the fixture: if the check needs one, record that and decide with the owner how the fixture gets it.

## Current implementation choice

None. The fixture is unchanged. The oracle manifest records the boot probe result for both boards.
