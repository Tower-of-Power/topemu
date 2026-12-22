---
system: md
component: "ROM loader (SMD)"
question: "Does an original copier put even bytes in the first half of each 16 KiB block?"
impact: medium
impact_note: "the other map does not produce SEGA"
---
# U-0166 — SMD lane order and copier variants

- System: `md`
- Component: ROM loader (Super Magic Drive)
- Impact: **medium** — the wrong half-to-lane map yields a header that is not `SEGA`
- Source keys: Charles MacDonald, Super Magic Drive file format (`hw-measured` by his account); Genesis-Plus-GX `deinterleave_block`; jgenesis `deinterleave_rom` (`single-source` each, and they agree with each other).

## Question

On an original copier, is the first 8 KiB of each 16 KiB block the even bytes or the odd bytes? Which split-file and save-data variants exist beyond the published header?

## Why it matters

MacDonald's page, which he says was checked on a real copier, puts the first half at even offsets and the second half at odd offsets. Genesis Plus GX and jgenesis do the opposite, and their `EA`/`SG` signature at `$0080`/`$2080` only becomes `SEGA` with that opposite map. jgenesis's own comment describes MacDonald's order while the code implements the other order. The cartridge spec follows the two emulators and records the conflict. A loader that "corrects" toward the written example will break the images those emulators accept.

## What the references say

- **MacDonald** — first 8 KiB even, second 8 KiB odd. Header bytes 0, 1, 2 and 8–10 are block count, `03`, split flag, and `AA BB 06` (`hw-measured` as claimed on that page).
- **Both emulators** — even CPU byte from the second half, odd CPU byte from the first half (`consensus` between those two sources).
- **Genesis Plus GX** also strips and deinterleaves on length alone when `$100` is not `SEGA`. jgenesis requires the signature (`single-source` difference).

## How it could be settled

Round-trip a patterned cartridge on an original Super Magic Drive. Do not store the image. Record which pattern byte lands in the first half. Repeat for a split set and for the `AA BB 07` save-data header.

## Current implementation choice

none yet (no emulation code exists in this repository; no hack is registered for this behaviour).
