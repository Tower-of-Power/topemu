<!-- SPDX-License-Identifier: MPL-2.0 -->
This spec is a staging document for #791, cut J1. The state it describes is made by a console ROM;
[firmware/jag-open](../../../firmware/jag-open/README.md) is TopEmu's.

# Spec — jag/boot: cartridge header and hand-over state

Behaviour spec written under the clean-room policy
([CLEAN-ROOM.md](../../process/CLEAN-ROOM.md)). It says what a Jaguar console ROM reads from a
cartridge and what the machine looks like at the first cartridge instruction. The goal is an open
console ROM that starts cartridges.

- System / chip: `jag` / console ROM, 68000 side
- Status: draft
- Provenance: the author read original vendor source \[4\], two emulators \[5\] \[6\] and the source of
  a third-party replacement console ROM that \[5\] carries \[7\].

## How the values were obtained

- **Read** — stated by a document or a source, cited beside the statement.
- **Observed** — a register write made by a stock console ROM, or the machine state at the first
  instruction the 68000 fetched from the cartridge. The two retail ROMs ran inside \[5\] with a write
  log added, each in NTSC and PAL. Series K in NTSC was repeated in \[6\]: on both paths below, every
  register that both logs cover had the same last value (48 on the normal path, 26 on the short one).

An observed *write* is a fact about the ROM. An observed *memory or register content that no ROM
wrote* is a fact about the emulator, and this spec says so where it matters. Nothing here was measured
on a console. Observed values are therefore `single-source (stock ROM in an emulator)` unless a row
says otherwise; for Series K in NTSC two emulators agree.

| Console ROM | Size | CRC32 | SHA-1 |
|---|---|---|---|
| Series K | 128 KiB | `FB731AAA` | `f8991b0c385f4e5002fa2a7e2f5e61e8c5213356` |
| Model M | 128 KiB | `AE25BDF5` | `af643900fea84234e08b616a6d27f03f0a61db96` |

The cartridges were two freely distributed test programs, SHA-1
`5bbddf23bed5c1f802eabe0c19cf325a670dbaf2` and `50d3afe3d188c8902a924fded3834ebe880f4ccf`, and copies
of the first with single header fields changed.

## Cartridge header

The cartridge appears at `$800000`. Offsets below are from there.

| Offset | Size | Meaning | Confidence |
|---|---|---|---|
| `$000–$3FF` | — | Encrypted startup block, processed by the GPU | reserved for security code: official, \[3\] pp. 8 and 15; extent observed |
| `$400` | long | ROM width and speed, one byte repeated four times | observed; field meaning official \[1\] p. 12 |
| `$404` | long | 68000 entry address, normally `$00802000` | observed |
| `$408` | long | Flags. Bit 0 = skip the startup animation and sound | observed, and read in \[7\] |
| `$40C–$1FFF` | — | Not read by the 68000 before entry; `$FF` in the test images | observed |
| `$2000` | — | First program instruction | official \[2\] p. 32, \[3\] pp. 6 and 8 |

### `$400`: width and speed

Stock firmware reads only the byte at `$800400` (observed). It takes bits 4:1 of that byte and puts them
in the same positions of `MEMCON1`; every other bit of the byte is ignored:

`MEMCON1 = $1861 | (byte & $1E)`

| Header byte | `MEMCON1` written | `ROMWIDTH` (bits 2:1) | `ROMSPEED` (bits 4:3) |
|---|---|---|---|
| `$00` | `$1861` | 0: 8 bits | 0: 10 cycles |
| `$02` | `$1863` | 1: 16 bits | 0: 10 cycles |
| `$04` | `$1865` | 2: 32 bits | 0: 10 cycles |
| `$0C` (other three bytes `$04`) | `$186D` | 2: 32 bits | 1: 8 cycles |
| `$1E` | `$187F` | 3: 64 bits | 3: 5 cycles |
| `$FF` | `$187F` | 3 | 3 |

