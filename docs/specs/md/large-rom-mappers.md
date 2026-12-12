<!-- SPDX-License-Identifier: MPL-2.0 -->
# Mega Drive large-ROM mappers: PicoDrive compatibility and hardware boundaries

Research date: 2026-12-09. Status: behavior specification with owner selection decision, 2026-12-09.
No owner image was inspected. Complements [board-profiles.md](board-profiles.md);
§6 records the compatibility contract, including the partial-bank amendment
that still requires implementation after reference 604.
The report that `RoadRash_v1.0.1` loads in PicoDrive is an owner observation,
not identification of a cartridge PCB or proof that all banks execute correctly.

## 1. Evidence and confidence

Every source observation below is `single-source` unless explicitly marked
otherwise. Vendor manuals are `official` for that vendor's device, following
the convention in board-profiles.md; that label does not make them Sega specs.
Arithmetic capacities follow the cited bank count and size. Proposed project
policy in §6 is labeled as such and is not a hardware claim. No source code,
ROM data, or translated implementation is included.

Pinned references (line ranges refer to these revisions):

| Key | Source | Confidence |
|---|---|---|
| P | [PicoDrive](https://github.com/notaz/picodrive/tree/91a378c503e3ae7fa1966b19b55b18f234b98f60), commit `91a378c503e3ae7fa1966b19b55b18f234b98f60`, 2026-11-22. Both notaz and irixxxx remote HEADs resolved to this commit during research | `single-source`, implementation observation |
| B | [BlastEm libretro fork](https://github.com/libretro/blastem/tree/1935a96634f89ff43ee43bcdbeb1d7257c70afdb), commit `1935a96634f89ff43ee43bcdbeb1d7257c70afdb` | `single-source`, independent implementation observation |
| PL | PicoDrive’s pinned [libpicofe submodule](https://github.com/notaz/libpicofe/blob/2e219085fb151870a96ec4c5da26c65c28ad6753/linux/plat.c), commit `2e219085fb151870a96ec4c5da26c65c28ad6753` | `single-source`, Linux allocation path |
| G | [Genesis Plus GX](https://github.com/ekeeke/Genesis-Plus-GX/tree/2499cd3e3d1d8b7d0130d8b2825adb4cc608b2c0), commit `2499cd3e3d1d8b7d0130d8b2825adb4cc608b2c0` | `single-source`, independent implementation observation |
| K | Krikzz, [PRO Extended-SSF specification](https://github.com/krikzz/mega-ed-pub/blob/80708bec1c89813458ec02b6b364363addb8269d/extended-ssf.md), commit `80708bec1c89813458ec02b6b364363addb8269d`, lines 1–51 | `official`, vendor documentation |
| X | Krikzz, [X-series Extended-SSF v2](https://krikzz.com/pub/support/mega-everdrive/x3x5x7/dev/extended_ssf-v2.txt), dated 2014-09-22, sections Extensions / Mapper control; inspected 2026-12-09 | `official`, vendor documentation |
| F | Krikzz, [SSF-FS README](https://github.com/krikzz/mega-ed-pub/blob/80708bec1c89813458ec02b6b364363addb8269d/ssf-fs/README.md), same commit as K, sections How it works / Operating modes / API / Limitations / Compatibility | `official` for library contract, not silicon measurements |
| L | Krikzz, `ref: mega-ed-pub@80708bec1c89813458ec02b6b364363addb8269d:ssf-fs/ssf-fs.c:5-13,30-85,153-159,230-237` ([source](https://github.com/krikzz/mega-ed-pub/blob/80708bec1c89813458ec02b6b364363addb8269d/ssf-fs/ssf-fs.c)) | `single-source`, guest library behavior |
| D | Terraonion, *MEGA SD DEV MANUAL REV.2*, PDF pp. 8–9, [vendor-authored attachment](https://github.com/ekeeke/Genesis-Plus-GX/files/11311641/MegaSD_DEV_Manual.pdf), SHA-1 `232584e40d586cfc4485cd95726a4f42ac3bf947`; same D as [megasd-mdplus.md](megasd-mdplus.md) | `official`, vendor documentation |
| S | Sega *Genesis Technical Bulletin #20*, `315-5779`, source S2 in [board-profiles.md §7](board-profiles.md#7-claims-citations-and-confidence) | `official`, existing project hardware baseline (not newly measured here) |

## 2. Exactly what PicoDrive does

### Loading and selection

P has **no explicit 32 MiB rejection** in its cartridge loader. It allocates
resident storage based on the input length, rounded to a power of two and at
least 512 KiB alignment for MD, plus execution-protection padding. Allocation
failure is reported. Lengths and allocation arithmetic use signed `int` in
these paths: this is not an unlimited-size or overflow-safe contract, and no
portable maximum file size can be inferred from it. Its mapper's addressable
extent is separate from the ability to load bytes. (`ref:
PicoDrive@91a378c503e3ae7fa1966b19b55b18f234b98f60:pico/cart.c:713-822`,
`single-source`.)

Configuration matching can select other boards first. The supplied config
selects the same SSF2 implementation for a `SEGA SSF` prefix at `$100`
(including `SEGA SSF2`) and for an international title beginning
`SUPER STREET FIGHTER2 The New Challengers`; the latter disables SRAM.
Otherwise, **size > 4 MiB**, with no previously detected cartridge hardware,
selects that SSF2 implementation. There is no separate > 32 MiB selection
branch or Road Rash-specific mapper in these selection paths. ROM-end header
values do not control this size fallback. (`ref:
PicoDrive@91a378c503e3ae7fa1966b19b55b18f234b98f60:pico/carthw.cfg:116-130`;
`pico/cart.c:1070-1105,1149-1150,1292-1328`, `single-source`.)

### Registers and bank extent

The following table describes P, **not an extension to Sega's hardware spec**.
All rows: `ref: PicoDrive@91a378c503e3ae7fa1966b19b55b18f234b98f60:pico/carthw/carthw.c:15-103`
and `pico/memory.c:1163-1189`, `single-source`.

| Access | Effect |
|---|---|
| Odd byte `$A130F3, F5, F7, F9, FB, FD, FF` | Select 512 KiB physical bank for logical slot 1, 2, 3, 4, 5, 6, 7 respectively |
| Logical slot `n` | CPU range `n × $80000` through `(n+1) × $80000 - 1`; physical bank `b` starts at file offset `b × $80000` |
| `$A130F1` byte / `$A130F0` word | Ordinary SRAM control, low data bits D0 mapped and D1 read-only state; does not remap slot 0 |
| Other even byte addresses in `$A130F0–FF` | No bank selection; pass through ordinary I/O |
| Word writes at even `$A130F2–FE` | Forward the **whole word value** into the bank-selection path, not explicitly masked to its low byte |
| Reset of mapper bookkeeping on startup | Banks recorded as 0–7; slot 0 remains fixed; initialization of actual memory map is described below |
| Missing physical bank (bank start at or beyond loaded length) | Reject write, retain previous bank and mapping; no modulo wrap and no forced open-bus mapping |

For **byte writes**, all eight bank bits participate: banks 0–255 cover
128 MiB of backing storage. In particular bank 64 reaches offset `$02000000`,
so > 32 MiB can work without a new mapper selection. Sega's six-bit mask is
absent. There is no PRO P/W protection, writable-ROM enable, swappable slot 0,
or bank-31 SRAM special meaning in this implementation. (P carthw.c:35–65,
89–103, `single-source`; capacity arithmetic.)

**Do not generalize the 128 MiB figure to word writes.** P accepts a full word
before calculating a 32-bit bank offset, while its retained bank array is
only eight bits per slot. A valid bank ≥ 256 can therefore be mapped but its
recorded identity is truncated, and save/load replays that truncated identity.
The shift also cannot represent arbitrarily large offsets. This is inconsistent
implementation behavior, not evidence for a 16-bit hardware mapper or a
reliable 32 GiB PicoDrive capacity. No synthetic execution verified this path.
(P carthw.c:15–22,27–31,35–79, `single-source`; arithmetic inference.)

### Initial map, unmapped space and SRAM caveats

P initially maps resident ROM linearly from CPU `$000000` to the lesser of
its length rounded to the memory-map bank size and `$A00000` (10 MiB).
Consequently `$400000–$9FFFFF` can still expose backing ROM independently
of the seven switchable slots below `$400000`. It does **not** make a
> 32 MiB file linearly addressable on the 24-bit CPU bus. Other device mappings
then occupy their normal ranges. (P `pico/memory.c:1266-1326`, `single-source`.)

### Partial final bank: loader padding is observable

P accepts a partial final bank: the check is on the bank's **start**, not its
end. A successful write maps the entire 512 KiB window, including backing
allocation beyond the input. Missing banks retain the old mapping.
(P `pico/carthw/carthw.c:15–22,35–57`, `single-source`.)

For an ordinary binary MD input of `len` bytes (not an SMD wrapper), distinguish
three extents. P rounds its reported loaded length to `R = ceil(len / 4) × 4`.
It allocates the next power of two covering R, aligned to at least 512 KiB,
and adds four more bytes if fewer than four bytes remain after R. This does
**not** pad the source file on disk or report the allocation size as ROM size.
(P `pico/cart.c:713–740,744–820`, `single-source`.)

On the inspected Linux path, the allocation is anonymous, zero-initialized
memory (PL `linux/plat.c:192–228`, `single-source`). Thus the input-to-R gap
and the allocation tail start as `$00`, with no `$FF` fill or ROM mirroring.
However, insertion writes an execution guard at R: in guest byte order,
`$60 $00 $FF $FE`. Those four bytes are observable through a selected partial
bank wherever they lie within its window; later padding remains zero. For
example, an input ending two bytes before a 512 KiB boundary rounds R to that
boundary: the two missing bytes in the last bank are zero, while the guard
is outside that bank. The next bank is still rejected because its start is
at R. Since R and the bank boundary are both four-byte aligned, the guard
either fits in that bank or begins beyond it. This is an emulator
crash-protection artifact, not cartridge data or electrical open
bus. (P `pico/cart.c:758–762,797–807,826–835`; carthw.c:15–22,50–57;
PL above, `single-source`, address arithmetic inference; no runtime probe.)

Addresses genuinely left unmapped use zero below `$400000` and P's simulated
floating-bus response above it. This is separate from allocated ROM padding.
(P `pico/memory.c:199–223,1271–1283`, `single-source`.)
The project contract in §6 adopts acceptance and zero fill, **deliberately
omitting P's injected execution guard and four-byte logical-length rounding**.
It does not claim byte-exact PicoDrive tail compatibility.

P parses `RA` range/EEPROM declarations and otherwise supplies a default
`$200000–$203FFF` save range. SRAM callbacks overlay ROM reads during initial
mapping. Their ROM fallback uses the CPU address directly. A subsequent SSF
bank write replaces read handlers for its whole slot with direct ROM mapping,
including any overlapped SRAM read handler; write handlers are not replaced.
Thus SRAM and banking can interact differently depending on access order.
This is not a sound model to copy into `top-cart`. Although P records D1 in
its control state, the inspected C SRAM write handlers check mapped status
and do not enforce D1. (P `pico/cart.c:1297-1335`;
`pico/memory.c:924-1015,1163-1189,1286-1296`;
carthw.c:50–57, `single-source`, C handler scope only.)

## 3. What real hardware the names describe

All rows use 512 KiB banks. The hardware models below are **distinct** from
P's unmasked fixed-slot-0 implementation. Evidence/confidence applies to the
whole row, including SRAM and protection details.

| Profile | Detection and capacity | Registers and protection | Save interaction | Evidence |
|---|---|---|---|---|
| Sega standard SSF / `315-5779` | Physical board; loader policy recognizes `SEGA SSF` or eligible large images; six bits, 64 banks = 32 MiB | Slot 0 fixed; odd `$A130F3–FF` slots 1–7; `$A130F1` SRAM control D0 enable / D1 protect | Ordinary parallel SRAM aperture, not special physical bank 31 | S / board-profiles.md §3.1, `official` for hardware; header/size rules are project policy |
| Mega EverDrive PRO Extended-SSF | `SEGA SSF` at `$100`; five bits, 32 banks = 16 MiB addressable memory | Word-only write-only `$A130F0–FE`, slots 0–7; CTRL0 P D15 must be set, W D13 enables memory writes, L D12 LED, C D11 swaps cartridge and CD address spaces | Physical bank 31 is backup RAM (512 KiB); leaves 31 ROM banks, 15.5 MiB | K lines 1–51, `official` |
| Mega EverDrive X7/X-series v2 | `SEGA SSF`; text says 16 or 32 Mbyte depending on chip, but published register diagram exposes only five bank bits (16 MiB) | Word register layout `$A130F0–FE`; CTRL0 P D15, X D14 32X mode, W D13 write enable, L D12 LED; other slots use D4–D0 | Banks 30–31 reserved by OS; upper 256 KiB of bank 31 battery SRAM | X Extensions / Mapper control, `official`; unresolved 32 MiB claim U-0535 |
| MegaSD Enhanced SSF2 Rev.2 | `SEGA SSF2` at `$100`; four bits, 16 banks = 8 MiB | `$A130F0` byte P D7 and W D5; `$A130F1` slot 0 requires P; odd F3–FD slots 1–6; FF slot 7 plus special-bank D7; F0/F1 may be one word write | FF=`$80`: 16 KiB odd-byte NV-SRAM; FF=`$81`: PCM interface; W required for writes to both | D pp. 8–9, `official` |

MegaSD's separate `SEGA MEGASD` mode is a **4 MiB flat ROM + CD Mode 1**
profile; `$A130FF = $57` enables ROM writes and saves use 8 KiB CD backup RAM.
It is not the documented solution for a > 32 MiB image. Later undocumented
MegaSD firmware behavior remains U-0018; Rev.2 cannot establish its capacity.
(D p. 8, `official`; [board-profiles.md §3.2](board-profiles.md#32-terraonion-megasd-reference-behaviour-and-reconciliation-with-cartridgemd), `unknown` for later behavior.)

### SSF-FS is guest software, not a larger resident hardware decoder

F documents PRO SD-backed logical ROM: banks 0–15 are permanently resident
in PSRAM0; higher logical banks are cached in fourteen PSRAM1 banks (7 MiB),
with least-recently-used eviction excluding mapped banks. The library detects
its environment, falls back to ordinary SSF-style register switching on
emulators, and falls back to `$A130F1` bit 0 plus the `$200000` save area there.
On EverDrive it uses extended bank-31 backup RAM. F calls logical file size
virtually unlimited, but explicitly leaves emulator capacity to the emulator.
(F How it works / Operating modes / Compatibility, `official` library contract.)

The library API takes a 16-bit logical bank number. In its standard emulator
path, the inspected library emits a **word bank write** to `$A130F0 + 2×slot`,
with no six-bit truncation in the library. It probes writable memory in slot 0
to choose the save method. This gives concrete software evidence for wider
bank values; the API's arithmetic span (65,536 × 512 KiB = 32 GiB) is **not**
a claim that PicoDrive or any physical cart supports that entire span.
(L, `single-source`; F API, `official` for argument type.)

Therefore P's > 32 MiB behavior resembles the **emulator fallback of SSF-FS**,
with an unmasked SSF bank index. Real PRO can serve logical files larger than
resident memory by running SSF-FS's file/cache protocol. P does not emulate
that protocol merely by accepting a large image. No inspected hardware manual
specifies P's exact combination of eight-bit bank writes, fixed slot 0,
10 MiB initial linear decode and retain-old-bank out-of-range behavior.
(P §2, K/X/D, F/L above, `single-source` comparison;
physical equivalence `unknown`, U-0535.)

## 4. Independent comparison: Genesis Plus GX

These are observations of G at its pinned revision, not corrections to vendor
specs. All rows are `single-source` and cite `ref:
Genesis-Plus-GX@2499cd3e3d1d8b7d0130d8b2825adb4cc608b2c0:` plus the paths below.

| Aspect | G behavior and divergence from P | Locator |
|---|---|---|
| File capacity | Compile-time `MAXROMSIZE`; default 10 MiB, common libretro targets 32 MiB, some 16 MiB; Wii 15 MiB. The libretro file loader rejects larger input. This reference does not establish > 32 MiB support | `core/loadrom.h:43-45`; `Makefile.libretro:57,118,134,525`; `Makefile.wii:33`; `libretro/libretro.c:350-360` |
| Bank index | 512 KiB remap masked by rounded image-size mask, rather than P's missing-bank rejection; padded tail is `$FF` | `core/cart_hw/md_cart.c:321-350,1301-1315` |
| `SEGA SSF` | Chooses generic 512 KiB mapper including slot 0; differs from P's fixed slot 0 and ordinary SRAM control at F1 | `core/cart_hw/md_cart.c:546-552,1301-1327` |
| Header ordering | The `SEGA SSF` substring test precedes `SEGA SSF2`; it also matches `SEGA SSF2`, shadowing the subsequent MegaSD branch in this revision. Do not copy this ordering | `core/cart_hw/md_cart.c:546-558` |
| Title exceptions | Demons of Asteborg, Astebros, Daemon Claw, Real Bout Fatal Fury Genesis Lite force default SSF+SRAM handling ahead of the marker match; Super Street Fighter II selects fixed-slot-0 variant by domestic title | `core/cart_hw/md_cart.c:538-575` |
| Default SRAM coexistence | Default TIME handler dispatches addresses above F1 to banks, F0/F1 to Sega SRAM handler; marker path bypasses that split | `core/cart_hw/md_cart.c:2287-2308`; `core/mem68k.c:967-970,1310-1313` |

Agreement on bank granularity does not resolve index width, out-of-range
policy, slot 0, or SRAM behavior. No `consensus` hardware claim is made from
these divergent references. (P/G cited above.)

### Independent comparison: BlastEm

B's ordinary binary loader starts with a zeroed 512 KiB allocation, doubles
with zeroed allocations as required and retains the actual byte count. There
is no complete-bank refusal on this path and no execution guard appended
there. Before ROM database lookup, non-power-of-two images may have the
third quarter copied into the last quarter of the next
power-of-two extent (when the input ends at or before the three-quarter
point). Thus B combines zero allocation padding with a specific two-chip
mirroring heuristic; it is not an all-`$FF` tail contract. (`ref:
BlastEm@1935a96634f89ff43ee43bcdbeb1d7257c70afdb:system.c:267–295`;
`romdb.c:1405–1417`, `single-source`.)

B selects its MED-v2 profile for `SEGA SSF`, or the Sega mapper for certain
images over 4 MiB whose header end is at most 4 MiB. Bank writes mask against
16 MiB for MED-v2 or the next power-of-two image extent for the Sega mapper,
rather than P's missing-bank retention. The marker profile can swap slot 0
and has protection semantics. This is a divergence, not independent support
for the bounded `SsfWide8` profile. The task explicitly chooses P as the
compatibility reference for §6; B remains the general MD reference. (`ref:
BlastEm@1935a96634f89ff43ee43bcdbeb1d7257c70afdb:romdb.c:261–302`;
`sega_mapper.c:329–380`, `single-source`.)

## 5. Missing owner-image evidence and unknowns

Collect **metadata only**, after normalizing any SMD/interleaved wrapper:

- Actual byte length and normalized SHA-1; do not identify by filename.
- System field `$100–$10F`, preserving exact bytes and padding: distinguish
  `SEGA SSF`, `SEGA SSF2`, `SEGA MEGASD`, and ordinary Sega strings.
- Domestic `$120–$14F` and international `$150–$17F` titles; product/revision
  `$180–$18D`; header checksum `$18E–$18F` for matching verified metadata.
- Big-endian ROM start/end `$1A0–$1A7`; compare inclusive declared extent
  with actual size rather than trusting it as an allocation or mapper command.
- Save declaration `$1B0–$1BB` (`RA`/`FL`, type/lane, start/end), and any
  supplied explicit board manifest or author documentation.
- Locally trace bank-port writes: byte vs word, largest bank, slot 0/P/W
  use, ROM-write probe, SRAM access and any EverDrive file-I/O activity.
  Record address/value observations, not game code or memory dumps.

This checklist is a **project investigation procedure**, using the header
layout already specified in [cartridge.md](cartridge.md), not a claim that a
header proves physical wiring. Size/marker cannot distinguish the competing
contracts above. The owner's exact mapping remains
[U-0534](../../unknowns/U-0534-md-owner-large-image-mapper.md).
Wider indices, padding/bounds and the X-series capacity contradiction remain
[U-0535](../../unknowns/U-0535-md-wide-ssf-capacity-and-bounds.md), extending
[U-0018](../../unknowns/U-0018-md-large-rom-banking-save-fallback.md).

## 6. SsfWide8 implementation contract (partial-bank amendment)

This is project compatibility policy, based on `single-source: PicoDrive`
observations in §2. reference 604 implemented the complete-bank subset; this amendment
accepts partial final banks. It is not a Mega EverDrive PRO hardware model.

### Extent, reads and bank writes

- Keep `Mapper::Ssf` as Sega's six-bit board. `Mapper::SsfWide8` has a fixed
  slot 0 and seven switchable 512 KiB windows in the normal 4 MiB aperture.
  Preserve physical bank 31 as ROM. Do not copy P's extra 10 MiB initial map.
- Let `len` be the actual normalized image byte length, before any backing
  padding, and `bank_size = 512 KiB`. For an otherwise valid nonempty image,
  `bank_count = ceil(len / bank_size)` (1–256); the final bank may be partial.
  Use checked arithmetic and retain the **unmodified** image length and content
  identity. No header-end value, allocation rounding or padding changes them.
- For a valid selected bank `b`, physical offset is `b × bank_size + offset`
  where `0 <= offset < bank_size`. Below `len`, return the original byte.
  At or above `len`, return **driven `$00` on the addressed byte lane** to the
  end of that bank. This applies to CPU reads and other cartridge ROM read
  consumers. A word read assembles its two bytes with the usual big-endian
  lanes; a word crossing EOF can contain one image byte and one zero byte.
  SRAM overlays retain their independent priority below.
- Zero fill is the explicit project choice derived from P's Linux allocation
  padding, with B's initially zeroed allocation as comparison. It is neither
  `$FF`, modulo mirroring nor open bus. Do **not** inject P's `$6000FFFE`
  execution guard. Do not round the logical length to four bytes. These are
  intentional divergences from P, as are the aperture and SRAM rules. Tests
  must label the reference basis `single-source` and the guard omission as
  project policy; no hardware fill-byte claim is made.
- Physical zero padding to `bank_count × bank_size` is optional: checked reads
  that synthesize zero are equivalent. Do not rewrite the user's file or hash
  padded backing as the input. No power-of-two allocation is required here.
- Byte values 0–255 and word values 0–255 select a bank iff `b < bank_count`.
  This includes the partial final bank. Missing-bank writes retain the old
  selection, with no modulo wrap or open-bus mapping. Any nonzero word high
  byte names an absent bank in this bounded profile and retains the mapping.
  Slot 0 remains fixed; even-byte non-selection and ordinary F1 save control
  remain unchanged. P's bank-start check is the basis (§2); using true `len`
  rather than R does not change bank count at 512 KiB boundaries.
- Reset selects bank n in slot n when present; for explicit small images,
  slots whose initial bank is absent select bank 0. This last fallback is
  project policy ensuring every live selection meets the restore invariant.

### Selection and refusal contract

Explicit/revision and catalog profiles win. Existing known-board header rules
(`T-5740`, MegaSD) retain priority and their capacity refusals. Otherwise,
**all images over 32 MiB and up to and including 128 MiB auto-select
`SsfWide8`**, whether bank-aligned or partial, including `SEGA SSF`.
Exactly 32 MiB keeps existing selection. No filename or title exception is
used. This owner-approved automatic policy is not hardware identification
and does not resolve U-0534.

The board chip says: “Wide SSF mapper, compatibility profile. Not verified on
hardware.” The Cartridge board menu offers `ssf-wide8` explicitly. Explicit
selection also accepts otherwise valid nonempty images at or below 32 MiB,
including partial banks; 32 MiB is an **automatic threshold**, not a minimum
capacity for this profile. Such a choice must not produce “more than 32 MiB”
or a large-image refusal merely because the image is small or unaligned.
Ordinary malformed-image errors remain applicable.

For an otherwise unidentified image **over 128 MiB**, introduce a distinct
refusal reason `WideSsfCapacityExceeded` (rather than reusing
`NeedsBoardProfile(LargeImage)`, whose existing text says “more than 32 MiB”).
Use the same capacity reason when an explicit `ssf-wide8` choice exceeds
128 MiB. Its complete player-facing sentence is:

> This ROM exceeds the 128 MiB capacity of the Wide SSF compatibility mapper.

This reason describes the actual failed bound. Do not offer `ssf-wide8` as a
successful remedy for it, truncate the image or compute a wrapped bank count.
Known boards and verified explicit profiles retain their own capacity errors;
this amendment does not impose a new global cap on unrelated board models.

### SRAM and savestates

Compose standard SRAM independently of bank translation. Ordinary F1 save
control must not select slot 0 or writable ROM. SRAM enabled/protected
behavior and ROM fallback continue through remaps, preserving save geometry
and byte lanes. Do not duplicate P's callback-replacement behavior. Keep the
separate EverDrive and MegaSD board types for their own hardware semantics.

On 32X, `SsfWide8` is an emulator-only board with PicoDrive as its reference.
With ADEN=1 and RV=0, 68000 accesses in the native `$200000–$203FFF` window
can still reach the cartridge's declared standard odd-lane parallel SRAM
while bit 0 of `$A130F1` is set. Word accesses strobe SRAM on the low byte.
The high byte floats. The cartridge's declared address bounds and write
protection still apply. The adapter's standard ROM window rules apply
throughout, including when SRAM is disabled, and all other boards follow the
[standard 32X address decode](../32x/system.md#address-decoding-and-boot).
Confidence: **single-source (PicoDrive), emulator-only board**.
Ref: PicoDrive@`b6c2681fdb3be60febf61cdb935fb628519ba586`
`pico/memory.c:924–944,971–991,1286–1297` and
`pico/32x/memory.c:2381–2408`, as recorded in the
Road Rash research.

Serialize all selected banks and save controls; retain checked arithmetic
and immutable backing identity. On restore, derive `bank_count` from the
current image's original normalized length, not serialized padding or a
serialized count. Validate identity, profile, length/capacity and controls as
usual, **require slot 0 = 0, and reject every bank index `>= bank_count`**
(including indices below 256). Reject invalid state before modifying the live
cartridge; do not clamp, mask, modulo-wrap or silently retain live selections.
The partial final bank (`bank_count - 1`) is valid. Compare in a type that can
represent count 256: bank 255 is valid at 128 MiB. Regenerate zero fill from
length after restore; it is not mutable state or extra ROM content.

Hardware measurement and owner-image runtime acceptance remain outstanding.
Synthetic tests establish this bounded contract, not physical flashcart
behavior or exact PicoDrive compatibility.

### Implementer checklist — synthetic tests to write

- Stamp original synthetic banks at both ends; exercise all seven windows
  with byte and word selection of banks 0, 7, 8, 31, 32, 63, 64, 127 and 255.
  Verify bank 64 differs from 0, banks 31/32 remain ROM, slot 0 is fixed,
  even-byte writes do not select, and nonzero word high bytes retain mapping.
- Use lengths `32 MiB + 1`, `32 MiB + 2`, `32 MiB + 3`,
  `32 MiB + bank_size - 1`, and `128 MiB - 1`. Select the partial bank;
  verify its first and last actual bytes, every tail byte (including where P
  would inject its guard), and the last byte of the window. Check a word
  spanning EOF, both byte lanes and a word entirely in padding. Confirm no
  input byte is lost or mirrored, and input length/hash stay unchanged.
- For each partial fixture, check `ceil(len / bank_size)` and selection of
  `bank_count - 1`; selecting `bank_count` retains the old mapping. Repeat
  with a complete image to catch off-by-one errors. Check direct ROM read
  consumers as well as CPU reads and SRAM-disabled fallback into the tail.
- Verify F1 SRAM enable/protect, lanes, save persistence across slot-4 remaps,
  and disabled ROM fallback, retaining existing save geometry.
- Round-trip snapshots with bank 64, the partial final bank and bank 255 at
  128 MiB. Reject altered banks equal to count and greater than count,
  nonzero slot 0, wrong image identity and incompatible profile without live
  mutation. Test explicit small images' reset selections and restore bounds.
- Test automatic selection at exactly 32 MiB, 32 MiB + 1, exactly 128 MiB,
  and 128 MiB + 1; over-cap refusal uses `WideSsfCapacityExceeded` and the
  exact sentence above. Test explicit `ssf-wide8` on small aligned and partial
  images: success has no “more than 32 MiB” text. Explicit over-cap choices
  use the capacity reason. Preserve catalog/revision priority and unchanged
  MegaSD/PRO selection/refusals. No filename/title branch is permitted.
- Generate fixtures from original data in temporary storage and delete them
  within the test. No real ROM is needed or permitted in the repository.
