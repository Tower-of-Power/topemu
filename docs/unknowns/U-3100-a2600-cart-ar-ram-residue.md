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

Measured in issue #1098 by the media-gated differential test (`the_real_bios_and_the_fast_load_leave_the_same_state`, real NTSC BIOS, synthesized tapes), identical for every first load and for the multi-loads that follow it:

- Page 0 of each bank is untouched by the loader: it keeps its power-on bytes.
- Pages 1–7 of each bank hold two distinct bytes, which begin `$00, $FF, $00, $FF`, the power-on test's pattern, except that page 7 of bank 1 and page 7 of bank 2 hold three distinct bytes.
- Page 7 of bank 0 holds 20 distinct bytes starting `$00`: the star field.
- A load's own pages are equal to the load.
- RIOT RAM `$9E`–`$F9` is equal to the fast load's after a first load, so the power-on test zeroes it as the note says.

Not implemented. A fast load writes only the pages of the selected load and leaves every other RAM byte as it was (seed-random after a first load, the guest's after a multi-load), so a title that reads RAM it never loaded sees the seed where the real loader leaves the pattern. The exact bytes of the pattern, the two three-valued pages and the star field are not recorded here, because the test prints distinct-byte counts and the first four bytes only. Settling this needs a dump of the six residue pages per bank from the same run.
