---
system: 32x
component: "32X decode and register masks"
question: "Which apertures respond before ADEN, what are the register masks and illegal-width effects, and what do RV-hole reads return?"
impact: medium
impact_note: boot probes and strict tests read them
---
# U-0201 — 32X system decode details: apertures, masks, widths and RV holes

- System: `32x`
- Component: 32X interface ASIC address decode and register masks
- Impact: **medium** — boot probes, test ROMs and defensive homebrew read these; a wrong mask is visible to software
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

1. Which $A15100–$A1517F offsets respond before ADEN=1, and what do unmapped offsets drive?
2. What lies in the SH-2 boot-ROM window above the ROM and in other undocumented holes of CS0/CS2, including the framebuffer alias extent across CS2 (e.g. $24040000)?
3. Read/write masks of every register: DREQ control bit 1, DREQ destination bit 0 via MD writes, SEGA TV upper bits (bit 8), reserved bits, illegal byte accesses to word-only registers and CRAM.
4. What the standby changer ($4002) write does.
5. What data a 68000 CPU read of the RV=1 holes ($1070–$1073, $2070–$2073, $3070–$3073) returns for byte, word and long, and why an MD VDP DMA across the same hole reads correctly.
6. Whether an FM or RV change affects a beat that is already granted.

## Why it matters

These are the register-level facts a strict core must reproduce for Mars Check-class tests and for software that probes the adapter. The RV holes break ROM checksums on hardware.

## What the references say

- **MAR-32-R4 pp. 15–34; R8 pp. 13–33** — documented fields only; the RV holes are "not normally read when RV=1" (**TI item 12 / TB #12**, `official`).
- **jgenesis prior discussion** — word read of $1070 under RV=1 returns the next instruction word; long reads vary; an MD VDP DMA from $000400–$0013FF under RV=1 matches on the reporter's console (`hw-measured`, one console).
- **jgenesis@c00da91 `registers.rs:284-301`** — SEGA TV accepts bits 0 and 8 ("per testpico", `single-source`). **ares@1875ec6 `io-external.cpp:264-269`** — CM only. **PicoDrive@26ecb2b `memory.c:9-25`** — register-map comment with tested writable bits for some registers (`single-source`).
- **ares `bus-internal.cpp:24-28,43-61`** — framebuffer decoded across $04000000–$05FFFFFF (`single-source`); **32XDK wiki "Video"** discusses the $24040000 alias.

## How it could be settled

Walking-bit write/readback ROM from both sides, before and after ADEN, logging every offset in $A15100–$A153FF and $20004000–$200043FF (byte and word). RV hole probe: CPU byte/word/long reads with known following instruction words and prefetch patterns, compared with a VDP DMA of the same range. FM/RV toggles timed against in-flight SH-2 accesses. Record interface ASIC (315-5818 vs 5818A) per result.

## Current implementation choice

The 4e-2a RV-hole decoder floats the CPU path and preserves the native VDP
DMA select. The DMA fixture uses the reported $1070 case. The exact CPU
lane driver and data on silicon remain unknown.

4f applies the documented metadata masks on the MD side and treats the SH
metadata registers as read-only. Strict inspection reports an unsupported
FIFO width or an MD metadata write with set bits outside the documented mask.

An aligned SH longword at $4004 now issues a word access to H Count followed by a word access to DREQ control at $4006. The adjacent-word order follows the [SH bus width](../../crates/top-core/src/x32/map.rs). The electrical response for unimplemented lanes and register holes remains unknown.

## Cold-start observation from the cartridge session

A headless run of cartridge SHA-1 `9cf575feb036e2f26e78350154d5eb2fd3825325`
with the catalogued adapter firmware still displayed a solid MD field after
240 fields. An early serial-core inspection showed ADEN clear and both SH-2s
held. The cartridge writes to the COMM aperture at $A15128 before enabling
the adapter. The current decoder sends that address to the MD host while
ADEN is clear. A hardware capture of acknowledge and write strobes on this
pre-enable access would distinguish an acknowledged, ignored write from a
latched COMM write. The software observation does not establish either.

### The first incomplete cycle

On the early overseas NTSC board at revision `b30f97d`, the debugger saw
the first instruction at PC $0003F0 at MD edge 840 and the second at
$0003F6 at edge 1092. At edge 1428 the latter issued the first word of
a longword zero write to $A15128. The write never completed. At edge
2,700,000 the last instruction was still $0003F6, A4 was $FFFFFFC0,
SR was $2700, ADEN and RES were clear, and both SH-2 PCs were zero.
With ADEN clear the adapter passes this address to the host. The MD
decoder selects an open cycle with no completion edge. The retail run
therefore reaches neither the adapter ID check nor the TV-mode check.

A separate debugger run started the MD at $000400 by changing only the
reset PC in the in-memory cartridge copy. At PC $00040C the two reads at
$A130EC and $A130EE returned $4D41 and $5253. The next poll at PC $000418
read $00 from $A15101 and the branch at $00041E returned to $000418.
The adapter-control read exposes only ADEN and RES on that byte, so REN
can never become one in this implementation. Both traces describe the
emulator (`single-source`).

Sega's required initial program performs that longword clear before
checking the ID, then waits for REN before enabling the adapter. Both
word beats of the clear must complete and a powered, ready adapter must
eventually report REN=1 (`official`). The zero write supplies no readback
test. Whether a pre-enable write latches in COMM and when REN first rises
remain unmeasured. [Initial program, MAR-32-R4 p. 96](https://sega.manymanuals.com/internal-hard-drives/32x/manual-49907/96)
and [adapter control, p. 21](https://sega.manymanuals.com/internal-hard-drives/32x/manual-49907/21).

To distinguish the COMM outcomes, baseline both words in a control run,
write distinct nonzero words at $A15128 and $A1512A before ADEN in the
test run, then set ADEN from work RAM with RES held low and read both
words. Repeat with complementary values and capture /DTACK and the
write strobes for each beat. Measure REN independently across cold
power-on, recording the interface ASIC and board revision (see
[U-0205](U-0205-x32-reset-domain-retention.md)).

The model no longer depends on that measurement. The [32X register
specification](../../crates/top-core/src/x32/map.rs) (**Before ADEN**) adopts
the behaviour shared by ares, jgenesis and PicoDrive (`consensus`): REN reads
1 from the first access, and all eight COMM words are readable and writable
before ADEN. This replaced [HACK-0018](../hacks/HACK-0018-x32-pre-enable-comm.md)
and [HACK-0019](../hacks/HACK-0019-x32-reset-enable.md). Three questions stay
open for hardware: whether the COMM value is retained across ADEN, when REN
rises after power-on and each reset, and which other register offsets answer
before ADEN. ares and jgenesis decode the whole aperture at that point; the
current implementation passes the remaining offsets to the host.

After the cold-start behaviour allowed reset release, the master on cartridge
SHA-1 `9cf575feb036e2f26e78350154d5eb2fd3825325` passed the checksum stage.
At field 600 the MD polled COMM0 at PC $88080E and the master at $06002160
read $FFFFFFFF (open bus) from $20004020. The slave polled the same address
from its boot ROM. The previous decoder rejected SH longwords at the eight
COMM word ports. The service diagram and SH7604 bus specification establish
the two physical word accesses independently of this emulator observation.
