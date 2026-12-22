# Atari 5200 open BIOS: what cartridges expect

Research contract for the clean-room replacement of the Atari 5200 monitor
ROM ([S-A52-BIOSAPI #469]). The project-authored open BIOS lives in this
directory ([I-A52-OPENBIOS #564]). The author of
this document is not eligible to implement it.

The text describes behaviour in our own words. The implementer needs this
file and the [board], [cartridge] and chip specifications. They must not open
the original ROM, a disassembly of it or an emulator's replacement ROM.

## Building the TopEmu monitor

The MPL-2.0 monitor uses an original font and a tower drawn in a four-colour
bitmap mode. ANTIC displays the cartridge title and the TopEmu caption in
the two mode 7 rows specified below.

Build with ca65, ld65 and Python 3. Pass an output path outside the source
tree.

```sh
firmware/a5200-open/build.sh /tmp/topemu-5200-monitor.bin
python3 firmware/a5200-open/check.py /tmp/topemu-5200-monitor.bin
```

The build already runs the layout checker and verifies the reproducible
SHA-256 in `sha256`. The product embeds this same image in `crates/top-core/src/a5200/open_bios.rs`
so a normal Cargo build needs no assembler. Regenerate the Rust byte array
and its SHA-1 after rebuilding the monitor. Map its 2048 bytes
at `$F800–$FFFF` and start the CPU through the reset vector. The checker
validates the image layout and fixed bytes. Boot and cartridge compatibility
require runtime testing.

The implementation used this contract, the in-tree chip, board and cartridge
specifications, and the project-authored test monitor. No stock BIOS or
replacement from another emulator was opened, hashed, disassembled or used
for comparison. No external emulator source or web copies were consulted.

## Used in

The 2 KiB ROM at `$F800–$FFFF` of every 5200. Two revisions shipped: the
four-port C019156 (SHA-1 `6ad7a1e8c9fad486fbec9498cb48bf5bc3adc530`) and the
later C019156A (SHA-1 `1d2a3f00109d75d2d79fecb565775eb95b7d04d5`). This
contract is **C019156** (rule 16). Official \[1\]\[2\], identities also in
\[6\]\[7\].

## Overview

The ROM holds a character set and a small monitor. The monitor starts the
machine, shows a title screen, dispatches every interrupt through RAM vectors,
runs a vertical blank service and translates keypad codes. It has no device
library. The whole interface is therefore a set of fixed addresses, a RAM
layout, the cartridge trailer and the state left at handoff. \[1\]\[3\]

A replacement draws its own title screen and its own glyphs. It copies no
Atari logo, wordmark, typeface drawing or text.

## Memory map and entry points

Keep every listed address. Evidence is in the table of cartridge
dependencies at the end. `$FC00`, `$FCB4` and `$FCB7` have no observed direct
user and are kept because they are part of the same structures.

```text
Address       Contents                                           Keep
F800–FBFF     128 glyphs, 8 bytes each                           yes
FC00          IRQ hardware target: indirect jump through 0200    yes
FC03          default immediate IRQ dispatcher                   yes
FCB2          interrupt exit: restore Y, X, A, then RTI          yes
FCB4          interrupt exit: restore X, A, then RTI             yes
FCB6          interrupt exit: restore A, then RTI                yes
FCB7          RTI                                                yes
FCB8          vertical blank service                             yes
FCBD          same service, registers already saved              yes
FD02          default keyboard interrupt handler                 yes
FD13–FD22     keypad translation table, 16 bytes                 yes
FD23          reset entry (also the reset vector target)         yes
FD32          clear-and-prepare routine, copied to RAM by carts  yes
FD42–FE92     title-screen routine, copied to RAM by carts       yes
FE95–FEA0     six default RAM vector values, little-endian       yes
FEA1          default display list interrupt handler             yes
FFF9          reads 00                                           yes
FFFA–FFFF     NMI, reset and IRQ hardware vectors                yes
```

The exit ladder `$FCB2/$FCB4/$FCB6/$FCB7` expects the stack to hold, from the
top, Y, X, A and the processor's saved P and PC. Entering lower skips the
registers above that point. `$FCB8` saves A, X and Y in that order and then
continues at `$FCBD`. Official \[1\].

The NMI hardware target is free (the original uses `$FCA2`). Other bytes,
including `$FEC8–$FFF8`, are free for the replacement's code and data.
Official \[1\].

### RAM owned by the monitor

```text
Address    Meaning
00         copy of IRQEN (the game keeps it in step with the register)
01, 02     frame counter, high byte then low byte
03         critical section flag, nonzero shortens the VBI
04         attract counter
05, 06     display list pointer, low then high
07         DMACTL value
08–10      COLPM0–3, COLPF0–3, COLBK values, in register order
11–18      POT0–POT7 as last sampled
0200       immediate IRQ vector
0202       immediate VBI vector
0204       deferred VBI vector
0206       display list interrupt vector
0208       keyboard interrupt vector
020A       keypad continuation vector
020C       BREAK interrupt vector
020E       BRK vector
0210       serial input ready vector
0212       serial output needed vector
0214       serial output complete vector
0216       timer 1 vector
0218       timer 2 vector
021A       timer 4 vector
```

Addresses are official \[1\] and agree with the published programmer's table
\[3\]. There are no shadows for triggers, CHBASE, PRIOR, positions or sticks.

### Cartridge trailer

```text
BFE7        region byte, read only by C019156A (rule 16)
BFE8–BFFB   20 title characters, ANTIC mode 7 screen codes
BFFC–BFFD   2 copyright year digits, same encoding
BFFD        value FF marks a diagnostic-style cartridge
BFFE–BFFF   little-endian start address
```

In a title character, bits 5–0 select glyph codes 0–63 and bits 7–6 select
COLPF0–COLPF3. These are ordinary bus reads, so cartridge bank hotspots apply
(see the [cartridge] specification). There is no separate flag for skipping
the title screen: in C019156, `$BFFD` = `$FF` is the only way. Official
\[1\]\[3\].

## Behaviour and quirks

### Reset

1. **Common entry, `$FD23`.** Mask IRQs, clear decimal mode, set S to `$FF`.
   Then read `$BFFD`. Software also jumps to `$FD23` to restart the machine
   without a hardware reset, so the path cannot assume reset values in chips
   or RAM, and NMIs may still be enabled. Official \[1\].
2. **Diagnostic path (`$BFFD` = `$FF`).** Jump indirectly through `$BFFE` at
   once. Write no chip register and no RAM. State at the cartridge entry:
   A = `$FF`, X = `$FF`, Y unchanged, S = `$FF`, I set, D clear, Z set,
   C set, N clear. 51 of the 185 traced cartridge dumps take this path,
   including several that then use the monitor's entry points. Every entry
   point must therefore work without any earlier monitor initialization.
   Official \[1\], measured on dumps \[8\].

### Normal start

Perform the following in this order. Cartridges also copy and call parts of
this sequence (rule 15).

3. **Clear.** Write zero to every address in `$C000–$C0FF`, `$D400–$D4FF`,
   `$E800–$E8FF` and `$00–$FF`. This covers every GTIA, ANTIC and POKEY
   register, so IRQs, NMIs, DMA, sound and player graphics are off, CONSOL
   selects controller 1 with pot supply off, and PRIOR is zero. Official
   \[1\]\[3\].
4. **Prepare.** Set CHBASE (`$D409`) to `$F8`. Copy the six default vectors
   from `$FE95` to `$0200–$020B`. Zero RAM `$3000–$3CFF`. Leave `$020C–$021B`
   and all other RAM outside the regions named here untouched, so data can
   survive a software restart. Official \[1\].
5. **Screen.** Put a display list at `$2000` and screen data from `$3000`.
   Set `$05/$06` to `$2000` and `$07` to `$22` (normal playfield, display list
   DMA). The reference shows its logo as a 40-byte-wide four-colour bitmap,
   followed by two 20-character mode 7 rows at `$3C80` and `$3C94`. Copy
   `$BFE8–$BFFB` to `$3C80–$3C93` (the cartridge title). The second row holds
   the monitor's copyright line, with the cartridge's year digits placed at
   its character positions 12 and 13 (`$3CA0`, `$3CA1`). The replacement uses
   its own picture and wording and keeps these row and year locations. One
   line near the top of the screen requests a display list interrupt
   (rule 12). The original also uses a few RAM bytes at `$1000–$1036`,
   `$1100–$1136` and `$11–$18` as temporaries while drawing. A replacement
   may use `$1000–$11FF` and must not depend on it. Official \[1\],
   replacement choice U-1957.
6. **Start the services.** Set `$0D` (COLPF1) to `$0F`, leaving the other
   colour values zero, so COLPF2 and COLPF3 are black. Set NMIEN to `$C0`
   (DLI and VBI) and SKCTL to `$02` (keyboard scan on, debounce off). Do not
   enable any IRQ source and do not clear I. Official \[1\]. Black COLPF3
   matters to the Defender title screen (single-source Altirra \[4\]).
7. **Hand off.** Wait until the low frame counter `$02` reads `$FF` (255
   vertical blanks, about 4.3 s), then jump indirectly through `$BFFE`. The
   jump happens during vertical blank, right after that VBI returns. Official
   \[1\].

### State at handoff

8. A = `$02`, X = `$FF`, S = `$FF`, I set, D clear, C set, Z set, N clear.
   Y is a leftover of screen drawing and has no defined value.
   `$01` = 0, `$02` = `$FF`, `$03` = 0, `$04` = 0, `$05/$06` = `$00/$20`,
   `$07` = `$22`, `$0D` = `$0F`. `$08` is the colour phase left by the DLI
   (rule 12), a value in `$10–$FF`. `$11–$18` read the pot timeout value
   (228) because pot supply is off. Every other byte of page zero is zero.
   The six RAM vectors hold their defaults. The title screen is still being
   displayed, with VBI and DLI running and no IRQ enabled. Official \[1\]; the
   pot timeout value is chip behaviour from the [board] specification, quirk 8
   (consensus) \[5\].

### Interrupts

9. **NMI.** Read NMIST, then write NMIRES, before dispatching. If bit 7
   (DLI) is set, jump through `$0206`. Otherwise, if bit 6 (VBI) is set, jump
   through `$0202`. Otherwise return. Push nothing: each handler saves what
   it uses and ends in RTI or in the exit ladder. With the 7-cycle interrupt
   sequence done, the original reaches the first DLI handler instruction 16
   CPU cycles later and the immediate VBI handler 17 cycles later. Cycle-timed
   DLIs depend on this, so match both counts. Official \[1\]; the DLI effect
   is noted by \[4\].
10. **IRQ.** The hardware vector reaches an indirect jump through `$0200` with
    nothing pushed (5 cycles). The default dispatcher at `$FC03` pushes A and
    serves **one** source, the first pending one in this order:

    | Order | IRQST bit (0 = pending) | Vector | Cycles from `$FC03` |
    |---|---|---|---|
    | 1 | 5, serial input ready | `$0210` | 29 |
    | 2 | 7, BREAK (top fire button) | `$020C` | 33 |
    | 3 | 6, other key | `$0208` | 35 |
    | 4 | 4, serial output needed | `$0212` | 42 |
    | 5 | 3, serial output complete, only if `$00` bit 3 is set | `$0214` | 56 |
    | 6 | 0, timer 1 | `$0216` | 59 |
    | 7 | 1, timer 2 | `$0218` | 64 |
    | 8 | 2, timer 4 | `$021A` | 69 |

    To acknowledge, clear only that source's enable bit in IRQEN and then
    restore IRQEN from `$00`. The end state is IRQEN = `$00`, so a source
    enabled without updating `$00` is disabled by the first interrupt. The
    handler receives A on the stack and ends with `PLA`, `RTI` (or jumps to
    `$FCB6`). Cycle counts are the original's up to the handler's first
    instruction, with `$00` bit 3 clear except in row 5. Stay close for the
    timer sources. Official \[1\]; order and `$00` bit 3 rule also in \[4\].
11. **BRK and spurious IRQ.** With none pending, push X and test the B flag in
    the P value saved by the processor. If set, jump through `$020E`; the
    handler finds X above A on the stack. If clear, restore X and A and
    return. Official \[1\].
12. **Default DLI, `$FEA1`.** Save A, X and Y. Start a line colour from `$08`.
    For each of 114 scanlines: if the colour is below `$10`, replace it with
    `$FE`; wait on WSYNC; write it to COLPF0; subtract 2 for the next line.
    Then increment `$08`, and if the result is `$00–$10`, store `$10`. Restore
    the registers and RTI. The last colour written stays for the rest of the
    frame, which keeps colour-0 title characters visible. Software installs
    this address as its own DLI handler. A game that enables DLIs in its own
    display list before changing `$0206` also runs it. Official \[1\].

### Callable code

13. **Vertical blank service, `$FCB8` / `$FCBD`.** After saving registers:
    1. Increment `$02`. When it wraps, increment both `$04` and `$01`.
    2. If `$03` is nonzero, leave through `$FCB2`. Nothing below happens,
       including the deferred vector.
    3. Write `$06` to DLISTH, then `$05` to DLISTL, then `$07` to DMACTL.
    4. If `$04` is `$80` or more, set it to `$80` (attract mode).
    5. For COLBK down to COLPM0 (`$10` down to `$08`), write the RAM value to
       the register. In attract mode write (value XOR `$01`) AND `$F6`, using
       the frame counter's high byte. The RAM value is not changed.
    6. Copy POT7 down to POT0 into `$18` down to `$11`.
    7. Write POTGO.
    8. Jump through `$0204`. The default, `$FCB2`, restores and returns.

    Attract mode starts after about nine minutes unless the game keeps
    clearing `$04`; the monitor never clears it on input. The pot values
    therefore belong to the previous frame's scan, and only move when the
    game has set CONSOL bit 2. The original takes about 340 CPU cycles from
    `$FCB8` to the deferred handler, not counting DMA; do not take
    substantially longer. An immediate VBI handler installed by a game ends
    by jumping to `$FCB8`, or saves A, X, Y itself and jumps to `$FCBD`.
    Official \[1\]\[3\].
14. **Keypad, `$FD02` and `$FD13`.** Entered through `$0208` with A already
    saved. Save X, then Y. Read KBCODE, take bits 4–1 as an index 0–15, look
    the key value up in the table at `$FD13`, and jump through `$020A` with
    the value in A and the index in X. Stack from the top: Y, X, A. The
    default continuation is `$FCB2`, which discards the key. The monitor
    stores no key, repeats nothing and debounces nothing. Official \[1\]\[3\].

    This and the pot copy in rule 13 are all the controller reading a game
    inherits. A game selects the port and powers the pots through CONSOL
    (`$C01F`), reads the lower triggers at `$C010–$C013` itself, and for keys
    sets bit 6 in both `$00` and IRQEN and clears I. The top button raises
    BREAK (bit 7). The monitor installs no BREAK handler: `$020C`, like the
    other vectors from there to `$021A`, holds whatever was there, so the game
    stores its handler before enabling the source. Official \[1\]\[3\].

    | Index | 0 | 1 | 2 | 3 | 4 | 5 | 6 | 7 |
    |---|---|---|---|---|---|---|---|---|
    | Key | none | # | 0 | * | Reset | 9 | 8 | 7 |
    | Value | 255 | 11 | 0 | 10 | 14 | 9 | 8 | 7 |

    | Index | 8 | 9 | 10 | 11 | 12 | 13 | 14 | 15 |
    |---|---|---|---|---|---|---|---|---|
    | Key | Pause | 6 | 5 | 4 | Start | 3 | 2 | 1 |
    | Value | 13 | 6 | 5 | 4 | 12 | 3 | 2 | 1 |

15. **Code that cartridges copy.** Two regions are copied to RAM, patched at
    fixed offsets and called with JSR. Each must be position independent over
    the copied length: relative branches inside, and absolute references only
    to chips, RAM or fixed ROM addresses, never to itself.

    **`$FD32`, 54 bytes (`$FD32–$FD67`).** It performs rules 3 and 4, then
    falls into the screen code.

    | Offset | Requirement |
    |---|---|
    | `$00` | The byte reads `$E8` (INX). The routine is entered with X = `$FF` and begins by making X zero. Cartridges also test this byte to recognise C019156. |
    | `$21` | A one-byte operand: high byte of the highest RAM page to zero, `$3C` in ROM. |
    | `$29` | A one-byte operand: number of pages to zero minus one, `$0C` in ROM. Pages are cleared downward from the page at `$21`. |
    | `$35` | An instruction boundary where rule 4 is complete. The caller overwrites this byte with RTS. |

    A caller sets `$3F` and `$3A`, clearing `$0500–$3FFF`, with its copy in
    page 4. The routine may use `$11/$12` as its clear pointer.

    **`$FD42`, 337 bytes (`$FD42–$FE92`).** This is offset `$10` of the
    routine above, the start of rule 4. Run on its own it performs rules 4–7
    and ends where rule 7 jumps to the cartridge.

    | Offset | Requirement |
    |---|---|
    | `$124–$125` | A little-endian absolute address operand: the source of the 20 characters of the second title row (the monitor's own line in ROM). The caller substitutes the address of its own 20 characters. |
    | `$132–$13D` | Exactly 12 bytes of whole instructions that copy the two year digits from `$BFFC/$BFFD` to `$3CA0/$3CA1`. The caller replaces all 12 with NOPs. |
    | `$150` | The first byte of the final indirect jump through `$BFFE`. The caller overwrites it with RTS. |

    Official \[1\]; the offsets are those the cartridges patch \[8\].

### Revisions and compatibility checks

16. **C019156A** adds a check of the GTIA PAL register against `$BFE7` (`$02`
    PAL compatible, `$00` otherwise) and can refuse to start a cartridge.
    Inserting it moves later startup code and data. Cartridges that copy the
    title routine use `$FD58` there instead of `$FD42`, a shift of 22 bytes,
    and choose by testing the byte at `$FD32`. K-Razy Shoot-Out, Mountain King
    and Pitfall! are reported to fail on it; all three read the vector table
    at `$FE95`. **The replacement implements C019156**: no PAL check and the
    original addresses. \[2\]\[3\]\[5\]\[8\], U-1955.
17. **`$FFF9`.** The original holds zero here \[1\]. Atari PAM diagnostics read
    this byte: zero makes them checksum from `$F800`, anything else from
    `$F000` (single-source, analysis of the diagnostic cartridge \[8\]). Keep it
    zero. Their checksum comparison will report any replacement ROM as a bad
    ROM. That is accepted; do not pad the image to imitate Atari's checksum.

### Character set

18. The glyph for internal code *c* is the 8 bytes at `$F800 + 8c`, top row
    first, bit 7 leftmost. Code 0 is blank and every other code is visible.
    Codes use the Atari 8-bit internal order, which games assume when they
    index, copy or point CHBASE at the ROM. Official \[1\]\[3\].

    | Codes | Characters |
    |---|---|
    | `$00–$0F` | space `! " # $ % & ' ( ) * + , - . /` |
    | `$10–$19` | `0`–`9` |
    | `$1A–$20` | `: ; < = > ? @` |
    | `$21–$3A` | `A`–`Z` |
    | `$3B–$3F` | `[ \ ] ^ _` |
    | `$40–$47` | heart, ├, right edge bar, ┘, ┤, ┐, ╱, ╲ |
    | `$48–$4F` | ◢, ▗, ◣, ▝, ▘, top edge bar, bottom edge bar, ▖ |
    | `$50–$57` | club, ┌, ─, ┼, filled circle, ▄, left edge bar, ┬ |
    | `$58–$5F` | ┴, ▌, └, escape symbol, ↑, ↓, ←, → |
    | `$60` | filled diamond |
    | `$61–$7A` | `a`–`z` |
    | `$7B–$7F` | spade, vertical line, curved "clear screen" arrow, delete-back arrow, tab arrow |

    Draw new glyphs with the same proportions, since games mix them with their
    own tiles and colour modes: letters and digits about six pixels wide with
    two-pixel vertical strokes, inside rows 1–6 (descenders may use row 7).
    Box and block glyphs reach the cell edges so that neighbours join: lines
    are two pixels thick and centred, edge bars are at the cell border.

### Differences in Altirra's replacement ROM

19. Altirra 4.40 ships its own replacement, which records title dependencies
    that informed this contract. It is not the contract. It waits 120 frames,
    enables BREAK and keyboard IRQs (`$00` = `$C0`) before handoff, sets
    PRIOR to `$04`, uses a simple one-step colour DLI and a different screen.
    The original enables no IRQ and runs the 114-line DLI. Follow the rules
    above. Single-source (Altirra) for those comments \[4\].

## Cartridge dependencies

Each row is one checked example. The scan and its limits are described in
\[8\]. SHA-1 values identify No-Intro payloads. Addresses are CPU addresses
under each cartridge's own board mapping, so two-chip 16 KiB boards show code
at `$6000` as well as at `$8000` and above.

| Address | Title, SHA-1 | Where in the cartridge |
|---|---|---|
| font | Super Cobra `8205093f5fb1fdf0ccb71d667ea0a3849fb0a0f2` | indexed read at `$AE92` |
| font | Activision Decathlon `db203973df13b071da46d52fdb078a76f4db428d` | page copies from `$8AFD` |
| `$FC03` | Q*bert `e6966bde5cd4167020c9d21bab613af1648b4d75` | stored to `$0200` at `$B0ED` |
| `$FC03` | Montezuma's Revenge `7e2a05625598c7e6615f969aa695e64315cd9846` | own vector table at `$8826` |
| `$FCB2` | Astro Chase `67e405c37e55dec4071018e8166ab4faf9f21df5` | jump at `$737F`; 30 dumps in all |
| `$FCB6` | Castle Blast `c1a56a1fc51e09b1d8e93af40ddd7596847e6164` | stored to `$020C` at `$4091` |
| `$FCB8` | Popeye `e615aaa0c1d56ac83b91f6087970fa708d6433bf` | stored to `$0202` at `$66F4` |
| `$FCB8` | Mr. Do!'s Castle `002e6f8c7533b03f8041e7f1896589c0ab0e17a6` | stored to `$0202` at `$A515` |
| `$FCBD` | Blue Print `1e1a20c104bf4d55eca0ca1e72dc5dc64fa6b1b5` | jump at `$A5F1` |
| `$FD02` | Q*bert (above) | stored to `$0208` at `$B0F7` |
| `$FD13` | Congo Bongo `e0203c2124127eba2d679be548fa257ecc5b2607` | indexed read at `$613A` |
| `$FD23` | Choplifter beta 1 `c01f57967651d2ddb3cb6354234b0aec4ad8dca6` | restart jump at `$77A9` |
| `$FD32` | Choplifter beta 3 `6ff20a48be50486adef0af6762905db8be8a4538` | copy from `$954F` to `$0480`, patches `$21`, `$29`, `$35` |
| `$FD32`, `$FD42` | Castle Blast (above) | tests the byte at `$6DD2`, copy at `$6DE4` to `$0400`, patches |
| `$FD32`, `$FD42` | Koffi - Yellow Kopter `9547c56e2951e1b3a713b0b99d3edb43c9d3cdd8` | tests at `$7549`, copy at `$755B` to `$0600`, patches |
| `$FE95` | K-Razy Shoot-Out `c7eb2b4a46a197adfedf33c2ccc17d8424d681c4` | table copy at `$A2DF` |
| `$FE95` | Pitfall! `d1c7dc3de097a4bfab82235acec69a97e6e05f18` | table copy at `$AA3B` |
| `$FE95` | Mountain King `2e7ae57260624d1f5710d445a0936f0c280a6655` | table copy at `$AA34` |
| `$FEA1` | A.E. proto 1 `e18a603b18b85e24f9c938b33b6077a767c1fa9c` | stored to `$0206` at `$9DB9` |
| `$FFF9` | PAM Diagnostics 1.1 `db1ab57771b0f12adeb3bc155285849070edbbf7` | read at `$BC58` |
| `$FFFC` | Zaxxon `4a4c4a25c8ed1b0ae79ca22684d7d311a564a7b5` | restart through the vector at `$60B6` |

## Known unknowns

- [U-1955](../../docs/unknowns/U-1955-a5200-revised-bios-delta.md): the exact
  C019156A check and which addresses it moves.
- [U-1956](../../docs/unknowns/U-1956-a5200-bios-unseen-dependencies.md):
  dependencies a static scan cannot see, and unexplained prototype references.
- [U-1957](../../docs/unknowns/U-1957-a5200-bios-incidental-state.md):
  reliance on incidental state left by the original title screen.

## References

1. Behaviour analysis of the C019156 firmware image, SHA-1
   `6ad7a1e8c9fad486fbec9498cb48bf5bc3adc530`, research side only, 2026-12.
   Cycle counts are derived from standard NMOS 6502 instruction timing and
   were not measured on hardware.
2. Avery Lee, *Altirra Hardware Reference Manual*, 2026-01-02 edition, §13.2
   and Appendix F.2 (p. 518).
   <https://virtualdub.org/downloads/Altirra%20Hardware%20Reference%20Manual.pdf>
3. Claus Buchholz, *Transporting Atari Computer Programs to the Atari 5200*,
   A.N.A.L.O.G. #15, January 1984, and the update in #16, February 1984.
   <https://atarimuseum.ctrl-alt-rees.com/videogames/consoles/5200/conv_to_5200.html>
4. Altirra 4.40 source release,
   `src/Kernel/source/SuperKernel/main.xasm:23,129,141,194,213,225-230,262-330,341-368`.
   <https://virtualdub.org/altirra.html>
5. The [board] specification, quirks 4, 5 and 8.
6. Atari800 at `c85992c782f0ba04133e437e7d676b9f409c9936`, `src/sysrom.c:99-100`
   (revision identities). <https://github.com/atari800/atari800>
7. MAME at `83e7f7b5b91124bb5ce351468b944e8415277726`,
   `src/mame/atari/atari400.cpp:2479-2490` (revision identities).
   <https://github.com/mamedev/mame>
8. Static scan of 185 No-Intro 5200 cartridge payloads, 2026-12: traced code,
   immediate vector stores and embedded vector tables. It does not execute
   anything, so computed addresses are not seen (U-1956).

[board]: ../../crates/top-core/src/a5200/mod.rs
[cartridge]: ../../crates/top-cart/src/a5200/mod.rs
[S-A52-BIOSAPI #469]: https://github.com/Tower-of-Power/topemu/issues/469
[I-A52-OPENBIOS #564]: https://github.com/Tower-of-Power/topemu/issues/564
