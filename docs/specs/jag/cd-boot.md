<!-- SPDX-License-Identifier: MPL-2.0 -->
This spec is a staging document for #791, cut J6. No module implements it: the behaviour belongs to
the Jaguar CD expansion ROM. It belongs in the header of an open CD ROM and is removed from here by
the pull request that adds that source. The call list itself is in [`cd_bios.rs`](../../../crates/top-core/src/jag/cd_bios.rs)
and is not repeated.

# Spec — jag/cd-boot: from the console ROM to the first instruction of a disc

Behaviour spec written under the clean-room policy
([CLEAN-ROOM.md](../../process/CLEAN-ROOM.md)). It covers how the console ROM starts the CD
expansion ROM, what a disc finds installed, and the machine state in which its boot track is entered.

- System / chip: `jag` / CD expansion ROM, 68000 side
- Status: J7 and J8 are implemented in [firmware/jag-open-cd](../../../firmware/jag-open-cd/README.md) and embedded in `crates/top-core/src/jag/open_cd.rs` (issue #2338). Host firmware-class selection (`Expansion`) is a separate follow-up.
- Provenance: the author read original vendor source \[2\] \[3\] \[4\], one emulator \[5\], and a short part
  of the installed CD boot code as disassembly. Whoever read them may also write
  the CD ROM, and copies nothing from \[2\] to \[5\]. The implementer needs this file, the
  [cartridge hand-over spec](cartridge-handoff.md), the call list, and the
  [Butch specification](../../../crates/top-butch/src/lib.rs).

## How the values were obtained

*Read* and *observed* mean what they mean in the cartridge hand-over spec. Both CD ROMs ran inside \[5\]
with a write log and with that emulator's own CD boot shortcuts turned off. The disc was synthetic. Nothing was
measured on a console.

| CD ROM | Size | CRC32 | SHA-1 |
|---|---|---|---|
| Retail | 256 KiB | `687068D5` | `73883e7a6e9b132452436f7ab1aeaeb0776428e5` |
| Developer | 256 KiB | `55A0669C` | `d61b7b5912118f114ef00cf44966a5ef62e455a5` |

- **Retail** ran from the console ROM to its own display program. It authenticates discs
  (official, \[1\] p. 7) and did not get past that with a synthetic one, so its last stage was not executed.
- **Developer** ran to the jump into the disc. A stock console ROM does not start this image, so for
  this run its blank header fields were filled in, with the flags at 0, and the cartridge check was forced.
- **The loader did not copy the disc's code**: it never accepted the synthetic boot track in \[5\]. It gave
  up waiting and went on to the jump with a zero address. Everything except the address and the loaded code is
  what the ROM leaves.
- **The two images are the same from offset `$2EC6` (retail) and `$2F1C` (developer) to the end**, compared
  byte by byte. That range holds the CD BIOS and the last boot stage. A statement about either, observed on
  the developer image, therefore holds for the retail image's code too.

## From the console ROM to the CD ROM

The console ROM has no separate path for the CD unit. The expansion ROM sits at `$800000`, and the stock
console ROM treats it as a cartridge (observed, both console ROMs, retail CD ROM).

| Header field | Retail value | Effect |
|---|---|---|
| `$800000` | `$F6` | startup block of ten records, checked like a cartridge's |
| `$800400` | `$00000000` | 8-bit ROM at the slowest speed; `MEMCON1` = `$1861` |
| `$800404` | `$00802000` | entry address |
| `$800408` | `$00000001` | skip the startup animation |

- The CD ROM is entered at `$802000` in the **short path** state of the cartridge hand-over spec: SR
  `$2704`, SSP `$4000`, no video set up, no vector at `$100`.
- The developer image is `$FF` in all of these, and a stock console ROM did not start it unmodified (observed).
  \[3\] describes a related image that developers load at `$802000` and run from the debugger.

**Consequences.**

- An open *console* ROM that follows the cartridge spec starts the stock retail CD ROM with no special case.
  It must leave `MEMCON1` at `$1861` for it.
- An open *CD* ROM is refused by a stock console ROM, because it carries no accepted startup block. It works only with
  an open console ROM. This is a limit to report to the user, not a problem to solve.
- `$800408` bit 0 is set by the CD ROM and not by the console, so an open CD ROM chooses for itself.

How the board decides between the CD ROM and a cartridge plugged into the CD unit is a Butch question
(U-2860).

## What the CD ROM does before it reads a disc

These are effects, observed on both images unless marked. An open ROM does not have to repeat them; they
show which state is gone by the time a disc starts.

- It moves its code to DRAM at once and runs from there, `$050000` upwards, with SSP `$200000`. It sets
  `MEMCON1` to `$1861`, the ROM's 8 bits, whenever it reads the ROM, and to a 32-bit setting otherwise. Code that does this cannot run from the ROM itself.
- It sets big-endian mode on both processors (`G_END` `$F0210C` and `D_END` `$F1A10C`, both `$00070007`), stops them, clears the border and background, turns the display
  window fully open and sets `VI` to a line that never comes.
- It drives the unit's EEPROM through `$DFFF2C`.
- It shows its animation. (The retail ROM then authenticates the disc. How is out of scope.)

What it asks of the drive, as DSA words written to `$DFFF0A` (observed, developer image, disc with two sessions):

| Step | Words | Purpose |
|---|---|---|
| 1 | `$7001`, `$150A` | set up the unit and the mode, written from inside the installed BIOS, by `CD_setup` and `CD_mode` (inference from the address) |
| 2 | `$0300`, `$1400`, `$0301`, `$1401`, `$0302` | read the TOC, one session after another, until a session does not exist |
| 3 | `$10mm`, `$11ss`, `$12ff` | go to a time: **6 frames before** the start of the boot track |

The meaning of the words is in the Butch specification. The 6 frames agree with the manual's rule for every
read (official, \[1\] p. 12). The numbers are
binary, not BCD: for a boot track that the TOC puts at `$02 $26 $00` (02:38:00) the words were `$1002`, `$1125`,
`$1245` (02:37:69).

## What the disc finds in memory

| Address | Content | Confidence |
|---|---|---|
| `$2C00–$2FFF` | table of contents | official, \[1\] p. 7 |
| `$3000–$39EF` | CD BIOS 4.05: jump table and code | official (vendor source) for the extent \[4\]; observed for the version |
| `$3A00–$3B2F` | last boot stage, a STOP list and an interrupt handler | observed |
| `$3E00–$3E07` | `err_flag` and BIOS data | official (vendor source), see the call list |
| Entry address up | up to 64 KB of the boot track | official, \[1\] p. 7 |

- **The retail unit installs revision 4.05.** The word at `$3004` is `$0405`, and the copy in the
  retail ROM equals Atari's published 4.05 text file \[4\] except at `$39EA` and `$39EC–$39EE`, 4 of 2,544
  bytes. The copy that the developer ROM installed differs at `$39EA` only. So the developer documentation and
  the developer jump table apply to retail titles (observed).
- **TOC, session byte.** The session number at offset +4 of a track record counts from 0: a disc with one track in the first
  session and three in the second gave 0, 1, 1, 1 (observed). The manual says only "Session #".
- **TOC, first record.** For that disc it was first track 1, last track 4, 2 sessions, and the lead-out time of the
  last session (observed; agrees with the call list).
- **TOC, duration.** The duration of the last track of the first session runs to the start of the second session and
  so includes the gap (observed).

### Boot track

The boot track is the first track of the second session, which Atari calls session 1. After its 96-byte
header come two big-endian longs, load address and length, then the code (official, \[1\], transcription
`data-format.md`, "The boot track"). See note 7 of the Butch specification for the word order. Atari limits the code to 64 KB
(official, \[1\] p. 7), but at least one disc has a boot executable of `$65290` bytes (single-source, \[5\]
`src/cd/jagcd_bios.c:157-166`). What the ROM does with the rest is U-3876.

## Services a disc expects

1. **The 19 entries at `$3000`**, with the registers and waits of the call list, for the whole run of the
   title. Every title built with Atari's files calls them (official, \[1\]: all drive access goes
   through the BIOS). An open CD ROM is therefore a resident library and not only a loader. This answers the question
   in U-3811.
