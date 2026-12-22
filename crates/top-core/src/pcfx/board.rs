// SPDX-License-Identifier: MPL-2.0
//! NEC PC-FX base console — memory map, bus timing, interrupt controller, timer, controller
//! ports, backup memory and reset (`V810`, `uPD65641` gate array, `HuC6230`, `HuC6261`,
//! 2× `HuC6270`, `HuC6271`, `HuC6272`).
//!
//! # Used in
//!
//! The retail PC-FX (PC-FX board specification, S-FX-SYS #649, M-PCFX epic #856). The PC-FXGA
//! PC board shares most of this map and adds the `HuC6273`; what differs is owned by S-FX-GA
//! (#668) and is only marked here.
//!
//! # Overview
//!
//! A `NEC` `V810` with 2 MiB of DRAM and a 1 MiB boot ROM talks to a gate array (DRAM and ROM
//! control, interrupt controller, one timer, two serial controller ports) and to the video and
//! audio chips. This module owns where each chip sits on the bus, what an access costs, and
//! how interrupts reach the CPU. What happens inside `HuC6272` (KING, with the CD drive) is
//! #655, inside `HuC6261` and `HuC6271` (Rainbow) is #660, inside `HuC6230` (`SoundBox`) is
//! #663, and inside the CPU (instruction timing, cache, exceptions) is #643.
//!
//! **What decides behaviour.** Mednafen 1.32.1 `pcfx` with `cpu_emulation=accurate` and the
//! pinned settings of `docs/process/CLEAN-ROOM.md` \[1]. Where a NEC manual \[3]\[4] or a
//! console measurement \[2] says something else, the note says so and names the unknown; the
//! reference behaviour is the one to implement. Confidence labels: `official` (NEC manual),
//! `consensus` (independent sources agree), `hw-measured` (console measurement), and
//! `single-source (Mednafen)`. Mednafen and `PCFXemu` share a lineage and count as one voice.
//!
//! **Clock tree.** One master clock; the `V810` runs on it undivided \[1]\[3].
//!
//! ```text
//! Signal                    Relation to master              Value
//! Master / V810 clock       945/44 MHz (236,250,000/11 Hz)  21,477,272 8/11 Hz
//! Scan line                 1365 master clocks              15,734.27 Hz
//! Field, 263 lines          358,995 master clocks           59.826 Hz
//! Field, 262 lines          357,630 master clocks           60.054 Hz
//! Timer tick                master / 15                     1,431,818 Hz
//! HuC6230 PSG input clock   master / 3                      7,159,091 Hz
//! HuC6230 ADPCM base tick   every 682.5 master clocks       31,468.5 Hz (2 per line; /1 /2 /4 /8, #663)
//! CD-DA sample              44,100 Hz (the drive's clock)   about 487.0 master clocks
//! CD data, reference drive  2 x 153,600 bytes/s             2048 bytes in about 143,182 clocks (#655)
//! Video dot clock           master / 4 or master / 3        5.369 or 7.159 MHz (selected in #660)
//! ```
//!
//! Without interlace, `HuC6261` control bit 0 selects 263 or 262 lines (set = 262);
//! interlaced fields alternate between them ([`super::huc6261`], quirk 3). The manuals
//! round the system clock to 42.95454 MHz and derive the CPU as half of it \[3]\[4]. The
//! reference mixes audio at master / 12; that is a host-side choice, not a chip clock.
//!
//! # Register / port map
//!
//! ## Memory space
//!
//! "Width" is the bus width for reads / writes, chosen by address bits 31..24 alone. "Wait" is
//! added by the board to every bus access, on top of the CPU's own cost for the instruction.
//!
//! ```text
//! Address                 Size/mirror  Width R/W  Wait                Contents
//! 00000000-001FFFFF       2 MiB        32/32      +3 on DRAM page miss Main DRAM
//! 00200000-00FFFFFF       -            32/32      +3 on DRAM page miss No chips: reads all ones, writes ignored
//! 01000000-7FFFFFFF       -            16/16      0                   Unmapped
//! 80000000-807FFFFF       8 MiB        16/16      I/O wait            Alias of I/O space: port = A & 7FFFFF
//! 80800000-9FFFFFFF       -            16/16      0                   Unmapped
//! A0000000-A3FFFFFF       port         16/32      read +4             HuC6261 data port (port 304), read only
//! A4000000-A7FFFFFF       port         16/32      read +4             HuC6270 #0 (VDC-A) data port (404), read only
//! A8000000-ABFFFFFF       port         16/32      read +4             HuC6270 #1 (VDC-B) data port (504), read only
//! AC000000-AFFFFFFF       port         16/32      read +4             HuC6272 data port (604), read only
//! B0000000-B3FFFFFF       port         32/16      write +2            HuC6261 data port (304), write only
//! B4000000-B7FFFFFF       port         32/16      write +2            VDC-A data port (404), write only
//! B8000000-BBFFFFFF       port         32/16      write +2            VDC-B data port (504), write only
//! BC000000-BFFFFFFF       port         32/16      write +2            HuC6272 data port (604), write only
//! C0000000-DFFFFFFF       -            16/16      0                   Unmapped
//! E0000000-E7FFFFFF       64 KiB       16/16      0                   Internal backup, 32 KiB on even bytes
//! E8000000-E9FFFFFF       256 KiB      16/16      0                   FX-BMP card, 128 KiB on even bytes
//! EA000000-EFFFFFFF       -            16/16      0                   Unmapped (card battery status, U-1717)
//! F0000000-FFFFFFFF       1 MiB        16/16      +2                  BIOS ROM; canonical base FFF00000
//! ```
//!
//! Unmapped reads return FF (byte) or FFFF (halfword); unmapped writes are ignored.
//!
//! ## I/O space (`IN`/`OUT`, and the alias at 80000000)
//!
//! The data bus is 16 bits wide: a word `IN`/`OUT` is two halfword accesses, low half first,
//! each paying its wait. Byte accesses pay the same wait as halfword ones.
//!
//! ```text
//! Port range       Device                              Read wait  Write wait
//! 000000-0000FF    K-port (two controller ports)       0          0
//! 000100-0001FF    HuC6230 SoundBox (write only)       4          2
//! 000200-0002FF    HuC6271 Rainbow (write only)        4          2
//! 000300-0003FF    HuC6261 (A2: 0 index/status, 1 data) 4         2
//! 000400-0004FF    HuC6270 #0, VDC-A (A2: 0 AR/status, 1 data) 4  2
//! 000500-0005FF    HuC6270 #1, VDC-B (same)            4          2
//! 000600-0006FF    HuC6272 KING (#655)                 4          2
//! 000700-0007FF    Expansion-bus reset                 0          0
//! 000800-0008FF    No register (writes ignored)        0          0
//! 000C00-000CFF    System control                      0          0
//! 000E00-000EFF    Interrupt controller                0          0
//! 000F00-000FFF    Timer                               0          0
//! 500000-5FFFFF    HuC6273, PC-FXGA only               0          0   (also seen with port bit 31 set)
//! 600000-6FFFFF    FX-SCSI adapter control             0          0   (adapter only)
//! 780000-7FFFFF    FX-SCSI adapter ROM                 0          0   (adapter only)
//! ```
//!
//! Every other port reads 0 and ignores writes. Apart from the `HuC6273` row, the whole
//! 32-bit port number is compared: there is no higher mirroring.
//!
//! ## System control
//!
//! ```text
//! Port  Name          R/W  Fields                                               Reset
//! 700   Expansion rst R/W  b0: 1 holds the expansion buses in reset             0
//! C00   AR hold A     R    last value written to the VDC-A address register     0
//! C40   AR hold B     R    last value written to the VDC-B address register     0
//! C80   Backup gate   R/W  b0 internal backup write enable, b1 FX-BMP           0
//! CC0   Version       R    gate-array version: reads 0 (U-1716)                 0
//! ```
//!
//! ## Interrupt controller (register = `A & C0` inside 0E00-0EFF)
//!
//! ```text
//! Port  Name  R/W  Fields                                                        Reset
//! E00   ISR   R/W  R: b0..b6 = source lines asserted now; W: clears address error  0
//! E40   IMR   R/W  b0..b6: 1 masks that source                                   FFFF
//! E80   ILR0  R/W  2..0 HuC6273, 5..3 VDC-B, 8..6 KING, 11..9 VDC-A              0
//! EC0   ILR1  R/W  2..0 K-port, 5..3 EXT, 8..6 timer                             0
//! ```
//!
//! ```text
//! Bit  Source
//! 0    HuC6273 (PC-FXGA only)
//! 1    HuC6270 #1 (VDC-B)
//! 2    HuC6272 KING
//! 3    HuC6270 #0 (VDC-A)
//! 4    K-port
//! 5    EXT (spare; never asserted on the base console)
//! 6    Timer
//! 7    Address error, non-maskable (status only; never set, U-1714)
//! ```
//!
//! ## Timer (register = `A & FC0` inside 0F00-0FFF)
//!
//! ```text
//! Port  Name  R/W  Fields                                                        Reset
//! F00   TCR   R/W  b0 TIEN interrupt enable, b1 TCE count enable, b2 TIREQ       0
//! F40   -     -    no register: reads 0, writes ignored                            -
//! F80   TMR   R/W  16-bit reload value                                           0
//! FC0   DWC   R    16-bit down counter                                           0
//! ```
//!
//! ## K-port (port p = `A` bit 7)
//!
//! ```text
//! A & C2 on read    Register              A & C0 on write   Register
//! 00 / 80           Status p              00 / 80           Control p
//! 40 / C0           Data low p            40 / C0           (ignored)
//! 02 / 82, 42 / C2  Data high p
//!
//! Control (W)  b0 TRG start, b1 MOD multitap clear, b2 IOS direction (1 = input)
//! Status (R)   b3 END transfer complete; every other bit reads 0
//! ```
//!
//! ## Controller data word (32 bits; 1 = pressed)
//!
//! ```text
//! Pad    31..28 = F, 27..16 = 0, 15 = 0, 14 MODE2, 13 = 0, 12 MODE1, 11 Left, 10 Down,
//!        9 Right, 8 Up, 7 RUN, 6 SELECT, 5 VI, 4 V, 3 IV, 2 III, 1 II, 0 I
//! Mouse  31..28 = D, 27..18 = 0, 17 right button, 16 left button, 15..8 X, 7..0 Y
//! None   00000000
//! ```
//!
//! MODE1/MODE2 are the two slide switches: 0 = position A, 1 = position B.
//!
//! # Behaviour and quirks
//!
//! 1. **DRAM page rule.** The board remembers one 2 KiB page (`A & !7FF`) of the last access
//!    anywhere in 00000000-00FFFFFF. An access to another page adds 3 clocks and becomes the
//!    remembered page; the same page adds 0. Instruction fetches, loads, stores, reads and
//!    writes all share this one tracker; accesses elsewhere do not disturb it. A word access
//!    is one access. The tracker is state (save it) and is 0 after reset, so a first access
//!    to page 0 is free. `official` (2-clock page hit, 5-clock miss) \[4] and
//!    `single-source (Mednafen)` for the exact tracking \[1].
//! 2. **Fetches cost the same as data.** Code fetched from DRAM or ROM goes through the same
//!    bus and pays the waits of the table. In a 16-bit region the CPU performs two halfword
//!    accesses per word, each paying its wait, plus the CPU-side costs of #643. So an
//!    uncached ROM halfword costs +2 and a ROM word +4. `single-source (Mednafen)` \[1];
//!    ROM's 2 wait states and 16-bit width are `official` \[4].
//! 3. **External waits.** The board charges these waits once per CPU beat. KING and
//!    the VDCs may keep a granted transaction in WAIT while their memory ports
//!    are busy (ADR-0037 §4). The other windows add no contention or refresh time.
//!    Console measurements show more (a bus hold of about 22 clocks once per line, posted
//!    I/O writes near 6 clocks, a slower timer read) \[2]. U-1712.
//! 4. **Data apertures.** A read in A0000000-AFFFFFFF is a halfword read of that chip's data
//!    port: it has the port's side effects (address auto-increment), and costs +4 instead of
//!    the I/O wait. A write in B0000000-BFFFFFFF is a halfword write of the data port at +2.
//!    All address bits below the 64 MiB window are ignored, so `V810` bit-string instructions
//!    can walk the window \[3]\[4]. A word read of an A window reads the port twice (low half
//!    first); a word write to a B window writes it twice. Byte reads of a window return FF;
//!    byte writes to a B window, any write to an A window and any read of a B window have no
//!    effect and no wait (halfword and word reads of a B window return 0; byte reads FF).
//!    `single-source (Mednafen)` for the byte and wrong-direction cases; U-1718.
//! 5. **Byte accesses to chip ports.** K-port, interrupt controller, timer and `HuC6272`
//!    byte reads return the addressed byte lane of the halfword at `A & !1`. `HuC6261` and
//!    `HuC6270` byte reads return bits 7..0 of the selected register at either byte address.
//!    A byte write to `HuC6261`, `HuC6270`, the K-port control or the interrupt controller
//!    writes the byte zero-extended to the whole 16-bit register at either byte address.
//!    `HuC6272` byte writes use the addressed lane with the other lane 0 (#655). `HuC6230`
//!    and `HuC6271` receive the byte and its port (#663, #660) and read as 0. Byte writes to
//!    the timer are ignored. `single-source (Mednafen)` \[1].
//! 6. **Expansion-bus reset (700).** Holds one bit. A halfword write at any address in
//!    700-7FF, or a byte write at an even one, stores bit 0. A halfword read, or a byte read
//!    at an even address, returns it; a byte read at an odd address returns 0. It has no
//!    other effect on the base console. `official` \[3], `single-source (Mednafen)` for the
//!    lanes \[1].
//! 7. **System control (C00-CFF, register = `A & C0`).** The two AR hold latches take every
//!    byte or halfword value written to port 400 or 500 (address register, `A` bit 2 clear),
//!    all bits kept; writes through the B apertures do not reach them. The manual describes a
//!    4-bit latch in which AR 13 reads 03 \[3] (U-1716). The backup gate keeps bits 1..0 of a
//!    halfword write at any port with `A & C0 = 80`; a byte write is accepted only with
//!    `A & C1 = 80`. Reads return the register (low byte for a byte read, at any lane).
//!    `single-source (Mednafen)` \[1].
//! 8. **Interrupt lines are levels.** The controller does not latch: each ISR bit follows its
//!    source until the source is acknowledged at the chip (K-port: note 14; timer: note 12).
//!    ISR shows lines whether or not they are masked. `HuC6272` ORs all of its causes
//!    (raster, SCSI, CD data and DMA end, subchannel, `ADPCM`) into its one line (#655);
//!    `HuC6261`, `HuC6271` and `HuC6230` have no line of their own. `official` \[4].
//! 9. **CPU level.** Take the sources asserted and not masked. If there is none, the
//!    controller requests nothing. Otherwise the request level is 8 + the largest 3-bit ILR
//!    field among them (so level 8..15; a field of 0 still requests level 8). Equal fields
//!    give the same level, and software sorts them out from ISR \[4]. Acceptance, masking by
//!    `PSW` and the vector at `FFFFFE00 | level << 4` are the CPU's (#643). `consensus`.
//! 10. **Interrupt register writes.** IMR stores `value & 7F`. ILR0 stores `value & FFF` and
//!     ILR1 `value & 1FF`, but only while IMR is exactly 007F (everything masked); otherwise
//!     the write is dropped. Writes to E00 change nothing here. After reset IMR reads FFFF,
//!     so software must write IMR = 7F before its first level write. `single-source
//!     (Mednafen)`; the manual gives non-zero level defaults (ILR0 = 0977, ILR1 = 0053)
//!     \[3]\[4]. U-1714.
//! 11. **Timer counting.** Let E = (TMR, or 65,536 if TMR is 0) × 15 master clocks. A TCR
//!     write that turns TCE from 0 to 1 loads the internal count with E; rewriting TCR with
//!     TCE already set does not reload, and TCE = 0 freezes the count. While TCE = 1 the
//!     count falls by one per master clock; each time it reaches 0 or below, E (computed from
//!     the TMR value at that moment) is added, so there is no drift. A TMR write takes effect
//!     at the next reload. Reading FC0 returns `(count + 14) / 15` (ticks left, rounded up),
//!     truncated to 16 bits, so 0 before the first start and also 0 at a full 65,536 load.
//!     Divider and reload `official` \[4]; TMR = 0 (which the manual forbids) and the read
//!     rounding `single-source (Mednafen)` \[1].
//! 12. **Timer interrupt.** At each underflow with TIEN = 1, TIREQ is set and the timer line
//!     is asserted. With TIEN = 0, underflow sets nothing. A TCR write stores `value & 7`
//!     and sets the line to the written TIREQ bit, whatever TIEN and TCE say; so writing
//!     TIREQ = 0 acknowledges and writing TIREQ = 1 forces the interrupt. `single-source
//!     (Mednafen)`; the manual asserts the line only with all three bits set \[4], and a
//!     console sets TIREQ on underflow even with TIEN = 0 \[2]. U-1713.
//! 13. **K-port transfer start.** A control write with TRG = 1 while the stored TRG is 0
//!     starts a transfer that completes 1536 master clocks later (about 71.5 µs). The write
//!     stores bits 2..0 in every case; writing TRG = 0 during a transfer clears the stored
//!     bit without stopping it, and a later TRG = 1 restarts the 1536 clocks. Software writes
//!     5 (read) or 7 (read with multitap clear). `single-source (Mednafen)` \[1]. U-1715.
//! 14. **K-port completion.** At the end of the countdown the data latch takes the device's
//!     current word, END is set, stored TRG is cleared and the K-port line is asserted; this
//!     happens with no device too (word 0). Reading the low data half (either byte) clears
//!     that port's END; reading the high half, the status or writing the control does not.
//!     The line drops after a K-port read that leaves both ports' END clear. `official` for
//!     END and the interrupt \[4], which also says a high-half access clears END; the
//!     low-half-only rule is `single-source (Mednafen)`. U-1715.
//! 15. **Six-button pad.** The word is sampled at completion. MOD and IOS do not change it.
//!     Sent LSB first, active low on the wire \[6]; the word above is what software reads.
//!     `consensus` \[1]\[4]\[6].
//! 16. **Mouse.** Signature D, two buttons, and signed 8-bit motion: X right positive, Y down
//!     positive. The mouse accumulates motion; each completed transfer reports each axis
//!     clamped to -127..127 and subtracts what it reported, so the rest carries over (-128
//!     never appears). Buttons are the current state. Host motion is added once per emulated
//!     frame. `consensus` for the format \[1]\[3]\[6]; the button bits are swapped in \[6]
//!     (U-1715).
//! 17. **Accessories.** Supported: six-button pad or mouse or nothing on each of the two
//!     ports, and the FX-BMP memory card. Not supported: multitap (signature E, never sold
//!     \[6]), the FX-SCSI adapter and the PC-FXGA board. The RUN+SELECT soft reset is
//!     software, not hardware.
//! 18. **Backup byte lanes.** Both memories are byte-wide on the low lane: cell index
//!     `(A & FFFF) >> 1` internal, `(A & 3FFFF) >> 1` FX-BMP. A halfword read returns the
//!     cell zero-extended (00xx); a halfword write stores bits 7..0; a word is two halfword
//!     accesses on consecutive cells. A byte at an odd address reads FF and ignores writes on
//!     the internal memory, but reads and writes the same cell as the even address on FX-BMP.
//!     `single-source (Mednafen)` \[1]; even-byte wiring is `consensus` \[1]\[6]. U-1718.
//! 19. **Backup gate.** A write reaches internal backup only with gate bit 0 set, and FX-BMP
//!     only with bit 1 set; otherwise it is ignored. Reads are not gated (the manual says the
//!     gate covers reads too \[3]; U-1718). `single-source (Mednafen)` \[1].
//! 20. **Stock sizes and fresh contents.** Internal backup is 32 KiB of battery- or
//!     supercapacitor-backed SRAM; the retail FX-BMP card holds 128 KiB, inside a 32 MiB
//!     address aperture that could decode larger cards \[6] (U-1717). The firmware keeps a
//!     FAT12 volume in each. With no saved image the reference presents both already
//!     formatted: all bytes 0 except a boot sector and the start of the FAT \[1]\[6]:
//!
//!     ```text
//!     Offset  Field                 Internal 32 KiB    FX-BMP 128 KiB
//!     00      jump/marker           24 8A DF           24 8A DF
//!     03      volume maker (ASCII)  "PCFXSram"         "PCFXCard"
//!     0B      bytes per sector      128 (16-bit LE)    128
//!     0D      sectors per cluster   1 (byte)           1
//!     0E      reserved sectors      1 (16-bit LE)      1
//!     10      number of FATs        1 (byte)           1
//!     11      root entries          64 (16-bit LE)     252
//!     13      total sectors         256 (16-bit LE)    1024
//!     15      media descriptor      F9                 F9
//!     16      sectors per FAT       3 (16-bit LE)      12
//!     18      sectors per track     1 (16-bit LE)      1
//!     1A      heads                 1 (16-bit LE)      1
//!     80      FAT start             F9 FF FF           F9 FF FF
//!     ```
//!
//! 21. **Reset and power-on** are the same event in the reference. They zero all 2 MiB of
//!     DRAM and the page tracker, clear the expansion reset bit, the backup gate and both AR
//!     latches, reset both VDCs, `HuC6272` (which also resets `HuC6261`, KRAM and the CD
//!     drive; #655, #660), `HuC6230` and `HuC6271`, set IMR = FFFF with no line asserted and
//!     ILR0 = ILR1 = 0, and zero TCR, TMR and the count. The CPU restarts at `FFFFFFF0` (in
//!     ROM) with `PSW` = 00008000 and `ECR` = 0000FFF0 (#643). Backup memories keep their
//!     contents. K-port control bits, END, data latches and a transfer in flight are not
//!     cleared by a reset; they are zero at power-on only (the K-port interrupt line does
//!     drop, and comes back only at the next completion). `single-source (Mednafen)` \[1].
//!     U-1719.
//! 22. **BIOS rows.** The catalogued boot ROMs are the console BIOS v1.00 and v1.01, 1 MiB
//!     each, identified by the SHA-1 values in [`PCFX_BIOS_SHA1`]. The ROM is mirrored every
//!     1 MiB through F0000000-FFFFFFFF and ignores writes; reset and exception vectors sit in
//!     its last 512 bytes. The PC-FXGA BIOS is not a console row (#668).
//! 23. **`fx-scsi.rom`.** A 512 KiB EPROM image from the optional FX-SCSI expansion card (a
//!     `uPD72611` SCSI-2 controller) \[6], seen at port 780000 and memory 80780000. It holds
//!     an expansion-boot signature near its end that the console BIOS images also carry, so
//!     the firmware probes that window for a bootable adapter. It is not part of the base
//!     console: `TopEmu` neither requires nor loads it, the window reads 0 and the probe
//!     finds nothing. The reference loads it only through a developer setting that is off by
//!     default. Medium confidence; U-1720.
//!
//! # Known unknowns
//!
//! - **U-1712:** real bus costs (write buffer, per-line bus hold, system-board wait registers).
//! - **U-1713:** timer TIREQ and interrupt line when TIEN = 0, and TMR = 0.
//! - **U-1714:** interrupt controller reset values, level write lock and address-error `NMI`.
//! - **U-1715:** K-port status bits, END clearing, transfer time and mouse button order.
//! - **U-1716:** gate-array version value and AR hold width.
//! - **U-1717:** FX-BMP capacities, mirroring, access speed and battery status window.
//! - **U-1718:** backup read gating, odd bytes, byte access to apertures and open-bus values.
//! - **U-1719:** what a real reset clears (DRAM, K-port).
//! - **U-1720:** the FX-SCSI adapter's ROM and expansion boot.
//!
//! # References
//!
//! Written for this project in its own words by a research pass that read the sources below;
//! it contains no code from them. Implementers work from this text and do not open \[1]\[2].
//!
//! 1. Mednafen 1.32.1 `pcfx` (<https://mednafen.github.io/>; source archive SHA-256
//!    `de7eb94ab66212ae7758376524368a8ab208234b33796625ca630547dbc83832`): `src/pcfx/pcfx.cpp:87-94`
//!    (page rule), `:329-371` (reset), `:709-745` (backup contents), `:783-815` (bus widths),
//!    `:953`, `:1041-1051` (saved state), `:1112-1116` (settings);
//!    `src/pcfx/mem-handler.inc:51-354`; `src/pcfx/io-handler.inc:1-289`;
//!    `src/pcfx/interrupt.cpp:33-122,218-227`; `src/pcfx/interrupt.h:27-33`;
//!    `src/pcfx/timer.cpp:46-120,183-188`; `src/pcfx/input.cpp:63-71,221-367`;
//!    `src/pcfx/input/gamepad.cpp:52-55,103-126`; `src/pcfx/input/mouse.cpp:54-93`;
//!    `src/pcfx/king.cpp:810-836,1822,1837-1861,2975-3095`; `src/pcfx/soundbox.cpp:475-482,632,640-656`;
//!    `src/hw_cpu/v810/v810_cpu.cpp:225-293,299-335`.
//! 2. `PCFXemu` (<https://github.com/gameblabla/pcfxemu>) at
//!    `46e09734a9204c0bee09736bc54c68ba358abf55`: `docs/BUS_HOLD_MODEL.md`,
//!    `docs/HWTEST_P11_REPORT.md`, `docs/FE_LAB_HW_FIT.md`, `docs/DIAG12_HW_FIT.md` (console
//!    measurements); `mednafen/pcfx/timer.c:51-56`; `mednafen/pcfx/io-handler.inc:54-60`.
//! 3. NEC Home Electronics, "PC-FXGA Board Device Reference", 10 November 1995 (GMAKER
//!    Starter Kit 1.0), sections 2.1-2.10; translation in
//!    <https://github.com/gameblabla/pcfx_toolchain> at
//!    `0ba9e9814ece14c29206aa9bcad1c74f9432ed19`.
//! 4. NEC Home Electronics, "Device Notes: Gate Array", 10 November 1995 (same kit and
//!    translation), chapters 1-5 and the register figures.
//! 5. NEC, "V810 Family 32-Bit Microprocessor, Architecture", User's Manual
//!    U10082EJ1V0UM00 (October 1995).
//! 6. `PC-FX_Info` (<https://github.com/pcfx-devel/PC-FX_Info>) at
//!    `45b55916458f0b052a89b805ea943d8879297c9f`: `FX_Controllers/README.md`,
//!    `FX-BMP/README.md`, `FX-BMP/FX_Cart_Electrical.md`,
//!    `FX-BMP/FX_Backup_Mem_Format.md`, `FX-SCSI/datasheets/`.

