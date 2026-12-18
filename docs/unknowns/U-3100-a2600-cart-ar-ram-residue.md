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

Implemented in issue #1098. A fast load writes only the pages of the selected load and leaves every other RAM byte as it was, so the star-field page and the first-load test residue are not modelled: after a first load those bytes come from the session seed (ADR-0020, D10), as they do at power-on, and after a multi-load they are the guest's. The media-gated differential test (`the_real_bios_and_the_fast_load_leave_the_same_state`) prints the number of cartridge RAM bytes that differ from the real loader's after each synthesised load; the page and offset ranges it implies are what this entry still needs.