The writes are observed. In the `$0C` test only the byte at `$800400` differed from the `$04` image, which shows
that the 68000 uses that byte and not its three copies. The width and speed meanings are official
(\[1\] p. 12) and are in the [bus specification](../../../crates/top-core/src/jag/bus.rs).

- The byte is read while `MEMCON1` is `$1861`, an 8-bit ROM at the slowest speed (observed). A narrow
  read of a wide cartridge may see any byte lane, so the byte is repeated in all four lanes. The reason
  is an inference; the repetition is observed in both test images.
- **`ROMWIDTH` also applies to the console ROM.** The bus specification maps both ROM areas through the
  same field. After this write the console ROM can no longer be fetched unless the cartridge is also
  8 bits wide. The write, the jump to the cartridge and any handler that can run later must therefore
  be in DRAM. Stock firmware does the write and the jump from DRAM at `$400` (observed).
- `MEMCON1` gets its final value before the startup block is read, so the block is read at the
  cartridge's own width (observed).

### `$404`: entry address

The long is loaded into A0 and jumped to (observed). Atari requires programs to start at `$802000` in
encrypted and unencrypted cartridges (official, \[2\] p. 32). No other value was tested in a stock ROM.

### `$408`: flags

- Bit 0 set: no animation and no startup sound. Series K entered the test cartridge after 129
  emulated video frames instead of 492, and Model M after 134 instead of 496 (observed, NTSC).
- `$FFFFFFFE` behaved like `$00000000`, so no other bit had a visible effect (observed). Other bits are
  not proved unused.
- The two paths leave different machine states. Both are given below.

### Startup block

- Atari reserves `$800000–$801FFF` for the cartridge's security code (official, \[3\] pp. 8 and 15) and asks
  for `$FF` throughout in an unencrypted test cartridge (official, \[2\] p. 32). A cartridge accepted by a stock ROM has header fields at
  `$400–$40B`, inside that area.
- The first byte of the block holds a negated count of the 65-byte records that follow. `$F6`, ten records,
  is the standard block; `$F7` to `$FE` are the short blocks described below; `$FF` is blank padding and not
  a block of one record (single-source, \[5\] `src/core/file.c:891-899`). Ten records end at offset `$28A`,
  which fits the size of the block in the two test images (observed).
- The GPU also reads large parts of the rest of the cartridge during the check (observed), so a changed
  cartridge can fail with an intact block.
- **A header that is `$FF` throughout** is the unencrypted test cartridge above. It names no width or entry. Both
  Stubulator ROMs start such a program with `MEMCON1` = `$1865` and a jump to `$802000`, without reading the
  header, if a controller button is held at power-on (read, Stubulator '93 and '94). An open ROM should do the same (U-2833).
- How the block is computed is deliberately not described. **An open ROM does not run it**, and must not
  reject a cartridge because the block is missing, blank or wrong.
- **Limit.** A few non-commercial cartridges carry a short block, 2 to 9 records, whose own GPU program is
  the software, with no 68000 program at the entry address (single-source, \[5\]
  `src/core/file.c:886-899`). Such a cartridge cannot start on an open ROM. A first byte of `$F7` to `$FE`
  marks it; the ROM can show a message instead of jumping.

## Hand-over state, normal path (flags bit 0 clear)

### 68000

| Item | Value | Notes |
|---|---|---|
| PC | long at `$800404` | `$802000` |
| SR | `$2004` | Supervisor, **interrupt mask 0**. The condition codes are residue |
| A7 (SSP) | `$00004000` | Stack grows down from the top of the area reserved for the system |
| USP | not written | Same in both ROMs; `consensus` with the [system specification](../../../crates/top-core/src/jag/mod.rs), note 6 |
| A0 | entry address | From the jump |
| Other D and A registers | residue | Differ between ROMs. Not a contract |

All observed. The mask is 0 while every interrupt enable in `INT1` is off, so nothing is delivered until
the cartridge enables a source.

### Memory, clocks and video

Values are the last write before entry. "Never write" marks the registers that Atari tells programs to
leave alone because the console ROM sets them (official, \[2\] p. 4): for these the ROM's value is the
only one the cartridge will ever have, so an open ROM must get them right.