/// Master clock as an exact fraction in hertz (`945/44 MHz`); the `V810` runs on it.
pub const PCFX_MASTER_CLOCK_HZ: (u32, u32) = (236_250_000, 11);
/// Master clocks in one scan line.
pub const PCFX_CLOCKS_PER_LINE: u32 = 1365;
/// Lines per field with `HuC6261` control bit 0 clear.
pub const PCFX_LINES_PER_FIELD: u32 = 263;
/// Lines per field with `HuC6261` control bit 0 set.
pub const PCFX_LINES_PER_SHORT_FIELD: u32 = 262;
/// Master clocks per timer tick (note 11).
pub const PCFX_TIMER_DIVIDER: u32 = 15;
/// Master clocks from a K-port trigger to completion (note 13).
pub const PCFX_KPORT_TRANSFER_CLOCKS: u32 = 1536;

/// Main DRAM size in bytes.
pub const PCFX_RAM_SIZE: usize = 0x20_0000;
/// DRAM page size in bytes (note 1).
pub const PCFX_DRAM_PAGE_SIZE: u32 = 0x800;
/// Extra clocks for a DRAM access that leaves the remembered page.
pub const PCFX_DRAM_PAGE_MISS_WAIT: u32 = 3;
/// Extra clocks per BIOS ROM bus access.
pub const PCFX_BIOS_WAIT: u32 = 2;
/// Extra clocks per halfword read through an A-window data aperture.
pub const PCFX_APERTURE_READ_WAIT: u32 = 4;
/// Extra clocks per halfword write through a B-window data aperture.
pub const PCFX_APERTURE_WRITE_WAIT: u32 = 2;
/// Extra clocks per read of ports 100-6FF.
pub const PCFX_CHIP_IO_READ_WAIT: u32 = 4;
/// Extra clocks per write of ports 100-6FF.
pub const PCFX_CHIP_IO_WRITE_WAIT: u32 = 2;

