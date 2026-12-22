---
system: mcd
component: "Gate array level-4 vector"
question: "Do H-INT byte writes update one lane, and is the `$FFFF` at `$70` forced or boot-ROM data?"
impact: medium
impact_note: "every Main level-4 handler address"
---
# U-0222 — Mega CD H-INT byte writes and the high word at $70

- System: `mcd`
- Component: Gate array level-4 vector
- Impact: **medium** — every Main level-4 handler address
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

What does a byte write to B+`$70` / `$71` and to each byte of `$A12006` store, and is the `$FFFF` high word a gate-array constant or the boot ROM's own word at `$70`?

## Why it matters

Software that writes the vector as two bytes will land in a different handler if the core duplicates the byte, updates one lane, or ignores the even address. A core that always forces `$FFFF` will disagree with a boot ROM whose `$70` word is not `$FFFF`, if the hardware is in fact returning ROM data.

## What the references say

- **Mega-CD Hardware Manual p. 58** (`official`) — The CPU reads `$70` and `$72`. The vector uses the high half from `$70` and the low half from the `$A12006` latch. The latch resets to all ones. The page does not say the gate array replaces the high half.
- **K `test_std.c:927–942`** (`single-source`, test expectation) — After word writes `$1234` and `$ABCD`, the test expects the boot-window longword to read `$FFFF1234` and `$FFFFabcd`. It expects both to survive diagnostic init. The test uses the ordinary boot ROM and does not write the vector as bytes.
- **J `bus.rs:392–396`** — A byte write is copied into both halves of the latch, and reads of `$70`/`$71` return `$FFFF`.
- **A `io-external.cpp:127–130`** — Register writes update the low 16 bits. Reset sets the 32-bit value to all ones.
- **G `scd.c:1801–1803`, `mem68k.c:1267–1270`** — Hard reset stores `$FFFF` into the boot image at `$70` and `$72`. Later word writes store the latch at image `$72`.
- **PicoDrive `memory.c:235–241`** — Byte writes update `$72` and `$73` in the boot image separately. The high word is whatever the image holds.

## How it could be settled

Byte-write half: a test ROM writes distinct values to even `$A12006` and odd `$A12007` and reads the longword back. That fits a cartridge or disc test. High-word half: the same test cannot replace the CD boot ROM. Settling "forced constant versus ROM data" needs a socketed boot ROM, or a logic analyser on the boot-ROM chip select during the vector read. Queue the byte writes on the ordinary lab ROM and the high word on the socket/analyser pass.

## Current implementation choice

The low latch is implemented (`$A12006` word writes update the latch; reads at
`B + $72` return the latch). Under the non-strict H1 Mode 1 profile
(`msu-md-physical-nonstrict-v1`), reads at `B + $70` return the mapped BIOS
high word at offset `$70` without forcing `$FFFF` or mutating the immutable
BIOS buffer; this is a documented-composition model choice, not a new hardware
measurement. Strict mode stops before effect on `B + $70`/`$71` reads
(`mod.rs::main_effect`, `Unknown::VectorLane`), and byte writes to `$A12006`
stop (`gate.rs::register`, `Unknown::VectorLane`) in both strict and non-strict
modes.

K's test expects the ordinary boot ROM to return `$FFFF` followed by the latch
(`test_std.c`, single-source). A trace with a distinguishable ROM word would
identify which chip drives the high word. U-0222 stays open.