| Address | Register | NTSC | PAL | Never write |
|---|---|---|---|---|
| `$F00000` | `MEMCON1` | from `$800400` | same | yes |
| `$F00002` | `MEMCON2` | `$35CC` | `$35CC` | yes |
| `$F10010` | `CLK1` | not written | not written | yes |
| `$F10012` | `CLK2` | `$00B5` | `$00E2` | yes |
| `$F10014` | `CLK3` | `$0004` | `$0004` | yes |
| `$F0002E` | `HP` | `$034C` | `$0352` | yes |
| `$F00030` | `HBB` | `$06B1` | `$06AF` | yes |
| `$F00032` | `HBE` | `$007D` | `$009E` | yes |
| `$F00034` | `HS` | `$06CD` | `$06D5` | yes |
| `$F00036` | `HVS` | `$028B` | `$0259` | yes |
| `$F00054` | `HEQ` | `$030E` | K `$030E`, M `$0313` | yes |
| `$F0003E` | `VP` | `$020B` | `$026F` | yes |
| `$F00040` | `VBB` | `$01F4` | `$0258` | yes |
| `$F00042` | `VBE` | `$0018` | `$0022` | yes |
| `$F00044` | `VS` | `$0205` | `$026A` | yes |
| `$F0004A` | `VEB` | `$01FF` | `$0265` | yes, printed there as a second `VBE` |
| `$F0004C` | `VEE` | `$0006` | `$0006` | yes |
| `$F00038` | `HDB1` | `$00CB` | `$00CB` | |
| `$F0003A` | `HDB2` | `$00CB` | `$00CB` | |
| `$F0003C` | `HDE` | `$0681` | `$0681` | |
| `$F00046` | `VDB` | `$0026` | `$0026` | |
| `$F00048` | `VDE` | K `$0206`, M `$FFFF` | same | |
| `$F0004E` | `VI` | K `$0207`, M `$01F9` | K `$0207`, M `$0261` | |
| `$F00028` | `VMODE` | `$06C1` | `$06C1` | |
| `$F0002A` | `BORD1`, `BORD2` | 0 | 0 | |
| `$F00058` | `BG` | 0 | 0 | |
| `$F00020` | `OLP` | list at `$001000` | same | |
| `$F00026` | `OBF` | not written | not written | |

- The region comes from the console, not from the cartridge: bit 4 of the word at `$F14002` is 1 on NTSC
  and 0 on PAL (`official (vendor source)`, \[4\] `startup.s:192-194`, `jaguar.inc:153` and `448`).
- `VMODE` is **on**. Atari promises a running Object Processor with a list that holds only a STOP object,
  and tells programs never to switch video off; the video clock loop needs about a second to settle
  (official, \[2\] p. 4). The value and the list are observed: `OLP` points to `$001000`, where the two
  longs are `$00000000` and `$00000004`. The two halves of `OLP` are swapped: for that address
  the ROM writes one long, `$10000000`, to `$F00020` (observed).
- `VI` is a line in the vertical blank. It is set although the video interrupt is off. See
  "What cartridges have been seen to need".

### Interrupts

- `INT1`: the last write is `$0F80` (Model M and Series K, both regions). The low five bits are zero, so
  every source is disabled; bits 11:8 clear pending video, GPU, Object Processor and timer requests.
  Bit 12, the pending Jerry request, is not written as 1 there.
- `INT2`: the last write is 0. It is part of interrupt service, not of a separate setup step.
- `JINTCTRL` (`$F10020`): never written by either ROM.
- All Jaguar interrupts reach the 68000 through the vector at `$000100` (system specification, note 7).
  Both ROMs leave it pointing at their own video handler in the DRAM workspace, `$5968` in Series K and
  `$59A6` in Model M (observed). The handler was live during the animation.

### GPU and DSP