/// BIOS ROM size in bytes.
pub const PCFX_BIOS_SIZE: usize = 0x10_0000;
/// SHA-1 of the retail PC-FXGA debugger/IPL ROM.
pub const PCFX_FXGA_BIOS_SHA1: &str = "a9372202a5db302064c994fcda9b24d29bb1b41c";
/// SHA-1 of the catalogued console boot ROMs, v1.00 then v1.01.
pub const PCFX_BIOS_SHA1: [&str; 2] = [
    "1a77fd83e337f906aecab27a1604db064cf10074",
    "8b662f7548078be52a871565e19511ccca28c5c8",
];
/// Internal backup memory size in bytes.
pub const PCFX_BACKUP_SIZE: usize = 0x8000;
/// Stock FX-BMP card size in bytes.
pub const PCFX_FXBMP_SIZE: usize = 0x2_0000;

/// Interrupt source bit of the `HuC6273` (PC-FXGA only).
pub const PCFX_IRQ_HUC6273: u8 = 0;
/// Interrupt source bit of `HuC6270` #1 (VDC-B).
pub const PCFX_IRQ_VDC_B: u8 = 1;
/// Interrupt source bit of the `HuC6272`.
pub const PCFX_IRQ_KING: u8 = 2;
/// Interrupt source bit of `HuC6270` #0 (VDC-A).
pub const PCFX_IRQ_VDC_A: u8 = 3;
/// Interrupt source bit of the K-port.
pub const PCFX_IRQ_KPORT: u8 = 4;
/// Interrupt source bit of the spare external line.
pub const PCFX_IRQ_EXT: u8 = 5;
/// Interrupt source bit of the timer.
pub const PCFX_IRQ_TIMER: u8 = 6;
/// CPU interrupt level of a source whose ILR field is 0 (note 9).
pub const PCFX_IRQ_LEVEL_BASE: u8 = 8;

/// Signature nibble (bits 31..28) of a six-button pad.
pub const PCFX_PAD_SIGNATURE: u8 = 0xF;
/// Signature nibble of a mouse.
pub const PCFX_MOUSE_SIGNATURE: u8 = 0xD;
