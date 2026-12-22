---
system: mcd
component: "Backup RAM and backup cartridge"
question: "What does internal backup drive on the high byte, and how do cart ID mirrors, absence and power-on protect read?"
impact: medium
impact_note: "save data and unused-byte reads"
---
# U-0223 — Mega CD backup RAM high lane and cartridge decode

- System: `mcd`
- Component: Internal backup RAM and backup cartridge
- Impact: **medium** — save data and any software that reads the unused byte
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

What does the internal backup RAM drive on the high byte? For a backup cartridge, how far does the capacity ID mirror, what does an absent cartridge return, what does a read of the write-enable bit return, and is the cartridge writable at power-on before software sets that bit?

## Why it matters

G returns ones on the internal high byte and J returns zeroes. A word read that software shifts will see different data. The ID mirror decides whether a Mode 1 probe at `$500001` sees the cartridge. An absent-cart value that looks like a valid ID, or a write-enable that powers up set, corrupts or ignores saves.

## What the references say

- **Mega-CD Hardware Manual p. 15** (`official`) — Internal backup is 8 KiB on odd addresses in `$FE0000–$FE3FFF`. `$FE4000–$FEFFFF` is reserved, and the image may be displayed. The page does not define the high byte.
- **K `test_std.c:1278–1304`** (`hw-measured`) — Even-byte writes leave the low byte unchanged. Odd-byte writes change it. Four 16 KiB blocks inside the 64 KiB window alias to the base. The high-byte check in that file is commented out, with a note that the expected value was not seen on the Model 1 under test.
- **K `test_std.c:89–149`** (`hw-measured`) — Capacity ID `0..6` means `8192 × 2^ID` bytes. Data uses odd addresses from `$600001`. Bit 0 at `$700001` enables writes.
- **G `scd.c:399–425` and `cd_cart.c`** — High byte of internal backup reads as ones. The ID is mirrored through `$5FFFFF`.
- **J `bus.rs:223–280,721–729`** — High byte of internal backup reads as zero. The ID mirror stops at `$4FFFFF`. Data uses a 256 KiB address mask rather than the capacity modulus for every access.

## How it could be settled

Read every even address in `$FE0000–$FEFFFF` on MCD1 and MCD2 and record the high byte, with the battery installed and removed. For the cartridge, sweep `$400001–$5FFFFF` with a known ID, read `$700001`, attempt a write before setting the enable bit, and repeat with the cartridge absent. Power-cycle between the protect checks. Queue the lane capture and the cartridge sweep together.

## Current implementation choice

none yet (no emulation code exists in this repository; no hack is registered for this behaviour).