| Item | Value |
|---|---|
| GPU | stopped; `G_FLAGS` 0; `G_END` `$00070007`; `G_PC` is residue |
| DSP | stopped; `D_FLAGS` 0 in K, last write `$3E00` in M (pending-request clears only); `D_END` `$00070007`; `D_PC` is residue |
| GPU RAM | residue of the check and the animation |
| DSP RAM | the startup sound program and its data are still there |
| Blitter | no command pending: inferred, the last blitter writes belong to the finished animation. Its registers are residue |

### Jerry, sound and controllers

| Address | Register | Value |
|---|---|---|
| `$F1A150` | `SCLK` | `$00000013`, long write |
| `$F1A154` | `SMODE` | `$00000015`, long write |
| `$F1A148`, `$F1A14C` | sample output pair | 0 |
| `$F10000`, `$F10002` | first timer pair | 0, stopped |
| `$F14000` | `JOYSTICK` | K `$8107`, M `$8177` |

In `JOYSTICK`, bit 15 enables the outputs and the low byte is the output latch that selects controller lines
(official, \[1\] p. 82). Bit 8 turns audio on, which is mute after power-on until then (official, \[2\] p. 4).
The low byte is what the ROM's last controller read left there (inference).

### DRAM

| Range | Content at entry |
|---|---|
| `$000000–$0000FF` | K writes the longs at `$0` (0) and `$4` (`$00E00008`, in the console ROM) and no other vector. In M all of it reads 0 |
| `$000100` | the video handler, above |
| `$000104–$0003FF` | K does not write it. In M it reads 0 |
| `$000400–$00043B` | the code that wrote `MEMCON1` and jumped to the cartridge |
| `$000440–$000FFF` | reads 0, including `$000804` |
| `$001000` | the STOP list |
| `$003F40–$003FFF` | stack residue |
| `$004800` or `$005000` up | firmware workspace, `$5000–$18DFF` and smaller pieces |
| above `$0FE000` | picture data left by the animation, not contiguous |

All observed. The emulator clears DRAM and presets the vectors (\[5\]
`src/core/jaguar.c:1577-1584` and `1612`), so "reads 0" does not prove that a stock
ROM clears the area, and memory that nobody wrote holds whatever the chips powered up with on a console.
In Series K NTSC only, `$0000FC` held an unrelated value. Atari tells programs to use
no DRAM below `$4000`, because the development system's debugger uses it (official, \[3\] pp. 6 and 8). That a
program therefore cannot count on what a retail ROM leaves there is an inference.

## Hand-over state, short path (flags bit 0 set)

Same as the normal path except for the following (observed):

| Item | Short path |
|---|---|
| SR | `$2704`: **interrupt mask 7** |
| D0, D1 | `$03D0DEAD`, 1. The first long of GPU RAM also holds `$03D0DEAD`, the "accepted" result |
| `HDB1`, `HDB2`, `HDE` | `$00A6`, `$00A6`, `$06A0` |
| `VDB` | `$002E` |
| `VDE` | K `$01F0` NTSC, `$020E` PAL; M `$FFFF` |
| `HEQ` | K `$0310` NTSC, `$0313` PAL; M `$030E` NTSC, `$0313` PAL |
| `VI` | K not written; M `$01F9` NTSC, `$0261` PAL |
| `VMODE`, `INT1`, `INT2` | not written by either ROM |
| `OLP` | K not written; M points to `$036FF0` |
| `SCLK`, `SMODE` | K not written. M writes *words* at the addresses of the upper halves, `$0004` and `$0015` (U-3875) |
| `JOYSTICK` | K not written; M `$0100` |
| Vector `$100` | not installed by either ROM |

So a cartridge that sets the flag gets a machine without video, without a video handler and, in Series K,
without audio. A cartridge that works on both ROMs with the flag set needs none of those.

## What cartridges have been seen to need

These come from the behaviour of \[5\] and of the replacement ROM \[7\], not from a stock ROM. They are
witnesses of what software tolerates. Each is `single-source (Virtual Jaguar)`.

- **`VI`.** At least one commercial cartridge enables the video interrupt without writing `VI` and waits
  forever if `VI` holds a line that never comes. \[5\] sets the stock value `$0207` for it, and changed
  \[7\] for the same reason.