2. **The TOC at `$2C00`.** A title must not call `CD_getoc` itself (official, \[1\] p. 7).
3. **`err_flag` at `$3E00`**, and the version word at `$3004`.
4. **Private data of the BIOS.** The first entry of the table branches over `$3072–$3077`. Some discs read
   the long at `$3074`, the address of the BIOS's transfer data in GPU RAM, and follow it
   (single-source, \[5\] `src/cd/jagcd_hle.c:1683,1713-1722,1829`). Atari never documented it. A replacement has to keep that pointer
   and the first long behind it, the write position (U-3877).
5. **Calls into the ROM.** \[5\] catches jumps to `$800000` and above after boot, and its comment describes boot
   code calling BIOS routines that its replacement lacks (`src/cd/jagcd_hle.c:2201-2212`, single-source). No such call was observed
   here. Atari documents none. Open in U-3811.
6. **Memory Track.** The save library's entry at `$2404` belongs to that accessory; see note 11 of the Butch
   specification.

The player and the light-show program are not services: nothing documents a way for a title to call them (U-3764).

## Entry state of the boot track

At the jump into the disc's code. NTSC, Series K, developer CD ROM. Rows marked **S** are written by the
last boot stage itself, which is the same code in both CD ROMs, so they do not depend on what ran before.
The other rows are what the earlier programs left, and the retail ROM's authentication may change them.
The rows are observed in \[5\] at the jump instruction, except where a
row says that it was read in the installed code. The disc's own first instruction was not reached with a loaded disc.

