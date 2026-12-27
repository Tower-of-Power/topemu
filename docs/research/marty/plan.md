# FM Towns Marty — implementation plan

Status: plan r1, 2026-12-24. Slug `marty`. Unknown range `U-4700..U-4799`.
Research: [README.md](README.md). Scope: FM Towns Marty, Marty 2 and TC Marty
as one machine; the Car Marty as an optional last step. The FM Towns computers
are out of scope.

## Session and media status

- Milestones 1 and 2 and rows 76 to 79 of milestone 3 provide the machine,
  picture, sound and state codec.
- SESS1 and LIB1 (rows 85 and 86) add a host session and runtime row, Towns
  boot-sector evidence, ordered disc playlists and floppy identification.
  Desktop launch and live media changes belong to DESK1.
- MACH4 (row 80) saves settings RAM, backup RAM and the clock per console.
  Floppy writes and the player's protection switch follow the individual
  image across launches in `marty-floppy-<sha256>.topw`. The family body
  stores track and clock-bit differences ([ADR-0070](../../adr/0070-save-media.md)
  §2.6). Only the disk mounted at launch is connected.
- **Without a row yet:** a disc, an IC card and a keyboard connected to the machine
  (`top-marty` has the devices), and a change of floppy while the machine runs.
- **Accepted limit:** a state has up to 5 MiB of memory, above the 4 MiB of
  [ADR-0071](../../adr/0071-large-states.md). Rewind is off by default and
  run-ahead is not listed until the family has measured rows.
- **PERF1 (row 90):** measured on Shiki (Intel N100, CPU 3, commit
  `242599605`) with `top-bench marty` (see
  [docs/tools/top-bench.md](../../tools/top-bench.md)): 15.91–16.23 ms/field
  (1.03×–1.05× real time, 95.3%–97.3% of the 16.683 ms field budget, 11.09B
  host instructions/emulated second). That justifies a Play profile
  (`PLAY1` / `PLAY2`) for Milestone 5.
- **COMPAT1 (row 89):** media-hash-keyed compatibility table at
  [docs/compatibility/marty.md](../../compatibility/marty.md), distinguishing
  synthetic verification on `main` from unverified retail firmware and media.

## 1. Decisions