- **`$000804`.** At least one is said to wait until firmware has set this long (\[5\]
  `src/core/jaguar.c:168-184`). This **disagrees** with the observation: `$000804` read 0 after both
  stock ROMs. Which of the two is wrong, or what else sets it, is open (U-3807).
- **Startup sound program.** Some cartridges are reported with faulty sound only when the stock ROM did
  not run. Copying the program alone did not repair them. The cause is open (U-3809).
- **State that turned out not to matter** for the two test cartridges run with \[7\]: video off, SSP
  `$1FFFF0`, SR `$2700`, registers all zero, and no sound program. Two cartridges are a weak sample, and
  Atari's documents forbid the first of these.

## Required end state for an open ROM

End states only. The order is the implementer's, except where a line says otherwise.

1. `MEMCON2`, `CLK2`, `CLK3` and every "never write" video register hold the table's value for the
   console's region. For PAL `HEQ` either value is stock; use `$0313`, which Model M leaves in both paths.
2. `MEMCON1` is `$1861 | (byte at $800400 & $1E)`. The write and everything after it run from DRAM.
3. Video is on, `VMODE` `$06C1`, border and background black, and `OLP` points to a list whose only object
   is a STOP object. It has been on for about a second before entry, the time the video clock needs to
   settle (\[2\] p. 4).
4. `HDB1`, `HDB2`, `HDE` and `VDB` hold the normal-path values. `VDE` is `$FFFF` or `$0206`; both are stock.
5. `VI` is `$0207` or the Model M value for the region. It is never 0 and never beyond `VP`.
6. `INT1` enables are all off with nothing pending, and `JINTCTRL` enables are off, as in "Interrupts" above.
7. `$000100` points to a handler **in DRAM** that clears the pending `INT1` bits, writes `INT2` and
   returns (interrupt route: system specification, note 7). The other exception vectors point to code in DRAM too, below `$4000`.
8. GPU and DSP are stopped, `G_FLAGS` and `D_FLAGS` are 0, `G_END` and `D_END` are `$00070007`.
9. `SCLK` is `$13` and `SMODE` is `$15`, by long writes. The sample pair is 0 and Jerry's timers are 0.
10. `JOYSTICK` is `$8107` (Series K) or `$8177` (Model M): outputs on, audio on. Both are stock.
11. SSP is `$4000`, A0 holds the entry address, and SR is `$2000`. Mask 0 is the stock normal path; a
    cartridge that enables a source without lowering the mask works only with it.
12. The 68000 jumps to the long at `$800404`.

Free choices, because the stock ROMs differ or no document promises the value: the other registers, USP,
the contents of DRAM, GPU RAM and DSP RAM. Fill them with fixed values, so that every start is the same.
Do not leave `$03D0DEAD` in GPU RAM unless a cartridge is shown to need it; it would claim a check that
did not run.

With flags bit 0 set, skip any animation and leave the **same** end state. It is a superset of the short
path apart from the interrupt mask, and every enable is off.

## Claims

| # | Statement | Source | Confidence |
|---|---|---|---|
| 1 | `MEMCON1` low bits come from bits 4:1 of the byte at `$800400`, over `$1861` | observed, six header values, K; `$04` also on M; \[5\] `jaguar.c` "MEMCON1 auto-detect" and \[7\] agree | consensus |
| 2 | `ROMWIDTH` 0–3 = 8, 16, 32, 64 bits; `ROMSPEED` 0 = 10 cycles | \[1\] p. 12 | official |
| 3 | `$800404` is the entry address | observed; \[7\] | consensus |
| 4 | Flags bit 0 selects the short path | observed on K and M; \[7\] | consensus |
| 5 | Program code starts at `$802000` | \[2\] p. 32, \[3\] pp. 6 and 8 | official |
| 6 | Registers a program must not write | \[2\] p. 4 | official |
| 7 | Register values, Series K NTSC | observed in \[5\] and \[6\] | consensus |
| 8 | Register values, other ROM and region pairs | observed in \[5\] | single-source (stock ROM in Virtual Jaguar) |
| 9 | SR, SSP, registers and DRAM at entry | observed in \[5\] | single-source (stock ROM in Virtual Jaguar) |
| 10 | Video on with a STOP-only list; audio mute until `JOYSTICK` bit 8 | \[2\] p. 4; observed | official |
| 11 | Programs use no DRAM below `$4000`; written about the development system | \[3\] pp. 6 and 8 | official |
| 12 | `G_END`, `D_END`, `VI`, stack, display window, `OLP`, `INT1` and `VMODE` are set again by Atari's own startup code | \[4\] `startup.s:101-124,166-244` | official (vendor source) |