| Item | Value | |
|---|---|---|
| PC, A0 | load address from the boot track: **read in the code**, which jumps through A0. In the run it was 0, as no code was loaded | S |
| SR | `$2000`: supervisor, mask 0 (condition codes vary) | |
| SSP | `$200000`, the top of DRAM | |
| USP, other registers | residue | |
| `INT1` | `$0101`: **video interrupt enabled**, pending video request cleared | S |
| `VI` | `$FFFF`: no line matches, so that interrupt never comes | S |
| Vector `$100` | a handler in the last boot stage, `$3B0E`; the value is observed in DRAM, the store read in the code | S |
| `OLP` | a list at `$3AF0` holding only STOP objects: every word there is `$0004`, and type 4 in the low bits is STOP | S |
| `BORD1`, `BORD2`, `BG` | 0 | S |
| GPU | stopped; `G_END` `$00070007` | |
| DSP | stopped: observed. That the last stage asks its DSP program to stop and polls `D_CTRL` until it has is read in the code | S |
| CD data to Jerry | off: `CD_jeri` with 0 clears bit 1 of `$DFFF10`, last write `$00100015` | S |
| `VMODE` | `$06C1`, on | |
| `HDB1`, `HDB2`, `HDE` | `$007B`, `$007B`, `$06BF` | |
| `VDB`, `VDE` | `$0026`, `$FFFF` | |
| Sync, blanking and clock registers, `MEMCON2` | as the console ROM left them | |
| `MEMCON1` | `$1875`: 32-bit ROM, `ROMSPEED` 2, which is 6 cycles (Software Reference Manual V10, p. 12) | |
| `SCLK` | `$13` | |
| `SMODE` | **`$14`**, external clock | |
| `JOYSTICK` | last write `$0000`: outputs off, audio bit off | |
| Jerry timers | first pair 0, second pair `$FFFF`, `$FFFF` | |
| Drive | seek done; last mode word `$150A`, double speed and data | |

`SMODE` and `JOYSTICK` deserve care. The manual gives `$15` as the boot ROM's default for `SMODE`
(official, \[1\], transcription `bios-api.md`, `CD_jeri`), but the boot loader receives the disc through the DSP,
sets `$14` for that and does not write the register again before the jump. A title that expects `$15` without writing it
would be wrong on this ROM. An open ROM should leave `$15`, the documented value, only if no title is found
to rely on `$14` (U-3878).

### If the boot track cannot be read

The last stage, at `$3A00–$3A8E`, starts the read up to 5 times. It retries when the wait for the seek fails or when
bit 14 of `$DFFF00` is set after the transfer. After that it sets `MEMCON1` back to `$1861`, reinstalls the CD ROM's own
program from the ROM and returns to it with the number 13 in D0. All of this was read in the code and not executed. The
meaning of 13 to that program is not known and does not matter to a disc: no disc code runs. An open ROM
is free to show its own message.

## Required end state for an open CD ROM

1. Header: `$800400` = 0 for an 8-bit ROM, `$800404` = the entry, `$800408` = 1.
2. The TOC at `$2C00` as in the call list, session numbers from 0, gaps included in durations.
3. The 19 calls of BIOS 4.05 at `$3000`, resident, with `$0405` at `$3004`, `err_flag` at `$3E00` and the pointer
   at `$3074`. The BIOS stays below `$4000`, because discs load code from `$4000` up
   (single-source, \[5\] `docs/cd-known-issues.md:22`).
