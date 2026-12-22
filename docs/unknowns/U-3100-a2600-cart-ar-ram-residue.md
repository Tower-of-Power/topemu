---
system: a2600
component: cartridge
question: "Which Supercharger RAM bytes does the real loader leave outside the pages a load supplies (power-on test residue, star-field page)?"
impact: medium
impact_note: "A fast load that leaves different bytes lets a title that reads RAM it never loaded tell the difference."
filed_from: "Supercharger finished-load contract ([`top-a2600` cartridge specification](../../crates/top-a2600/src/cart/mod.rs), note 20, issue #1145) on 2026-12-18"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3100 — Supercharger RAM the loader leaves outside the pages a load supplies

- System — `a2600`
- Impact — medium
- Source keys and contract — Atari 2600 cartridge specification (`crates/top-a2600/src/cart/mod.rs`, note 20), M-A26 epic #317, issue #1098

## Question

After the real BIOS loader finishes, which bytes of the three 2 KiB RAM banks does a load that supplies fewer than 24 pages leave unwritten, and what values do they hold? Two sources of residue are involved. The power-on RAM test runs before a first load. Every loader entry also draws its star field in page 7 of the RAM bank that the loader maps into the lower window (bank 0).

## Why it matters

A fast load must leave the same bytes, or a title that reads RAM it never loaded sees a different value. Loads of fewer than 24 pages are legal, and `.a26` files may carry them. Software that clears RAM itself is unaffected. The first-load residue is also the only deterministic power-on RAM content the Supercharger has: without it the fast load would hand the game seed-random bytes where the real loader leaves a fixed pattern.

## What the references say

Starpath's developer notes say only that the last page of the first RAM bank gets trashed on multi-loads, because the loader uses it for the star field (note 20, \[17] "MEMORY", official, second-hand). A static reading of the NTSC BIOS agrees: each loader entry runs two short loops that write through the lower window with writes enabled and that bank mapped (medium, \[19]). The same reading shows the first-load power-on test writing every byte of pages 1–7 of each bank through the held-byte path with $00 and then $FF. A second pass with a different access pattern follows, and its final per-byte pattern was not worked out. Page 0 of each bank is not written by the test (medium, \[19]). Stella and Gopher2600 zero or randomise RAM and write only the pages of the load, so neither models the residue (high, \[5]\[7]). MAME starts RAM at its power-on state (high, \[8]).

## How it could be settled

Run the real loader once per synthesised load (media-gated, `#[ignore]`): a 24-page load as the control, then loads of 1, 12 and 23 pages. Dump the 6 KiB RAM at the first fetch of $00FA. Compare the unwritten pages for a first load and for a multi-load entered from a RAM state filled with a known pattern. The differences are the star field and the test residue. Record the page and offset ranges as constants in the test, not the bytes.

## Current implementation choice

Measured in issue #1098 by the media-gated differential test (`the_real_bios_and_the_fast_load_leave_the_same_state`, real NTSC BIOS, synthesized tapes). The test reads the six residue pages per bank at the first fetch of `$00FA`, so what it shows is the state after whatever ran since power-on. It separates a first load from a later load only in part.

**After a first load** (single-load tapes of 24 pages, 5 pages and each control mode), the pages the load does not supply hold:

- Page 0 of each bank: untouched, the power-on bytes.
- Pages 1–7 of each bank: two distinct bytes, which begin `$00, $FF, $00, $FF`, the power-on test's pattern. Page 7 of bank 1 and page 7 of bank 2 hold three distinct bytes.
- Page 7 of bank 0: 20 distinct bytes starting `$00`, the star field. On a first load it overwrites whatever the test left there.
- RIOT RAM `$9E`–`$F9`: zero, as the note says.

**After a later load** the test measured only the sum of both: tapes of three loads (IDs 0, 4, 5) start with a first load, so the state at the last handoff is the first load's residue plus whatever the later entries added. The layout is the same as above. What is not isolated: whether a later entry rewrites anything but the star-field page of bank 0 (the note says it does not), and what a later load leaves in RAM the guest wrote itself, since no case fills RAM with a known pattern before the entry. The test of "How it could be settled" has not been run.

**What the code does.** A fast load writes only the pages of the selected load and leaves every other RAM byte as it was. After a first load that is the seeded power-on RAM where the real loader leaves the pattern and the star field, so a title that reads RAM it never loaded can tell the difference. After a later load it is the guest's own RAM, which agrees with the real loader except for the star-field page of bank 0, which the real loader redraws on entry and the fast load does not. The exact bytes of the pattern, of the two three-valued pages and of the star field are not recorded here, because the test prints distinct-byte counts and the first four bytes only. Settling this needs a dump of the residue pages from the same run.