Claim 12 explains why most cartridges are insensitive to the free values: programs built on that code set
them again. It leaves alone only what claim 6 lists, plus sound, `JOYSTICK` and the vectors it does not use.

## Divergences between references

- **`$000804`** — see above. \[5\] fills it with ones when it starts without a console ROM; the stock ROMs
  left it 0.
- **`VMODE`** — \[7\] hands over with video off. Atari's document and both stock ROMs say on. Follow the
  stock ROMs.
- **`VEB`** — \[2\] p. 4 prints `VBE` for both `$F00042` and `$F0004A`. By address the second is `VEB`.

## Open questions

- Released cartridges with a `$400` byte other than `$04`: U-3805.
- Flag bits 31:1, and header fields read later by software: U-3806.
- Low DRAM and vectors on a console, and `$000804`: U-3807.
- `VI`, `VDE` and `HEQ` differ between the ROMs. Whether a cartridge depends on one of them: U-3808.
- Which cartridges use sound code or data left in DSP RAM: U-3809.
- What Model M's word writes to the upper halves of `SCLK` and `SMODE` do: U-3875.

## Test expectations

Checks for the open ROM. Each reads the machine at the first instruction fetched from the cartridge.

1. With `$04040404`, `MEMCON1` is `$1865`. With each other byte in the table, the table's value.
2. In each region every "never write" register equals the table.
3. An entry address other than `$802000` is honoured.
4. A cartridge with `$FF` from `$800000` to `$8003FF` and valid fields at `$400` and `$404` starts.
5. A cartridge that only writes `$0001` to `INT1` gets a vertical interrupt every field, returns from it,
   and keeps running with `ROMWIDTH` 0, 1 and 2.
6. `OLP` points to a STOP object and no line of the picture shows anything but black.
7. A sample pair written with no other sound setup is heard. This checks `SCLK`, `SMODE` and `JOYSTICK`.
8. Two starts leave identical DRAM, GPU RAM and DSP RAM.
9. With flags bit 0 set, the state is the same and entry comes earlier.

## References

- \[1\] *Jaguar Software Reference Manual — Tom and Jerry*, V10 edition, in jag-docs (asterick)
  @`6feed689e189c7462edf57c77671183f2add5eb9`, `docs/sources/SoftRef_V10.pdf`.
- \[2\] *Technical Reference Manual*, V10 edition, same repository, `docs/sources/TechRef_V10.pdf`.
- \[3\] *Technical Overview*, V10 edition, same repository, `docs/sources/TechOver_V10.pdf`.
- \[4\] Atari startup source, in jaguar-sdk (cubanismo)
  @`b806b6fb8c8f18f3a0e7ce1eef841a0a212bf480`, `jaguar/startup/startup.s` and
  `jaguar/include/jaguar.inc`. Vendor source.
- \[5\] Virtual Jaguar libretro @`128e158ea460cdf0ff76b1341b7ff12f1bc6c78e`, `src/core/jaguar.c`:
  `168-184` (`$0804`), "MEMCON1 auto-detect from cart header" and "Vertical interrupt line" in the start
  without a console ROM (`1715` and `1748`), and `src/core/file.c:886-899`. Local copy with a write log for the observations.
- \[6\] MAME 0.289, `jaguar` driver, run with a write log; no source of it is cited here.
- \[7\] Replacement console ROM carried by \[5\], `src/bios/budboot/`. Used only as a witness of what
  software tolerates.