| # | Decision | Alternative rejected |
|---|---|---|
| D1 | Order of authority: the ranges of `fmtowns-tests`, which their author states were measured on a Marty 2, then the databook, then Geartowns as reference emulator, then Tsugaru, MAME and the MiSTer core. Geartowns and the tests have one author and count as one voice. No run log is published, so their values stay `single-source` (U-4718) and the tests that cover them carry that tag. | MAME as the reference: its console driver is marked as not working. Tsugaru: strong on the computers, but its console timing is not measured. |
| D2 | The processor is its own chip crate, `top-i386`. It implements the whole 386 without a coprocessor: real, protected and virtual 8086 mode, paging, task switch, debug registers. The census (research, section 3.2) orders the work and does not cut it. | Only what the library uses: nobody has published that list (U-4700), and both processor test suites cover everything. |
| D3 | What the 8086 family shares goes to a small library crate, `top-x86`: flag arithmetic for 8, 16 and 32 bits and the 16-bit effective-address forms, as pure functions. `top-v30mz` and `top-i386` both name it. It is written from the working helpers of `top-v30mz`, by that crate's owner, against the interface of section 2.1. It uses the new `library` layer (KERNEL-GAP 8). | `top-i386` depending on `top-v30mz`: two chips would be tied together, and only a few pure functions are common. A copy in each crate: two places to fix. |
| D4 | The exact interpreter runs one instruction per step and reports each bus access with its clock offset. The board brings the devices up to that point first. | One step per clock: the internal sequence of the 386 is not documented, so it would be invented. |
| D5 | Each kind of operation has a stated commit point. A plain instruction changes registers only when it can no longer fault. A repeated string instruction commits after each element, so finished elements survive a fault. A task switch has the documented point after which a fault belongs to the new task. Memory already written stays written. | Saving and restoring the whole register file around each instruction: it costs time and hides order mistakes. |
| D6 | Timing is manual clocks, plus a prefetch and 16-bit bus model, plus board waits. The 16 loops of `fmtowns-tests` are the acceptance test. | Copying the fitted wait table of the reference emulator: it has no explanation, and it is another project's work. |
| D7 | Interrupt controller, interval timer, DMA, serial, floppy controller, clock chip and electronic volume are seven generic chip crates with nothing about the console in them. | Modules of the family crate: other PC-style systems could not use them. |
| D8 | The board logic is the family crate `top-marty`: maps, video, sprites, CD controller, console timers, pads. | One crate per block: no other system uses them. |
| D9 | The video field is fixed at 262.5 lines of 1560 clocks at 270/11 MHz. The display controller walks inside it. The clock value is `inferred`; it fits the ranges of the tests. | Deriving the field from the controller registers, as on the computers: the console tests contradict it. |
| D10 | One integer clock grid of 34 560 000 000 Hz holds the processor, timers, FM, PCM, video and CD sectors. Rates that do not fit (CD audio samples, the 32 768 Hz clock chip, the controller's other dot clocks) use an exact rational accumulator with its remainder in the state, never a rounded period. | A grid that also holds 44.1 kHz: 49 times finer for no visible gain. Fractional clocks: they drift. |
| D11 | Sprites are drawn into video memory over time, with the rate and the slow-down that the tests expect. | Composing sprites at output: software sees the busy flag and the half that is being drawn. |
| D12 | The CD drive answers at command level, with timed states and a three-sector buffer. | Emulating the drive's own processor: its program is not available. |
| D13 | The channel logic of the Mega CD's PCM core becomes the common part. Each board keeps its own bus and output stage, since the console part has another name (U-4706). Mega CD output and state must not change; if the state layout must, its version rules apply. | A second PCM core: the register model is the same. |
| D14 | The user supplies the firmware. Both packagings are accepted and each part is identified by its own hash. A manifest per model names required and optional roles, byte order and what an absent part does (the 20-dot font exists in one packaging only). | Firmware-free start: software depends on the system ROM and on the operating system in ROM. The free replacement is studied in FW1. |
| D15 | Settings RAM, backup RAM and the clock are console storage, shared by all titles. Floppy writes go to an overlay and never change the user's image. | Settings per title: the console has one of each. |
| D16 | The disc drive, the floppy drive, the card slot and the two pad ports are connections, in the sense of [ADR-0041](../../adr/0041-pluggable-connections-mega-drive.md). | Fixed devices. |
| D17 | Exact profile first. Play is decided by PERF1. | Writing a block engine before the interpreter is proven. |
| D18 | Unknowns never block. Where the reference emulator models the behaviour, the code follows it. Where no source does, the unknown states a choice before the code is written. Both name the test that would settle it. | Waiting for measurements. |

### How much of the 386

The honest answer: the console certainly uses real mode and 32-bit protected
mode with descriptors, privilege levels and exceptions. Paging is probable,
because the native software runs under a DOS extender. Virtual 8086 mode and
the hardware task switch are possible. No published source settles these three
(U-4700). The coprocessor is absent. The plan implements all of it, in this order:
real mode, protected mode, gates, paging, virtual 8086, tasks. CENSUS1 adds
the counters early, and CENSUS2 runs the system ROM alone. A run that reaches
a missing feature stops and names it, which tells us what to build next. A
feature that no run has shown is not proven unused: the census changes the
order, never the scope.

## 2. Crate map

| Crate | Layer | Content |
|---|---|---|
| `top-x86` | library | pure functions shared by the 8086 family: flag arithmetic, 16-bit effective-address forms |
| `top-i386` | chip | registers, decoder, execution, descriptors, paging, interrupts, tasks, clocks, prefetch, disassembler, census counters |
| `top-i8259`, `top-i8253`, `top-upd71071`, `top-i8251`, `top-mb8877`, `top-msm58321`, `top-mb87078` | chip | one support chip each, generic interface |
| `top-opn2` (existing) | chip | FM chip in its YM3438 form |
| `top-audio` (existing) | chip | PCM core after the split of D13 |
| `top-disc` (existing) | chip | disc images |
| `top-marty` | family | clock constants, memory and port maps, video, sprites, sound wiring, CD controller, drive, console timers, pads, keyboard, firmware set |
| `top-machine-marty` | machine | assembly, scheduler, picture and sound out, state file, session glue |

Dependencies: `top-i386` → `top-x86`, `top-state`. `top-x86` → nothing. Each
support chip → `top-state`. `top-marty` → the chip crates and `top-state`.
`top-machine-marty` → `top-i386`, `top-marty`, plus `top-core`, `top-time`,
`top-audio`, `top-bus`, `top-disc`.

### 2.1 Interface of `top-x86`

What `top-i386` needs, and what each function must do.

All functions are pure, `const` where possible, `no_std`, without panics.
Values and flags travel as `u32`. A flags word goes in and comes out whole:
bits a function does not name are returned unchanged, so a 16-bit `FLAGS`
register fits after a cast. Operands may have garbage above the width;
functions mask them. Results are zero above the width.

```rust
pub const CF: u32 = 0x0001;  pub const PF: u32 = 0x0004;
pub const AF: u32 = 0x0010;  pub const ZF: u32 = 0x0040;
pub const SF: u32 = 0x0080;  pub const OF: u32 = 0x0800;

pub enum Width { Byte, Word, Dword }
impl Width {
    pub const fn bits(self) -> u32;             // 8, 16, 32
    pub const fn bytes(self) -> u32;            // 1, 2, 4
    pub const fn mask(self) -> u32;             // FF, FFFF, FFFF_FFFF
    pub const fn sign(self) -> u32;             // 80, 8000, 8000_0000
    pub const fn sign_extend(self, value: u32) -> u32; // to 32 bits
}

pub struct Flagged { pub value: u32, pub flags: u32 }

pub const fn szp(flags: u32, value: u32, width: Width) -> u32;
pub const fn add(flags: u32, a: u32, b: u32, carry: bool, width: Width) -> Flagged;
pub const fn sub(flags: u32, a: u32, b: u32, borrow: bool, width: Width) -> Flagged;
pub const fn logic(flags: u32, value: u32, width: Width) -> Flagged;
pub const fn binary(flags: u32, op: u8, a: u32, b: u32, width: Width) -> (Flagged, bool);
pub const fn step(flags: u32, value: u32, down: bool, width: Width) -> Flagged;
pub const fn shift(flags: u32, op: u8, value: u32, count: u8, width: Width) -> Flagged;

pub enum Base16 { None, Bx, Bp }
pub enum Index16 { None, Si, Di }
pub enum Disp16 { None, Byte, Word }
pub struct Ea16 { pub base: Base16, pub index: Index16, pub disp: Disp16, pub stack: bool }
pub const fn ea16(modrm: u8) -> Option<Ea16>;
impl Ea16 {
    pub const fn offset(self, bx: u16, bp: u16, si: u16, di: u16, disp: u16) -> u16;
}
```

| Function | Contract, the same for the three widths |
|---|---|
| `szp` | SF is the top bit of the width, ZF is set for a zero result within the width, PF is set when the low **byte** has an even number of ones (also for 16 and 32 bits). |
| `add` | `a + b + carry`. CF is the carry out of the width's top bit; for 32 bits it needs a 33rd bit, so no plain `u32` compare. AF is the carry out of bit 3. OF is signed overflow at the width. SF, ZF, PF from the result. |
| `sub` | `a - b - borrow`. CF is the borrow; `b = FFFF_FFFF` with a borrow at 32 bits must not wrap to zero. AF is the borrow into bit 3 from bit 4. OF is signed overflow. SF, ZF, PF from the result. `CMP`, `NEG` (`0 - x`), `SCAS` and `CMPS` use it. |
| `logic` | Returns `value` masked. CF and OF clear; SF, ZF, PF from the result. AF is undefined in the manuals: it is cleared. |
| `binary` | `op` bits 2..0 select `ADD OR ADC SBB AND SUB XOR CMP`; `ADC` and `SBB` take CF from `flags`. The `bool` says whether the result is stored (false for `CMP` only). |
| `step` | `INC` / `DEC`: `add` / `sub` of one with CF kept. |
| `shift` | `op` bits 2..0 select `ROL ROR RCL RCR SHL SHR SHL SAR`. `count` arrives after the processor's own masking and may be up to 255; it can exceed the width. A count of zero returns value and flags unchanged. `RCL` / `RCR` rotate through CF (9, 17 or 33 positions). CF is the last bit moved out. Rotates change CF and OF only. Shifts also set SF, ZF, PF. AF is unchanged. OF for a count of one: left forms, new top bit differs from new CF; `SHR`, the old top bit; `SAR`, clear; `ROR` / `RCR`, the two new top bits differ. For larger counts OF is undefined in the manuals: the same rule is applied to the last single step. |
| `ea16` | `None` when mode is 3. `rm` 0..7 is BX+SI, BX+DI, BP+SI, BP+DI, SI, DI, BP, BX. Mode 0 with `rm` 6 has no register and a word displacement. Mode 1 has a byte displacement (the caller sign-extends it), mode 2 a word. `stack` is true when BP takes part: the default segment is then SS. |
| `Ea16::offset` | Sum modulo 65536 of the named registers and `disp`; `disp` is zero when there is none. |

Each processor corrects undefined flags on its own side, after the call:
they differ per chip, and the crate names no chip. For the same reason these
stay outside: multiply, divide (the accepted quotient range differs), decimal
adjust, `SHLD` / `SHRD`, bit tests, clocks, prefetch, segments, 32-bit
addressing and the opcode tables.

Tests in the crate: every pair of 8-bit operands with both carries against a
bit-by-bit model, edge values for 16 and 32 bits, all shift operations for
counts 0 to 255 at the three widths against one-bit steps, and the 256
`ModRM` bytes.
## 3. Foundations asked from the shared architecture

| # | Need | Status |
|---|---|---|
| KERNEL-GAP 1 | A time domain of 34 560 000 000 Hz, inferred from the clock tree of the research (2160 ticks per processor clock, 1408 per video clock, 28 125 per 1.2288 MHz clock, 460 800 000 per CD sector) and a machine tag. A 64-bit counter lasts about 17 years. | Numbers assigned by the guardian at integration. |
| KERNEL-GAP 2 | Debugger addresses for a segmented processor with paging: `CS:EIP`, linear and physical forms of one address, breakpoints on any of them, and a disassembler that is told the code size (16 or 32 bits). | New. The WonderSwan asks for the simple form (its gap 2); this is the full one. |
| KERNEL-GAP 3 | Console-scoped persistent storage for settings RAM, backup RAM and the clock. | Same need as WonderSwan gap 4. |
| KERNEL-GAP 4 | Floppy as media: image identification, a write overlay, insert and eject while running, more than one disk per title. | New: no floppy media exists in the repository. |
| KERNEL-GAP 5 | A firmware set made of several files, with alternative packagings and identification by part. | Each family has its own firmware type today; a shared form is needed for the library screen. |
| KERNEL-GAP 6 | Two media drives of different kinds in one session (CD and floppy), plus a card slot. | Check against [ADR-0041](../../adr/0041-pluggable-connections-mega-drive.md). |
| KERNEL-GAP 7 | Mouse and keyboard as console controllers. | Mouse and keyboard exist in other families; check that one session can bind both with a pad. |
| KERNEL-GAP 8 | A layer for shared pure code below the chips, so that chip crates may name `top-x86`. | Granted: the architecture lint gets the layer `library` (no clock, no bus, names no chip). Crates add the dependency once that change is merged. |

Milestone 1 needs only gap 8, and milestone 2 needs none.

## 4. Work breakdown

Sizes compare the tickets with each other: S is one small topic, M is one
device or one instruction group, L has several parts that must land together.
Order is dependency order. Tickets that do not depend on each other can run in
parallel.


### Milestone 1 — processor, support chips and maps

Needs only the lint exception of kernel gap 8, inside INT0-A; issues exist.

| # | Ticket | Size | Depends on |
|---|---|---|---|
| 1 | REF: reference emulator pinned and read for the open questions | S |  |
| 2 | SPEC-CPU: complete 80386SX header specification | M |  |
| 3 | INT0-A: shared 8086-family library `top-x86` | S |  |
| 4 | INT0-B: `top-i386` enters the workspace | S | INT0-A |
| 5 | INT0-C: `top-marty` enters the workspace | S |  |
| 6 | CPU1: registers, segment caches, modes, bus interface | M | INT0-B, SPEC-CPU |
| 7 | CPU2: decoder: prefixes, one-byte and two-byte maps, SIB | M | CPU1 |
| 8 | CPU3: moves, arithmetic and logic, stack, control flow | L | CPU2 |
| 9 | CPU4: shifts, rotates, double shifts and bit instructions | M | CPU2 |
| 10 | CPU5: multiply, divide and decimal adjust | M | CPU2 |
| 11 | CPU6: string and port instructions | M | CPU3 |
| 12 | CPU7: real-mode interrupts, exceptions, halt and single step | M | CPU3 |
| 13 | CPU8: protected mode: descriptor loads, limits, types, privilege | L | CPU3 |
| 14 | CPU9: far transfers, call gates, stack switch, returns | L | CPU8 |
| 15 | CPU10: protected-mode interrupts, gates, double fault, shutdown | M | CPU7, CPU9 |
| 16 | CPU11: paging | L | CPU8 |
| 17 | CPU12: virtual 8086 mode | M | CPU10, CPU11 |
| 18 | CPU13: hardware task switch | M | CPU10, CPU11 |
| 19 | CPU14: debug and test registers | M | CPU10, CPU11 |
| 20 | CPU15: absent coprocessor, `LOCK`, undefined opcodes | S | CPU7 |
| 21 | CPU16: instruction clocks | M | CPU5, CPU6, CPU10 |
| 22 | CPU17: prefetch queue and 16-bit bus cycles | L | CPU16 |
| 23 | CPU-DIS: disassembler | M | CPU2 |
| 24 | CPU-T1: one-instruction vector harness | M | CPU3 |
| 25 | CPU18: results the manuals leave undefined | M | CPU4, CPU5, CPU-T1 |
| 26 | CPU-T2: self-checking image harness | S | CPU11, CPU12, CPU13 |
| 27 | CENSUS1: 386 feature census counters | S | CPU8 |
| 28 | PIC1: `top-i8259`: interrupt controller | M |  |
| 29 | PIT1: `top-i8253`: interval timer | M |  |
| 30 | DMA1: `top-upd71071`: DMA controller | M |  |
| 31 | UART1: `top-i8251`: serial interface | S |  |
| 32 | FDC1: `top-mb8877`: floppy controller, seek commands | M |  |
| 33 | FDC2: `top-mb8877`: read, write and format commands | L | FDC1 |
| 34 | RTC1: `top-msm58321`: clock chip | S |  |
| 35 | VOL1: `top-mb87078`: electronic volume | S |  |
| 36 | SOC1: memory map, banks and open bus | M | INT0-C |
| 37 | SOC2: port decode, reset cause, power, identification, settings RAM and backup RAM | M | SOC1 |
| 38 | SOC3: console timers: free-running counter, second interval timer, 1 µs wait | S | SOC2 |
| 39 | IRQ1: interrupt lines and timer interrupt control | S | PIC1, PIT1, SOC3 |

### Milestone 2 — picture, sound, media and input

No kernel gap; opens when SOC2, PIC1 and DMA1 are closed.

| # | Ticket | Size | Depends on |
|---|---|---|---|
| 40 | VID1: field generator: 262.5 lines, sync status, vertical interrupt | M | SOC2 |
| 41 | VID2: display controller registers and display windows | M | VID1 |
| 42 | VID3: layer fetch in the 4, 8 and 16-bit formats | M | VID2 |
| 43 | VID4: fetch start, zoom, line offset, address wrap and carry | M | VID3 |
| 44 | VID5: palettes, output control, priority, transparency | M | VID3 |
| 45 | VID6: write mask and processor access to video memory with waits | S | VID3 |
| 46 | VID7: 24 and 31 kHz modes in the television field | M | VID4 |
| 47 | VID8: FM-R planar window and its registers | M | VID6 |
| 48 | VID9: text RAM, kanji RAM and font ports | S | VID8 |
| 49 | SPR1: sprite engine: clear, walk, busy flag, half flip | M | VID1 |
| 50 | SPR2: sprite drawing: transforms, half size, colour tables, clip | M | SPR1 |
| 51 | SPR3: offsets, semi-transparency, order | S | SPR2 |
| 52 | SPR4: sprite slow-down under processor access | S | SPR1, VID6 |
| 53 | SND1: FM chip wiring, latched status, clock | S | SOC2 |
| 54 | SND2: PCM: common channel logic with the Mega CD part, own output stage; Mega CD output and state unchanged | M | SOC2 |
| 55 | SND3: PCM block interrupts and the sound interrupt line | S | SND2, IRQ1 |
| 56 | SND4: mixer: volumes, gates, levels, filters | M | SND1, SND2, VOL1 |
| 57 | SND5: converter FIFO and buzzer | S | SND4, PIT1 |
| 58 | WIR1: DMA channel wiring and address translation | S | DMA1, SOC1 |
| 59 | CD1: CD controller: status, command queue, answers, interrupt | M | SOC2, IRQ1 |
| 60 | CD2: sector reads, three-sector buffer, processor and DMA transfer | M | CD1, WIR1 |
| 61 | CD3: table of contents and sub-Q | S | CD1 |
| 62 | CD4: audio play, stop, pause, resume | M | CD1, SND4 |
| 63 | CD5: drive timing: spin-up, seek, read start | M | CD2 |
| 64 | CD6: errors, open lid, disc change, subcode ports | S | CD2 |
| 65 | FDD1: floppy drive: motor, side, clock, ready, disk change | M | FDC2, WIR1 |
| 66 | FDD2: floppy images: sector dump and D88, read | M | FDD1 |
| 67 | FDD3: floppy writes and format as an overlay | M | FDD2 |
| 68 | ICC1: IC card window, attribute memory, status | S | SOC1 |
| 69 | PAD1: console pad with Zoom, and six-button pad | S | SOC2 |
| 70 | PAD2: mouse | S | PAD1 |
| 71 | KEY1: keyboard controller | M | SOC2, IRQ1 |
| 72 | KEY2: keyboard key map and repeat | S | KEY1 |
| 73 | SER1: the console has no serial port: open ports, no interrupt 2 | S | IRQ1 |
| 74 | BOOT1: firmware manifest per model: roles, byte order, part hashes, optional parts | M | SOC1 |
| 75 | FW1: research: does the free system ROM start on the console map | S | BOOT1 |

### Milestone 3 — machine, boot and session

Needs kernel gaps 1, 3, 4 and 5.

| # | Ticket | Size | Depends on |
|---|---|---|---|
| 76 | INT0-D: `top-machine-marty` is created in the workspace; clock domain and machine tag | S | INT0-B, INT0-C |
| 77 | MACH1: machine assembly and scheduler | L | INT0-D, CPU17, IRQ1, WIR1, VID5, SND4, CD2 |
| 78 | MACH2: bus sharing: DMA, sprites, video memory waits, refresh | M | MACH1, SPR4 |
| 79 | MACH3: state file, snapshots, identity tests | M | MACH1 |
| 80 | MACH4: settings RAM, backup RAM, clock and floppy persistence | M | MACH1, FDD3, RTC1 |
| 81 | BOOT2: system ROM runs to its menu | M | MACH1, BOOT1, PAD1, KEY1, RTC1, FDD1, CD1, SPR2, VID9 |
| 82 | BOOT3: CD and floppy boot | M | BOOT2, CD2, CD3, CD5, FDD2 |
| 83 | CENSUS2: census run: system ROM only | S | CENSUS1, MACH1, BOOT1 |
| 84 | CENSUS3: census runs: CD boot, floppy boot, library sample | M | CENSUS2, BOOT3 |
| 85 | SESS1: session and facade row | M | MACH1 |
| 86 | LIB1: disc and floppy identification, several discs per title | M | SESS1 |
| 87 | TEST1: the public test discs, group by group, with their ranges as the contract | L | BOOT3, MACH2, CD4, CD6, SND3, SND5, SPR4, VID7 |
| 88 | TEST2: comparison runs against the reference emulator | M | BOOT3 |
| 89 | COMPAT1: compatibility table keyed by media hash ([`docs/compatibility/marty.md`](../../compatibility/marty.md)) | M | LIB1 |
| 90 | PERF1: cost measurement and the Play decision | S | BOOT3 |

### Milestone 4 — desktop and debugger

Needs kernel gaps 2, 6 and 7.

| # | Ticket | Size | Depends on |
|---|---|---|---|
| 91 | DESK1: desktop entry, firmware set, CD and floppy drives, media swap | M | SESS1, LIB1 |
| 92 | DESK2: controls: pad, six-button pad, mouse, keyboard | M | DESK1, PAD2, KEY2 |
| 93 | DESK3: options: picture output and sound levels | S | DESK1 |
| 94 | DBG1: processor view: segments, modes, breakpoints, watchpoints | L | SESS1, CPU-DIS |
| 95 | DBG2: descriptor tables, task-state, page tables, interrupt table | M | DBG1 |
| 96 | DBG3: video: controller registers, layers, palettes, sprites | M | SESS1 |
| 97 | DBG4: sound: FM, PCM channels, wave RAM, volumes | M | SESS1 |
| 98 | DBG5: CD and floppy: commands, buffer, head position; timers, DMA, interrupts | M | SESS1 |

### Milestone 5 — speed and extras

Optional; decided after PERF1 and TEST1.

| # | Ticket | Size | Depends on |
|---|---|---|---|
| 99 | PLAY1: Play profile: predecoded blocks for the processor | L | PERF1 |
| 100 | PLAY2: Play profile: line renderer with fallback to the exact one | L | PERF1 |
| 101 | RAM1: RAM expansion and its option | S | SESS1 |
| 102 | CAR1: Car Marty: map, ROM set, absent floppy | M | BOOT2 |
| 103 | PCC1: IC card images and card modem research | M | ICC1 |
| 104 | CDS1: measured seek curve and drive sounds | S | CD5 |
| 105 | ENH1: enhancements: sprite limit off, faster CD, higher processor clock | M | TEST1 |

Total: 105 tickets (34 S, 60 M, 11 L). Issues are created for milestone
1 only.

The skeletons of `top-i386` and `top-marty` are written before milestone 1,
outside the workspace. The INT0 tickets make them members.

## 5. Execution profiles

- **Exact**: the interpreter with per-access offsets, prefetch and bus model, dot-level video, timed sprites. It always exists and is the reference for every other engine (and required for Hardcore, Ranked, and Verify integrity claims).
- **Play**: **authorized by PERF1.** On Intel N100 (Shiki CPU 3, commit `242599605`, headless `top-bench marty`), Exact ran at 15.9067–16.2259 ms/field (1.03×–1.05× real time, 95.3%–97.3% of the 16.683 ms field budget, ~185.0M host instructions/field), leaving under 0.8 ms/field of headroom before desktop rendering, CD-ROM DMA, or 640 × 480 high-rate modes. Milestone 5 therefore proceeds with predecoded 386SX blocks (`PLAY1`) and a line renderer with fallback to Exact (`PLAY2`), both governed by [docs/process/FAST-PATHS.md](../../process/FAST-PATHS.md) and tested against Exact before being offered.

## 6. Debugger and desktop

- Debugger: `CS:EIP` stepping, breakpoints by segmented, linear and physical address, port watchpoints, descriptor and page tables, task state, interrupt controllers, timers and DMA, layers, palettes and sprites, FM and PCM channels with wave RAM, CD command log and buffer. Family commands go in `crates/top-host-api/src/debug/family/marty.rs`.
- Desktop: one sidebar entry; firmware set screen; CD and floppy drives with swap while running; pad with Run, Select and Zoom, six-button pad, mouse, keyboard.
- RAM1 exposes `marty.ram` to `Console::open_with_options` and the running session.
  The choices are `2mib` (default) and `4mib` (with the card, U-4711 and U-4764).
  DESK1 can publish the same schema when the desktop starts the family.
- Strings: `locales/<lang>/marty.ftl`.

## 7. Risks

1. **Processor size.** The 386 is the largest part of the plan: 21 of the 39 tickets in milestone 1 are processor tickets. Mitigation: both public suites run without the console, so the processor can be proven before anything else exists.
2. **Unknown use of paging, virtual 8086 mode and tasks** (U-4700). Mitigation: everything is planned; the census only changes the order.
3. **One source for console timing.** The tests and the reference emulator share an author. No run log is published (U-4718). Mitigation: the ranges are the contract and stay labelled `single-source`; other claims need a second voice.
4. **Firmware.** Nothing boots without the user's ROM set, and the free replacement does not fit the console as published (U-4717). Continuous integration can therefore cover only the processor and the chips.
5. **CD command set** is not in the databook. Two independent emulators agree on the codes; four commands stay unexplained (U-4709) and seek times are fitted (U-4708).
6. **Compatibility is not documented.** There is no public list of titles that run on the console, so failures cannot be told from hardware limits without the reference emulator.
7. **Speed.** A 16 MHz 386 with a device catch-up on every access proved near the real-time ceiling in Exact on Intel N100 in PERF1 (15.91–16.23 ms/field, 1.03×–1.05× real time headlessly; see section 5 and [docs/tools/top-bench.md](../../tools/top-bench.md)). Mitigation: `PLAY1` (predecoded 386SX blocks) and `PLAY2` (line renderer with fallback to Exact) are authorized under [docs/process/FAST-PATHS.md](../../process/FAST-PATHS.md).
8. **Test licences.** The instruction vectors are in the public domain unless noted and the self-checking image is GPL-3.0. Both are read or run locally and never enter the repository.
9. **Skeletons outside the workspace.** Continuous integration does not see them until the INT0 tickets, which come first for this reason.
