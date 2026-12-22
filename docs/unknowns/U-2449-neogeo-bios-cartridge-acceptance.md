---
system: neogeo
component: "BIOS cartridge acceptance"
question: "Which header bytes and checks make the MVS and AES BIOS call the cartridge entry points, given that the synthetic cartridge with a `NEO-GEO` tag and entry jumps is never started?"
impact: low
impact_note: "settled for the fixture: the BIOS compares a 122-byte vendor block at the `$182` pointer; the harness fills it at run time and it stays out of the repository"
filed_from: "oracle qualification ([`neogeo_oracle.rs`](../../crates/top-content/tests/neogeo_oracle.rs), issue #831) on 2026-12-17"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2449 — What the BIOS requires of a cartridge header before it starts the game

- System — `neogeo`
- Impact — low
- Source keys and contract — oracle qualification (`crates/top-content/tests/neogeo_oracle.rs`), I-NG-ORACLE0 #831, M-NG epic

## Question

Which bytes of the cartridge header and which checks does the MVS and AES BIOS need before it calls the cartridge's entry points? The synthetic cartridge had the `NEO-GEO` tag at `$100` and entry jumps at `$122`, `$128`, `$12E` and `$134`, and the BIOS never reached them.

## Why it matters

The synthetic cartridge is meant to run on the oracle and on the core. Its program, the mailbox and the Z80 handshake have never executed on MAME, so U-2415 cannot be settled. A core that boots it today would be ahead of the oracle, and a core that copied the oracle's refusal would hide a BIOS check that real cartridges pass.

## What the references say

Observed on MAME 0.289 (one MVS BIOS, `euro`, and one AES BIOS, `asia`): neither starts the cartridge within 60 emulated seconds, while a retail set reaches its first entry at `$122` after 4.73 s with the same probe. An exploratory read watch over `$100..$2FF` showed the MVS BIOS reading `$100..$106` one byte at a time, then `$182` and `$184`, and, when the word pair at `$182` held a pointer into P, one read at that address, with no start. The fixture's `$182` is `$FF`. The watch was not repeated on the AES board and is not in the manifest. Confidence: one observation per board. No source, hardware or documentation was consulted for the content of the check.

## Oracle result 2 (I-NG-ORACLE1, 2026-12-18)

Measured on MAME 0.289 with the MVS BIOS `euro` and the AES BIOS `asia`, using read taps on the 68000 bus and the debugger trace. The private notes and scratch harness stay in the maintainer's corpus; nothing below is a byte of a BIOS or of a retail set. Confidence: observed on two boards, with the same behaviour on both for the first four items.

1. **Tag.** The BIOS compares the seven `NEO-GEO` characters at `$100`, byte by byte.
2. **Pointer.** It reads the long at `$182`. The pointer must be even.
3. **Block compare.** It compares 122 bytes (61 words) at that pointer with a block held in the BIOS's own ROM. Any difference fails the check and the boot restarts. The block is 68000 code that ends in an `RTS`. It is bit-identical in all 31 BIOS images of the private pool (MVS, AES and universal revisions), at a different offset in each, and a retail set carries the same 122 bytes at its pointer. The retail control reads it twice during start-up.
4. **Why the fixture failed.** `$182` was `$FFFFFFFF`, so the compare read past P and failed. The block is a vendor-supplied value the BIOS compares against, so by the clean-room policy and this entry's own rule it **must not be copied into the repository**.
5. **Interrupt vector.** After the check passes the BIOS calls `$122` from its vertical-blank interrupt, so vector 25 (`$64`) of the cartridge table must point at the BIOS vertical-blank entry `$C00438`. With every vector set to `fault` the first interrupt lands there before `start` runs (mailbox status `$80FF`, magic never written).
6. **AES only: region table.** The AES BIOS indexes a table of three pointers at `$116`, `$11A` and `$11E` (Japan, USA, Europe) by its region byte and copies a settings block from the one it selects. With `$FF` there it restarts forever. A 64-byte block of our own, all three pointers aimed at it, is enough. The MVS BIOS does not read this table on the way to `$122`.

Private end-to-end check (a scratch copy of the fixture with the block placed in a P hole, plus items 5 and 6; not committed, not reproducible without the BIOS): `$122` is reached after 4.309 s on the MVS board, and on both boards the mailbox reads magic `TNGC`, version 1, stage 4, status 1, replies `$5B` and `$58`. Declaring a full 1 MiB P area makes no difference. So the block, the vector and the AES table are the whole list for this cartridge.

## Decision and mechanism (owner, 2026-12-18)

The block the BIOS compares against is vendor material, so it stays BIOS-supplied and never enters the repository, `cart.s`, `expected.manifest`, an issue or a pull request. The fixture holds a zero-filled 122-byte hole at P `$10000` and the `$182` pointer to it, vector 25 set to `$C00438`, and its own region table and 64-byte settings block. Any harness that boots the fixture on a real BIOS copy writes the block from the user's BIOS image into the hole at run time, into a private copy of the P image. `tools/neogeo_oracle.py` does so: a probe run with the hole empty taps the pointer target, takes the BIOS ROM address the comparing instruction reads next and reads the block from the BIOS bus. It never uses a stored copy; it only guards the result with a SHA-1 constant. The committed fixture hash therefore does not depend on a BIOS revision (the recipe id became `synthetic-oracle1-v1` because the P bytes changed). The hole lies above the first 64 KiB, so the mailbox P sum is the same with and without the fill.

Result with the mechanism, committed in `testroms/neogeo/oracle.manifest`: the `boot` lines read `reached` for MVS (4.731 s) and AES (0.085 s), the mailbox reads status 1 at stage 4 with replies `$5B` and `$58`, and the first 20,000 instructions of the cartridge's own code are pinned by hash (private traces).

## How it could be settled

Settled for the fixture and the oracle (see above). Still open for the core: what the real system does when the compare fails, and what the system ROM check does on other revisions of the BIOS; both belong to S-NG-SYS, which boots the same fixture on a BIOS copy and must fill the hole the same way. Whether a header that carries only our own block could ever pass is not asked: the compare is exact.

## Current implementation choice

The fixture header satisfies items 1, 2, 5 and 6 with our own bytes and item 3 through the run-time fill. The oracle manifest records the fill, boot, mailbox and cartridge-trace result for both boards.
