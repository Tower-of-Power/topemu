# Saturn cartridge census (R-12)

CART-01 routes one A-bus slot to the part selected by the host. A probe
reports what the part exposes. It cannot select the part, since both data
ROMs and an empty slot read as `FFh`. The two ROM images use the same
hardware model (consensus, M1, Y1–Y2). The slot and its part have separate
[device paths](../../adr/0056-saturn-family.md#3-identity). The
console's 32 KiB backup RAM belongs to the board ([plan D10](plan.md#decisions)).

## Slot map

Addresses below are physical, hexadecimal and inclusive. CS0 covers
`0200_0000–03FF_FFFF` and CS1 covers `0400_0000–04FF_FFFF`. The SH-2
cache-through byte read at `$24FFFFFF` selects `04FF_FFFF`, the low byte
of the last CS1 word (official address decode, S1–S2, probe per row,
M1–M3 and Y1–Y4). A dash means no response from that part.

| Part and usable size | ID byte | CS0 | CS1 | Persistent image | Confidence and evidence |
|---|---|---|---|---|---|
| Empty slot | `FF` | — | — | None | consensus M1, Y1–Y2 |
| Extended RAM, 1 MiB | `5A` | 512 KiB at each of `0240_0000` and `0260_0000`, read/write | ID only | None | consensus M2, Y1, Y3 for bases and ID. Extra mirrors below |
| Extended RAM, 4 MiB | `5C` | `0240_0000–027F_FFFF`, contiguous read/write | ID only | None | consensus M2, Y1, Y3 |
| Data ROM, 2 MiB | `FF` | Read-only from `0200_0000`, repeats every 2 MiB throughout CS0 | — | None | consensus M1, Y1–Y2 |
| Backup RAM, 512 KiB | `21` | — | Odd bytes from `0400_0001`, repeats every 1 MiB, ID overlay | 1024 × 512 bytes | consensus for ID, capacity and format M3, Y4–Y5. Decode follows M3 |
| Backup RAM, 1 MiB | `22` | — | Same, period 2 MiB | 2048 × 512 bytes | single-source Y4–Y5, CS1 rule below |
| Backup RAM, 2 MiB | `23` | — | Same, period 4 MiB | 4096 × 512 bytes | single-source Y4–Y5, CS1 rule below |
| Backup RAM, 4 MiB | `24` | — | Same, period 8 MiB | 4096 × 1024 bytes | single-source Y4–Y5, CS1 rule below |

The contract follows [plan D1](plan.md#decisions) and the
[confidence rules](../../process/CLEAN-ROOM.md#confidence-levels).
The following differences matter for bus tests.

- **ID width.** For extended and backup RAM, use `00xx` at `04FF_FFFE`,
  where `xx` is the ID. Ymir gives `FFxx`. Neither changes the ID on a
  write. A read with neither half driven gives `FFFF_FFFF` in the reference
  A-bus path, even if the last CPU transfer was zero. Keep that case
  distinct from the board's general last-data fallback (single-source
  Mednafen M1–M4, compare Y1 and B1). Physical undriven levels and mirror
  extents remain [U-4801](../../unknowns/U-4801-saturn-unmapped-and-mirrors.md).
- **1 MiB mirrors.** Each 512 KiB bank repeats four times in its own
  2 MiB window. A write at `0240_0000` is visible at `0248_0000`,
  `0250_0000` and `0258_0000`, leaving `0260_0000` independent. Ymir
  only decodes the first MiB of each window, leaving `025x_xxxx` and
  `027x_xxxx` open (single-source Mednafen M2, compare Y3).
- **Backup lanes.** Use the CS1 decode of the 512 KiB reference board
  for all four sizes, scaling the repeat period with capacity. This is
  a design choice for the larger three. Mednafen models only `21`.
  Ymir passes both selects to the same backup memory, also aliasing it
  into CS0 (M3, Y1, Y4). Logical byte *i* lives at `0400_0001 + 2i`.
  Ordinary word reads give `FF` above the stored byte. Only odd byte
  stores change RAM. A byte store at `04FF_FFFF` reaches the last cell
  through a mirror, but a read there still returns the ID. Ymir also
  accepts even byte stores and the low byte of a word store (single-source
  Mednafen M3–M4, compare Y1, Y4). See
  [U-4870](../../unknowns/U-4870-saturn-backup-cartridge-writes.md).

## Bus width and waits

Use the board's 16-bit A-bus path for all rows, with both lanes for RAM
expansion and ROM. A CPU read fetches the two halves of the aligned long
word, high half first, even for an ID byte. A long store takes two halves,
a byte or word store one. Preserve the byte lane when dispatching writes
(single-source Mednafen M4, B1). Thus a long read at `04FF_FFFC` with
the 4 MiB expansion gives `FFFF_005C`.

ASR0 at `05FE_00B0` controls CS0 in bits 31–16 and CS1 in bits 15–0
(official S1). For a CPU access, number the selected half from bit 0.
The board charges system clocks as follows (single-source Mednafen M4,
B1). A part contributes no additional fixed delay.

- First half and each non-burst half take 5 clocks plus the wait count
  in bits 7–4 and one extra clock if bit 13 (read) or 14 (write) is set.
- With bits 3–2 nonzero, the second half takes 2 clocks plus bits 11–8.
  Read prefetch (bit 15) overrides both halves at 2 clocks each.
- With a zero setting, an ID read therefore costs 10 clocks and a byte
  store costs 5. Ymir instead assigns fixed access costs (Y6). Actual
  timing, including prefetch, remains
  [U-4804](../../unknowns/U-4804-saturn-bus-access-times.md).

## Backup image and directory

For CART-02 persist one byte per cell in increasing order, exactly the
capacity in the table. Preserve unallocated bytes. Exclude bus padding,
aliases and the ID overlay. Mednafen writes this payload inside a gzip
stream (`.bcr`, M3). Ymir also accepts a double-length image with `FF`
at each even offset and the cells at odd offsets (Y5). These are host
containers. An individual save occupies blocks within the payload.

Block numbers start at zero. On format, fill block 0 with consecutive
copies of the 16 ASCII characters `BackUpRam Format` and zero the rest.
Block 1 stays reserved. The first possible save begins at block 2, offset
`0400` for 512-byte blocks or `0800` for 1024-byte blocks (consensus
M3, Y5 for the 512 KiB format, single-source Y5 for the other sizes and
allocation rules).

Offsets below are packed bytes from the start of a save's first block.
Multi-byte numbers are big-endian (single-source Y5).

| Offset | Bytes | Meaning | Confidence |
|---|---:|---|---|
| `00–03` | 4 | Bit 7 of the first byte marks a live start. The next three bytes are zero. Deletion clears the flag | single-source Y5 |
| `04–0E` | 11 | Filename, zero-padded if short | single-source Y5 |
| `0F` | 1 | Language code | single-source Y5 |
| `10–19` | 10 | Comment, zero-padded if short | single-source Y5 |
| `1A–1D` | 4 | Minutes since 1980-01-01 | single-source Y5 |
| `1E–21` | 4 | Payload length in bytes, excluding metadata and block numbers | single-source Y5 |
| `22…` | Variable | 16-bit continuation block numbers in order, then a zero word, then payload | single-source Y5 |

The first block is implicit. If the list or payload crosses a boundary,
resume at offset `04` of the next listed block. A one-block save starts
its data at `24` and fits 476 bytes in a 512-byte block. With one
continuation the data starts at `26` and the second block contributes
508 bytes (derived from Y5).

## Other boards

| Part | Probe and mapping | Save format | Confidence and scope |
|---|---|---|---|
| Action Replay 4M Plus | `FF5C` throughout CS1. CS0 has 4 MiB RAM as above, 256 KiB flash repeated twice at `0200_0000–0207_FFFF`, all ones at `0208_0000–020F_FFFF` and auxiliary reads at `0300_0000–03FF_FFFF` | Separate 256 KiB flash image (`.arp`, big-endian words in gzip) | single-source M5, unfinished model. The same low ID as 4 MiB RAM does not imply the same board |
| Mednafen 16 MiB CS1 RAM option | Read/write throughout CS1. The probe reads the last RAM byte, with no fixed ID | None | single-source M6, outside [CART-01–05](plan.md#cart-and-pad) |
| Pseudo Saturn / Kai | Firmware for several boot cartridges. Use the installed board's mapping and ID | Board-dependent | single-source P1. No separate CART type |
| NetLink and Japanese modems | Deferred with modem support | Outside CART-01–05 | [Plan scope](plan.md#goal-and-scope), M5 |

## References

- **S1** Sega, *SCU User's Manual*, ST-097-R5-072694, pp. 4, 6 (map)
  and 162 (ASR0). See also `crates/top-scu/src/lib.rs:44,206–208`.
- **S2** Hitachi, *SH7604 Hardware Manual*, ADE-602-085C, §8.4,
  cache-through space. See `crates/top-sh7604/src/cache.rs:10–15` and
  `crates/top-saturn/src/map.rs:132–147`.
- **B1** TopEmu, `crates/top-saturn/src/bus.rs:90–93,138–166,194–201,229–230,276–292`.

[Mednafen 1.32.1](https://mednafen.github.io/releases/files/mednafen-1.32.1.tar.xz),
source archive SHA-256
`de7eb94ab66212ae7758376524368a8ab208234b33796625ca630547dbc83832`.
Paths below start in `src/ss/`.

- **M1** `cart.cpp:42–53,98–113,133–165`, `cart/rom.cpp:28–48`,
  `scu.inc:1170–1182`.
- **M2** `cart/extram.cpp:27–69,71–95`.
- **M3** `cart/backup.cpp:28–56,67–73,97–114`, `ss.cpp:1912–1965,2326–2333`.
- **M4** `scu.inc:1010–1058,1148–1199`.
- **M5** `cart/ar4mp.cpp:37–67,84–90,126–158`, `ss.cpp:1940–1965,2326–2333`.
- **M6** `cart/cs1ram.cpp:29–45,56–80`, `ss.cpp:2326–2333`.

[Ymir at e12c8689a1fb8d85d679315abc815a6add9fd310](https://github.com/StrikerX3/Ymir/tree/e12c8689a1fb8d85d679315abc815a6add9fd310/libs/ymir-core).
Paths below start in `libs/ymir-core/`.

- **Y1** `src/ymir/hw/scu/scu.cpp:91–108,521–574`.
- **Y2** `include/ymir/hw/cart/cart_impl_none.hpp:9–20`,
  `include/ymir/hw/cart/cart_impl_rom.hpp:11–32`,
  `include/ymir/hw/cart/rom_cart_defs.hpp:9`, `src/ymir/db/rom_cart_db.cpp:7–15`.
- **Y3** `include/ymir/hw/cart/cart_impl_dram.hpp:14–36,41–73,94–122`.
- **Y4** `src/ymir/hw/cart/cart_impl_bup.cpp:9–26`,
  `include/ymir/hw/cart/cart_impl_bup.hpp:12–35`,
  `src/ymir/sys/backup_ram.cpp:12–28,190–208,730–775`.
- **Y5** `src/ymir/sys/backup_ram.cpp:12–28,54–79,245–288,419–473,502–512,536–574,580–608,624–711,730–787`,
  `include/ymir/sys/backup_ram_defs.hpp:13–35`.
- **Y6** `src/ymir/sys/saturn.cpp:744–756`.

**P1** [Pseudo Saturn Kai](https://ppcenter.webou.net/pskai/), supported
devices for the 6.545 flasher and FAQ on compatible boot cartridges.
