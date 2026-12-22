---
system: md
component: "Wide SSF capacity, word indices and missing-bank semantics"
question: "Is there a hardware-backed or stable community contract for SSF indices above 63? What are the word-write width, partial-bank fill, missing-bank response, reset map and SRAM priority? How should the X-series manual's 32 Mbyte claim be reconciled with its five-bit register diagram?"
impact: unrated
---
# U-0535 — Wide SSF capacity, word indices and missing-bank semantics

- System/component: `md` / large-ROM mapper
- Status: open for hardware/wider-index questions; partial-bank compatibility
  contract implemented, 2026-12-09

## Question

Is there a hardware-backed or stable community contract for SSF indices above
63? What are the word-write width, partial-bank fill, missing-bank response,
reset map and SRAM priority? How should the X-series manual's 32 Mbyte claim
be reconciled with its five-bit register diagram?

## Why it matters

Emulator acceptance of large homebrew can depend on behavior absent from the
Sega six-bit mapper, and source behavior can be inconsistent across snapshots.
A guessed width or modulo policy could silently select the wrong content.

## What the references say

See [cartridge mappers](../../crates/top-cart/src/mapper.rs), pinned sources:

- P carthw.c:15–103 (`single-source`): eight-bit byte writes, full-word offset
  calculation, eight-bit saved bank state, absent-bank rejection. Words above
  255 therefore have inconsistent live vs restored state. Initial linear
  mapping and SRAM callback effects differ from the standard banked aperture.
- P cart.c:713–820,826–835 and its pinned libpicofe Linux allocator
  (`2e219085fb151870a96ec4c5da26c65c28ad6753:linux/plat.c:192–228`,
  `single-source`): four-byte loaded-length rounding, power-of-two allocation
  with at least 512 KiB alignment and execution padding; anonymous memory is
  zeroed. Insertion writes guest bytes `$60 $00 $FF $FE` at the rounded end.
  The partial bank is selectable; its tail sees zeros except for any visible
  guard bytes. The source file is not padded on disk. This settles the
  inspected Linux emulator behavior, not hardware fill.
- B (`1935a96634f89ff43ee43bcdbeb1d7257c70afdb:system.c:267–295`;
  `romdb.c:1405–1417`; `sega_mapper.c:329–380`, `single-source`): accepts
  unaligned input into zeroed storage, applies a two-chip mirroring heuristic
  to part of the power-of-two tail and masks bank offsets instead of retaining
  missing-bank selections. The marker selects a different MED-v2 profile.
- G md_cart.c:321–350,1301–1327 (`single-source`): rounded-size masking and
  `$FF` padding instead of rejection; configurable compiled capacity.
- K/X/D (`official` for vendor devices): PRO 16 MiB, MegaSD Rev.2 8 MiB;
  X text says 16 or 32 Mbyte but publishes only five bank bits.
- F/L (`official` API / `single-source` source observation): SSF-FS exposes a
  16-bit logical bank argument and emulator word-write fallback, but does not
  establish a working 32 GiB resident emulator or physical decoder.

No hardware measurements or independent agreement resolving these differences
were found in the inspected sources. Allocation padding is not a hardware
fill-byte specification.

## How it could be settled

Author clarification or published mapper documentation; synthetic indexed-bank
ROM run on named flashcart/firmware and emulators, testing banks 63/64,
255/256, absent banks, partial tails, slot 0, SRAM overlap and save/load.
Capture bus responses on hardware rather than inferring them from an emulator.

## Current implementation choice

`Mapper::Ssf` remains six bits. reference 604 introduced the complete-bank subset.
The implemented amendment in [cartridge mappers](../../crates/top-cart/src/mapper.rs)
accepts partial banks, counts `ceil(len / 512 KiB)`,
zero-fills reads beyond the actual image within a valid selected bank, retains
mapping on absent-bank writes, and rejects restored indices `>= bank_count`.
It deliberately omits PicoDrive's injected execution guard and four-byte
logical-length rounding. The fixed slot 0, 4 MiB aperture and independent
standard SRAM remain intentional divergences from PicoDrive.

Automatic selection covers otherwise unidentified images over 32 MiB through
128 MiB, aligned or not; explicit selection also permits otherwise valid
nonempty smaller images. Over-cap images have their own
`WideSsfCapacityExceeded` reason and player-facing sentence in §6, rather
than an inaccurate >32 MiB explanation. No filename/title exception is used.
Synthetic tests cover the contract; the source observations remain
`single-source` and do not establish hardware behavior.

The partial-bank compatibility contract is now implementable and is not
blocked by hardware uncertainty. The remaining unknowns are physical fill
and driven lanes, wider word indices/capacities, exact initial decode/SRAM
priority on hardware, and the X-series manual contradiction. No hardware
measurements resolving those were found in the pinned PicoDrive, Genesis
Plus GX, BlastEm and vendor references inspected here.