4. The boot track's code at its address. The loader must not lie where that code goes: a loader
   below `$2C00`, in the space left under `$4000` after the BIOS, or in GPU or DSP RAM is safe; one at `$050000` is not. Leave `$2404` to the
   Memory Track library.
5. The entry state above. `INT1` with the video bit on and `VI` out of range is the stock state. An
   `INT1` of 0 is a deliberate difference and needs a reason.
6. A disc whose first session is the only one is a music disc and has no boot track.
7. No authentication. The ROM must not claim one.

## Claims

| # | Statement | Source | Confidence |
|---|---|---|---|
| 1 | The console ROM starts the CD ROM through the cartridge header, short path | observed, K and M | single-source (stock ROM in Virtual Jaguar) |
| 2 | The retail ROM carries CD BIOS 4.05 | the image compared with \[4\] | official (vendor source) |
| 3 | TOC at `$2C00`, boot track loaded to its address, 64 KB limit | \[1\] p. 7 | official |
| 4 | Installed BIOS, TOC, then a stop just before the jump | \[3\] lines 14–16; \[2\], last two commands | official (vendor source) |
| 5 | Session byte counts from 0 | observed; \[5\] `src/cd/jagcd_bios.c`, comment on the TOC layout | single-source (stock ROM in Virtual Jaguar) |
| 6 | Seek 6 frames early | \[1\] p. 12; observed | official |
| 7 | Entry state, rows S | observed on the developer ROM; same bytes in the retail ROM | single-source (stock ROM in Virtual Jaguar) |
| 8 | Entry state, other rows | observed on the developer ROM | single-source (stock ROM in Virtual Jaguar) |
| 9 | Up to 5 attempts, then back to the CD ROM | read in the installed code, `$3A00–$3A8E` | single-source (stock ROM) |
| 10 | Pointer at `$3074` | \[5\] | single-source (Virtual Jaguar) |

Claim 4 confirms the observation: Atari's script stops at `$3AEC`, one instruction before the disc's code, and
the observed jump is at that address.

## Divergences between references

- **Boot shortcut.** \[5\] (`src/cd/jagcd_bios.c:114-166`) normally enters disc code at an earlier point, straight after the CD ROM has moved
  itself to DRAM. The state it gives a disc is not the stock state and was not used.
- **`SMODE`.** Manual `$15`, observed `$14`. See above.
- **Boot code size.** Manual at most 64 KB; one disc is larger (U-3876).

## Open questions

- Boot code longer than 64 KB: U-3876.
- What discs read through `$3074`: U-3877.
- `SMODE`, `JOYSTICK` and the display window after a real retail boot: U-3878.
- Calls from discs into `$800000–$83FFFF`: U-3811.
- ROM select on the board: U-2860. Player state: U-3764.

## Test expectations

1. Stock retail CD ROM behind an open console ROM: entered at `$802000` with `MEMCON1` `$1861`.
2. A synthetic disc with two sessions: the TOC at `$2C00` has session bytes 0 and 1 and `$3004` holds `$0405`.
3. The boot track's first instruction runs with the entry state above; each row is one
   assertion, except `SMODE` and `JOYSTICK` until U-3878 is settled.
4. Boot code that loads at `$4000`, and one that covers `$050000`, both start.
5. Boot code that calls each of the 19 entries returns from all that do not wait for the lid.
6. An unreadable boot track ends in a message and never in disc code.
7. A disc with one session is not started as a program.

## References

- \[1\] Atari, *Jaguar CD-ROM*, 15 June 1995, scan in jag-docs (asterick)
  @`6feed689e189c7462edf57c77671183f2add5eb9`, `docs/sources/CD-ROM.pdf`; transcription in `docs/cdrom/`.
- \[2\] Atari controlled boot script, 8 August 1995, jaguar-sdk (cubanismo)
  @`b806b6fb8c8f18f3a0e7ce1eef841a0a212bf480`, `jaguar/cdboot/cdgo.db`. Vendor source.
- \[3\] Atari CD boot notes, 10 August 1995, same commit, `jaguar/cdboot/cdboot.txt`.
- \[4\] CD BIOS 4.05 text and load script, same commit, `jaguar/cdrom/cdbios45.tx` and `cdbios45.db`.
- \[5\] Virtual Jaguar libretro @`128e158ea460cdf0ff76b1341b7ff12f1bc6c78e`, files cited in place. Local copy with a
  write log for the observations.
