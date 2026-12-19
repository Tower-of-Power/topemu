// SPDX-License-Identifier: MPL-2.0
//! Neo Geo cartridge systems, board level — AES (home console) and MVS (arcade)
//! motherboards: 68000 bus, system registers, interrupts, Z80 link, clocks and
//! firmware roles.
//!
//! This is the S-NG-SYS specification (issue #836, plan M-NG phase 1). It is a
//! specification only: this module holds the header and the cited constants
//! and no behaviour. Cartridge regions and loaders are S-NG-CART, protection
//! devices S-NG-PROT, MVS-only devices (DIPs, coins, RTC, card, slots) S-NG-MVS
//! and the video and sound chips S-NG-AV. Where a topic crosses a boundary this
//! header says which spec owns the detail.
//!
//! # Used in
//!
//! Neo Geo AES (NTSC and PAL home consoles) and the Neo Geo MVS boards MV-1,
//! MV-1F, MV-1FZ, MV-1A, MV-1B, MV-1C (one slot), MV-2B/MV-2F (two slots),
//! MV-4/MV-4F (four) and MV-6/MV-6F (six). All boards run the same cartridge
//! (a CHA board and a PROG board). The Neo Geo CD is a different system with
//! its own contract (ADR-0016, `crates/top-core/src/ngcd/`). \[1]\[15]
//!
//! # Overview
//!
//! A Motorola 68000 (the main CPU) and a Zilog Z80 (sound) share one master
//! clock. The LSPC (or, on the earliest boards, LSPC-A0 with PRO-B0 and PRO-C0)
//! drives video and raises the 68000 interrupts. A YM2610 plays sound. The
//! 68000 sees the cartridge program ROM (P), the BIOS ROM, 64 KiB of work RAM
//! and a block of write-mostly registers; the Z80 sees the sound ROM (M1 on the
//! cartridge, SM1 on the board), 2 KiB of RAM and the YM2610. The two CPUs talk
//! through two byte latches. An MVS board adds 64 KiB of battery-backed RAM, a
//! uPD4990A calendar chip, DIP switches, coin and service inputs and (boards
//! with a card connector) a memory-card window. An AES has none of these and
//! has two controller ports and a card slot. \[1]\[2]
//!
//! ## Clock tree (consensus \[2]\[8]\[11])
//!
//! ```text
//! MVS master (MMC) 24,000,000 Hz        board crystal (MVS)
//!   /2  = 12,000,000 Hz  68000          2 master clocks per CPU clock
//!   /6  =  4,000,000 Hz  Z80            6 per Z80 clock
//!   /3  =  8,000,000 Hz  YM2610         3 per YM clock
//!   /4  =  6,000,000 Hz  dot (pixel)    4 per dot
//! line  = 384 dots = 1,536 master clocks      → 15,625 Hz line rate
//! field = 264 lines = 405,504 master clocks   → 24,000,000 / 405,504
//!         = 59.185606… Hz (one field = one frame, no interlace)
//! horizontal: total 0x180 dots, visible 0x1c..0x15c (320 dots)
//! vertical:   total 0x108 lines, visible 0x10..0xf0 (224 lines)
//! ```
//!
//! MAME's screen is raw 6 MHz × 384 × 264, Geolith runs 1,536 master clocks
//! per line and 264 lines, `FBNeo` derives 15,625 / 264 Hz. The three agree
//! (consensus). The 68000 and Z80 dividers agree in MAME and Geolith; `FBNeo`
//! counts the 68000 in 12 MHz cycles (consensus). \[2]\[4]\[8]\[11]
//!
//! The MVS calendar chip runs on its own 32.768 kHz crystal (the board
//! drawing in MAME shows the crystal beside the uPD4990A, single-source
//! (MAME comment)). It is not on the master clock; S-NG-MVS owns it. \[1]
//!
//! The AES crystal is documented as 24.167829 MHz for the NTSC console, and
//! MAME says the PAL console may be the same. MAME's own AES uses 24 MHz, the
//! same constant as the MVS, and lists the difference as a known driver issue.
//! Geolith and `FBNeo` use the MVS numbers for the AES as well. With the
//! documented crystal and the MVS raster the field rate would be
//! 59.599484 Hz. Whether the AES counts the same 1,536 × 264 raster is not
//! settled. Adopted contract for plan D3: the MVS grid is 24 MHz (consensus);
//! the AES grid is a separate board profile with the 24,167,829 Hz crystal as
//! a *documented* value, flagged `single-source (MAME comment)` until the
//! crystal and its raster are qualified. The NGCD contract's provisional
//! 24.168 MHz is a different, rounded number and is not reused. \[1]\[2]\[8]\[11]
//! [U-2406]
//!
//! The watchdog times out after 3,244,030 master clocks (a little less than
//! eight fields, about 0.1352 s). See quirk 14. \[1]\[8]
//!
//! # Register / port map
//!
//! ## 68000 address space (24-bit; MVS unless a column says otherwise)
//!
//! Addresses are 68000 byte addresses. "Mirror" means the address bits above
//! the stated size are ignored. Rows marked *byte lane* use one byte of the
//! 16-bit bus only (consensus: MAME's map masks, Geolith's per-address
//! handlers, `FBNeo`'s byte switch). \[1]\[6]\[11]
//!
//! ```text
//! Range            Size   MVS                              AES                       Notes
//! 000000-00007F    128 B  vector table overlay: BIOS ROM   same                      latch Q1 = 0 BIOS, 1 cartridge (quirk 1)
//!                         [0..7F] or cartridge P [0..7F]
//! 000080-0FFFFF    ~1 MiB P ROM, fixed window, read only   same                      writes ignored (quirk 3)
//! 100000-10FFFF    64 KiB work RAM, mirrored to 1FFFFF     same
//! 200000-2FFFFF    1 MiB  P ROM, banked window             same                      bank select at 2FFFF0-2FFFFF (quirk 4)
//! 300000-31FFFF           even byte: P1 inputs; odd byte:  even byte: P1 control     read; odd byte write = watchdog kick
//!                         DIP switches. 300001 write       port. No watchdog in MAME
//!                         kicks the watchdog               (quirk 14)
//! 300080/300081           300081: test button and system   not mapped (open bus)     read, mirrored through 31FFFF
//!                         sense bit
//! 320000-33FFFF           write byte at 320000: command    same                      read 320000 = Z80 reply, 320001 = coin/
//!                         to Z80. read 320000 reply        (no coin/RTC bits)        service/RTC bits (quirk 9)
//! 340000-35FFFF           even byte: P2 inputs             even byte: P2 control
//! 360000-37FFFF           open bus read                    open bus read
//! 380000-39FFFF           read 380000 status B; byte       read 380000 status B      status: start/select, card status, type
//!                         writes at odd addresses
//!                         380001..3800FF output regs
//! 3A0000-3BFFFF           byte writes at odd addresses     same                      system latch (quirk 2); reads are open bus
//!                         3A0001..3A001F, mirrored every
//!                         20h
//! 3C0000-3DFFFF           LSPC registers: read window of   same                      S-NG-AV owns the VRAM side (quirk 8)
//!                         8 bytes, write window of 16 B
//! 3E0000-3FFFFF           open bus read                    same
//! 400000-401FFF    8 KiB  palette RAM, mirrored to 7FFFFF  same                      window onto one of two banks of 4,096 words (S-NG-AV)
//! 800000-BFFFFF    2 KiB  memory-card window               same                      2 KiB card, byte on the high lane (S-NG-MVS)
//! C00000-C1FFFF    128 KiB BIOS ROM, mirrored to CFFFFF    same                      512 KiB mask-ROM BIOS: first 128 KiB
//!                                                                                    visible in MAME (quirk 17)
//! D00000-D0FFFF    64 KiB battery SRAM, mirrored to DFFFFF open bus                  write-protect by latch Q6 (quirk 2)
//! E00000-FFFFFF           open bus read                    open bus read
//! ```
//!
//! Cartridge devices (S-NG-CART and S-NG-PROT) may claim parts of 000080–0FFFFF
//! and 200000–2FFFFF: protection registers, cartridge RAM, banking ports. They
//! are out of scope here. \[1]
//!
//! ## System latch, `3A0001..3A001F` (consensus \[1]\[6]\[11], polarity of Q7 in quirk 6)
//!
//! An eight-bit addressable latch (74HC259 in MAME). The **data bit is address
//! bit 4**; the data bus is ignored. Address bits 3..1 pick the latch bit.
//! Writes use the odd (low) byte; Geolith ignores word writes to this range
//! and `FBNeo` hands word writes to a generic splitter that was not inspected
//! (quirk 20). Each address pair is one latch
//! bit written clear (A4 = 0) or set (A4 = 1):
//!
//! ```text
//! Latch bit  Clear address / set address   Function (own wording)
//! Q0         3A0001 / 3A0011               screen shadow: off / on (darkens the whole palette)
//! Q1         3A0003 / 3A0013               vector table source: BIOS / cartridge
//! Q2         3A0005 / 3A0015               memory card write lock 1: unlocked / locked
//! Q3         3A0007 / 3A0017               memory card write lock 2: locked / unlocked
//! Q4         3A0009 / 3A0019               memory card register select: register / normal
//! Q5         3A000B / 3A001B               fix layer and Z80 ROM source: board SFIX+SM1 / cartridge S+M1 (MVS)
//! Q6         3A000D / 3A001D               battery SRAM: write protected / writable (MVS)
//! Q7         3A000F / 3A001F               palette bank: see quirk 6 (MAME inverted)
//! ```
//!
//! The card is writable only while Q2 is clear and Q3 is set (consensus:
//! MAME's card device, Geolith's lock pair). On the AES Q5 does not exist: the
//! fix layer and Z80 ROM are always the cartridge's (quirk 12). \[1]\[5]\[6]\[11]
//!
//! ## System outputs, `380001..3800FF` (MVS; byte writes at odd addresses)
//!
//! ```text
//! Address   Function                                         Owner
//! 380001    controller select (bits 2..0 port 1, 5..3 port 2; edge-connector select bits 5..0 on MV-1B/1C)   S-NG-MVS
//! 380011    memory-card bank, data bits 2..0 → card address bits 23..21 (Geolith leaves it a TODO)           S-NG-MVS
//! 380021    active cartridge slot (MVS multi-slot; ignored when the slot does not exist)                      S-NG-MVS
//! 380031    LED / marquee strobe: a falling edge of data bits 3 (EL marquee), 4 (LED 1), 5 (LED 2)            S-NG-MVS
//! 380041    LED / marquee data (inverted: the digit shown is the complement)                                  S-NG-MVS
//! 380051    calendar chip: bit 0 data in, bit 1 clock, bit 2 strobe                                           S-NG-MVS
//! 380061    coin counters / lockouts (4 bytes 380061..380067: counters then lockouts, chute 1 then 2)       S-NG-MVS
//! 3800E1    the matching "other state" strobes 3800E1..3800E7                                               S-NG-MVS
//! ```
//!
//! MAME decodes the pair 380001.. with word offset bits (`offset & 0x78`);
//! Geolith uses the same addresses; `FBNeo` agrees on the addresses, but its
//! comments swap which of the 61..67 bytes are counters and which are
//! lockouts (a naming difference with no effect in `FBNeo`). The detail is
//! S-NG-MVS's. \[1]\[6]\[11]
//!
//! ## Status inputs (MVS read side; MAME input ports, Geolith handlers)
//!
//! ```text
//! 300000 (even)  P1 controller byte (S-NG-MVS)
//! 300001 (odd)   DIP switch byte: bit 0 setting mode, 1 cabinet (normal / versus in MAME, chute count in Geolith's
//!                comment), 2 mahjong panel, 4..3 link ID, 5 link enable, 6 free play, 7 freeze / stop
//!                (active low)
//! 300081 (odd)   bit 7 test button (active low); bit 6 system sense (quirk 9); bits 5..0 unused
//! 320000 (even)  reply byte written by the Z80
//! 320001 (odd)   bit 0 coin 1, 1 coin 2, 2 service, 3 coin 3, 4 coin 4 (all active low), 5 slot-count sense
//!                (0 for 1/2/4 slots, 1 for 6 slots), 6 calendar time pulse, 7 calendar data out
//! 340000 (even)  P2 controller byte
//! 380000 (even)  status B: bit 0 P1 start, 1 P1 select, 2 P2 start, 3 P2 select, 4 and 5 card detect (0 = present),
//!                6 card write protect (1 = protected), 7 system type (0 AES, 1 MVS)
//! ```
//!
//! On the AES `320001` has no coin, service or calendar bits, and bits 3 and
//! 4 are an open question (the Universe BIOS reads them to tell AES from MVS).
//! `380000` is the same status byte; the AES reads start and select from its
//! control ports. \[1]\[6]
//!
//! ## Z80 address and port space (consensus \[1]\[7]\[11])
//!
//! ```text
//! 0000-7FFF  static ROM, 32 KiB, first bytes of SM1 (board) or M1 (cartridge) depending on latch Q5
//! 8000-BFFF  16 KiB window    select: IN with port address low byte 0B, bank = high address byte
//! C000-DFFF   8 KiB window    select: low byte 0A
//! E000-EFFF   4 KiB window    select: low byte 09
//! F000-F7FF   2 KiB window    select: low byte 08
//! F800-FFFF   2 KiB RAM
//!
//! port (low byte)   read                              write
//! 00                68000 command (and acknowledge)   clear the command
//! 04..07            YM2610 read                       YM2610 write
//! 08..0B            bank select (see above)           08: NMI enable
//! 0C                (open)                            reply to the 68000
//! 18                (open)                            NMI disable
//! ```
//!
//! The exact window decode, bank-number width and the first-bank state are
//! S-NG-CART's (U-2415 and its siblings). This header owns only the command,
//! NMI and reply protocol (quirk 10) and the ROM-source swap (quirk 12). \[1]\[7]
//!
//! # Behaviour and quirks
//!
//! 1. **Vector overlay.** The first 128 bytes of the 68000 space come from the
//!    BIOS ROM at power-on and after any reset, and from the cartridge's first
//!    128 bytes once the BIOS writes the "cartridge vectors" latch bit (Q1 = 1).
//!    The 68000 reset sequence (initial stack pointer and program counter) is
//!    therefore read from the BIOS (consensus: MAME's overlay handler, Geolith
//!    resets the selector before pulsing reset, `FBNeo` remaps on the same two
//!    writes). The rest of 000080–0FFFFF is always the cartridge. \[1]\[6]\[11]
//! 2. **Latch power-on.** MAME's latch outputs all start low: BIOS vectors,
//!    shadow off, card unlocked-1 / locked-2, board fix and SM1, SRAM
//!    write-protected, palette bank 0 (single-source (MAME), inferred from the
//!    device default). Geolith resets only the vector selector and the Z80 ROM
//!    source and leaves the SRAM and card locks *unlocked* at reset. The BIOS
//!    writes the bits it needs before using them, so the difference is hidden
//!    for BIOS-driven software. [U-2413]
//! 3. **P ROM writes.** Writes to 000000–0FFFFF are ignored (consensus; Geolith
//!    logs them, MAME has a ROM there).
//! 4. **Bank select.** A write to any of 2FFFF0–2FFFFF selects bank
//!    `data & 7`; the window then shows 1 MiB starting at `(bank + 1)` MiB of
//!    the P ROM. On a cartridge with more than 1 MiB the window shows the
//!    second MiB (bank 0) at reset; with 1 MiB or less it shows the first MiB.
//!    Out-of-range banks: MAME warns and falls back to bank 0 when the window
//!    would not fit inside the ROM, and ignores the write when the ROM is
//!    1 MiB or less; Geolith masks the number with a mask covering the
//!    populated bank count. The ROM end is a cartridge-owned rule (S-NG-CART);
//!    the divergence is recorded in [U-2409]. \[1]\[6]
//! 5. **Work RAM.** 64 KiB at 100000, mirrored every 64 KiB through 1FFFFF
//!    (consensus MAME map, Geolith). Geolith's reset and watchdog paths leave
//!    it untouched (single-source (Geolith); see quirk 14). \[1]\[6]
//! 6. **Palette bank polarity (divergence).** Geolith and `FBNeo` select bank 1
//!    with a write to `3A000F` and bank 0 with `3A001F` (the community register
//!    naming). MAME's latch wiring gives bank 1 for a *set* write (`3A001F`),
//!    the reverse. Both cannot be right; most software never leaves bank 0 so
//!    the difference is rarely seen. Adopted: the Geolith/FBNeo polarity
//!    (consensus of two voices, and the shared chip follows Geolith under plan
//!    D1), recorded as `single-source (MAME)` for the opposite. [U-2404]
//!    \[1]\[3]\[6]\[11]
//! 7. **Shadow.** The "screen shadow" bit darkens the whole displayed palette
//!    (all three references); how much is S-NG-AV's. \[1]\[3]\[6]\[11]
//! 8. **LSPC register access.** The 68000 reads three register pairs
//!    (VRAM address/data, VRAM modulus, video status) and writes eight (address,
//!    data, modulus, mode, timer high, timer low, interrupt acknowledge, timer
//!    stop). Byte accesses: a byte write to the even address is duplicated into
//!    both bytes of the 16-bit register; a byte write to the odd address is
//!    ignored (MAME: "accessing the LSB only is not mapped"; Geolith duplicates
//!    on even-address byte writes). A read of an odd byte in the LSPC window is
//!    open bus in MAME (the low byte of the prefetched word) and 0xFF in
//!    `FBNeo`. Status bits: 15..7 raster line counter, 3 PAL flag (LSPC2 only),
//!    2..0 auto-animation counter; the counter value is the screen line plus
//!    0x100, wrapping so the chain runs 0xF8–0x1FF (MAME). Geolith counts lines
//!    with an offset of 8 from MAME's and adds 0xF8, giving the same values.
//!    S-NG-AV owns the rest. \[3]\[9]
//! 9. **System identity bits (BIOS detection of AES vs MVS).** Status B bit 7
//!    reads 0 on AES and 1 on MVS (consensus: MAME input ports and Geolith;
//!    `FBNeo` chooses AES or MVS behaviour from the BIOS in use). The Universe BIOS
//!    on AES additionally reads bits 3 and 4 of `320001` and needs them clear
//!    (MAME `aes` port comment, Geolith comment); on MVS those bits are coin
//!    3 and coin 4. `300081` bit 6 is a sense input: MAME wires it low for the
//!    JAMMA single-slot boards (MV-1, MV-1F, MV-1FZ) and high for the two-,
//!    four- and six-slot MVS boards. Geolith's comment says "0 = 2 slots,
//!    1 = 4 or 6" (and it always reports 0), and `FBNeo` sets the bit from its
//!    configured slot count the same way: low for one or two slots, high for
//!    four or six. The two-slot board is therefore the only case where MAME
//!    differs. Adopted: low for one and two slots, high for four and six
//!    (two of three voices), `single-source (MAME)` for the two-slot exception.
//!    `320001` bit 5 is the six-slot sense (high on six slots in all three).
//!    The BIOS uses these to pick the slot count and shows a piracy screen when
//!    board and BIOS disagree (MAME note). [U-2408] \[1]\[6]\[11]
//! 10. **Z80 link.** Two single-byte latches: command (68000 → Z80) and reply
//!     (Z80 → 68000).
//!     - The 68000 writes the command with a byte write to the *even* address
//!       320000 (a word write sends the high byte). The Z80 reads it at port 00.
//!     - The command raises the Z80 NMI only if the Z80 has enabled NMIs (port
//!       08 write enables, port 18 write disables) (consensus). The three
//!       references differ on *when*: MAME ANDs "command pending" with "NMI
//!       enabled", so the NMI is a level that stays asserted until the Z80
//!       reads port 00 or writes port 00, and enabling NMIs while a command is
//!       pending raises it immediately; Geolith and `FBNeo` pulse the NMI once
//!       at the write if NMIs are already enabled and never again for that
//!       command. MAME is adopted for the board (plan D1), recorded as
//!       `single-source (MAME)`. [U-2405]
//!     - The Z80 writes the reply to port 0C and the 68000 reads it at 320000.
//!       MAME and Geolith return the byte as written. `FBNeo` clears bit 7 of the
//!       reply while a command written by the 68000 has not yet been read by
//!       the Z80 (`single-source (FBNeo)`; it reads like a "pending" flag for
//!       the BIOS). [U-2405]
//!     - At reset the NMI enable is cleared, the pending command is
//!       acknowledged and both latches read zero (consensus in intent: MAME
//!       acknowledges, Geolith and `FBNeo` zero the values). \[1]\[7]\[11]
//!     - The BIOS handshake after reset (which commands the 68000 sends, which
//!       reply codes it waits for, and the Z80 side's self-test) is **not
//!       settled by any pinned source** and is *not* guessed here. It is an
//!       oracle task: a CPU trace of the BIOS up to the first game frame. [U-2405]
//! 11. **Interrupts: levels and vectors.** The cartridge board uses autovectors.
//!     Level 1 is `VBlank`, level 2 is the raster (timer) interrupt and level 3
//!     is a single request raised at power-on (consensus: MAME levels and the
//!     level-3 flop, Geolith `IRQ_VBLANK` 1 / `IRQ_TIMER` 2 / `IRQ_RESET` 3 and
//!     autovector acknowledge, `FBNeo` `VBlank` 1 / scanline 2). The 68000
//!     autovector addresses are level n → vector 24 + n, byte address
//!     (24 + n) × 4: `$64`, `$68`, `$6C`. **Contrast with the Neo Geo CD**
//!     (`crates/top-core/src/ngcd/irq.rs`): on the CD the LSPC timer is
//!     level 3 with vector number `$19` (address `$64`), `VBlank` is level 1
//!     with vector number `$1A` (address `$68`) and two more sources share
//!     level 2 (decoder `$15`, drive `$16`); it uses vectors from its own
//!     table. On the cartridge boards the raster interrupt is level 2 and
//!     `VBlank` is level 1 with the standard autovectors, and nothing shares a
//!     level. Do not reuse the NGCD routing or the NGCD acknowledge lifetime.
//!     \[1]\[8]\[10]\[11]\[12]
//! 12. **Fix layer and Z80 ROM source (Q5) and the AES.** Latch Q5 selects, at
//!     the same time, whether the fix layer comes from the board's SFIX ROM or
//!     the cartridge S ROM, and whether the Z80's low 32 KiB comes from SM1 or
//!     from M1. The BIOS starts on the board's ROMs and the cartridge's header
//!     code can swap. On the **AES** there is no SM1/SFIX pair and the Q5 bit is
//!     not wired: MAME uses the cartridge ROMs always; Geolith starts the
//!     Z80 on the cartridge M1 for AES. The MVS system-ROM pair (SM1, SFIX)
//!     therefore is *not* an AES firmware role. A cartridge's M1 range and
//!     the effect of swapping at run time are S-NG-CART's and U-2414. \[1]\[6]\[7]
//! 13. **Interrupt requests and acknowledge (cartridge boards).** Three
//!     independent request flops, one per level. `VBlank` sets level 1;
//!     the raster timer sets level 2; level 3 is set once at power-on. The
//!     68000's acknowledge cycle does *not* clear a request. Software clears
//!     them with a 16-bit write to the LSPC acknowledge register at 3C000C:
//!     bit 2 clears `VBlank`, bit 1 clears the raster request, bit 0 clears the
//!     power-on request (consensus: MAME's pending flags and `update_interrupts`,
//!     Geolith's `m68k_set_virq` on events and clear on this write, `FBNeo`'s
//!     acknowledge bookkeeping). Requests are re-evaluated each time any
//!     flop changes; a request that is already pending and not cleared keeps
//!     its line asserted, so a handler that forgets the write is re-entered.
//!     The power-on level-3 request is created at power-on, not on a soft
//!     reset (MAME: set in machine start and only re-evaluated by reset;
//!     Geolith: raised only on a hard reset; `FBNeo` models no level-3
//!     request, `single-source` divergence). [U-2403] \[1]\[6]\[8]\[11]
//! 14. **Watchdog.** A counter reset by a write to `300001` (any value) and
//!     expiring after 3,244,030 master clocks resets the machine (MAME and
//!     Geolith agree on the figure, MAME credits a community measurement;
//!     `FBNeo` uses eight fields, 3,244,032 master clocks, a two-clock
//!     difference). The reset is a soft reset: both CPUs, the sound chip and the
//!     LSPC restart, vectors return to the BIOS, and the level-3 request is not
//!     re-raised. Work RAM and battery RAM keep their contents (single-source
//!     (Geolith): its reset path touches only the CPUs, sound chip and LSPC;
//!     MAME's watchdog schedules a framework soft reset, assumed the same and
//!     unverified; `FBNeo`'s reset was not inspected for this). Games use the timeout as a protection:
//!     they initialise backup RAM, spin, and expect the watchdog to reset them;
//!     a core that never expires it makes such a game continue into a "failed
//!     check" path (MAME note). The AES is treated differently: MAME maps no
//!     watchdog on AES, Geolith and `FBNeo` run it for every cartridge board.
//!     Adopted: active on both (two of three), `single-source (MAME)` for
//!     the opposite. [U-2407] \[1]\[6]\[8]\[11]
//! 15. **Raster interrupt timer.** A 32-bit counter loaded through two 16-bit
//!     writes (3C0008 high, 3C000A low), decremented once per dot (every four
//!     master clocks), requesting level 2 when it expires, if enabled. The
//!     control bits are bits 7..4 of the mode register (3C0006; its high byte is
//!     the auto-animation speed, S-NG-AV): **bit 4 enable**; **bit 5 reload the counter when the low
//!     word is written**; **bit 6 reload at the `VBlank` reload point**; **bit 7
//!     reload when the counter reaches zero** (repeat). The counter value
//!     loaded is the reload value; MAME's timer fires `reload + 1` dots after
//!     the load (it is programmed with the count plus one), Geolith's counter
//!     decrements to zero from `reload` (no +1), `FBNeo` adds an internal offset
//!     of eight "pixel" positions to its model (approximation, `single-source`).
//!     The one-dot difference is recorded and **adopted as Geolith's** for the
//!     LSPC (shared chip, plan D1); S-NG-AV and the oracle settle it.
//!     [U-2402] \[1]\[6]\[9]\[11]
//! 16. **Interrupt instants.** `VBlank` (level 1) is requested 58 master clocks
//!     after the start of the `VBlank` line: MAME's comment states that /VBLANK
//!     falls 56 master clocks after the rising edge of /HSYNC on line 224 and
//!     the IRQ flop sets two clocks later; Geolith requests it at 29 68000
//!     cycles (58 master clocks) into the corresponding line. The timer's
//!     "reload at `VBlank`" point is 1,146 master clocks after the start of the
//!     same line in both (MAME's constant; Geolith's cycle 573 of 768).
//!     Consensus on the two figures; the phase of line start against the
//!     physical HSYNC is not known. [U-2402] \[1]\[2]\[3]\[9]
//! 17. **BIOS size.** Most BIOS ROMs are 128 KiB and are mapped at C00000 with
//!     the mirror to CFFFFF. The two MV-1C mask-ROM images are 512 KiB. MAME
//!     keeps the whole image in the region but maps only the first 128 KiB;
//!     Geolith reads at address `& 0x1FFFF`. Whether the hardware banks the
//!     other three 128 KiB is unknown. The dumps do not depend on it: in
//!     `sp-45.sp1` the four quarters are identical and in `sp-j3.sp1` the
//!     upper three are blank (CORPUS0, `crates/top-content/src/firmware/neogeo.rs`
//!     quirk 3). [U-2410] \[1]\[6]
//! 18. **Wait states.** The cartridge connector carries ROMWAIT, PWAIT0, PWAIT1
//!     and PDTACT lines so that slow ROM can stall the 68000 (the signals are
//!     in the MAME connector table). No reference models cartridge wait states:
//!     MAME lists "68000 waitstates on ROM region access, determined by jumpers
//!     on cart" as a known driver issue, `FBNeo` has no wait model, and Geolith
//!     calls its CPU's timeslice hook with 1 on cartridge ROM reads and on RAM
//!     and banked-window writes and with 2 on card accesses; the hook adds the
//!     same amount to its total and remaining counters, so its effect on the
//!     reported cycle count is unverified. Memory-card accesses cost 2 extra
//!     68000 cycles in MAME and Geolith (consensus). Adopted: zero cartridge
//!     wait states, two for the card; the hardware table is [U-2400]. \[1]\[6]
//! 19. **Open bus and empty slot.** Reads from unmapped ranges return the last
//!     word on the bus, usually the next instruction word, in MAME (it re-reads
//!     the word at the 68000 program counter, with a recursion guard that
//!     returns 0xFFFF). Geolith returns 0xFF / 0xFFFF for unmapped reads and
//!     for an unmapped cartridge window. `FBNeo` returns 0xFF / 0xFFFF
//!     (`~0`), with 200000–2FFFFF and the battery-RAM range on the AES also
//!     explicitly "open bus → all ones". An empty MVS slot or AES slot reads
//!     0xFFFF from the P ROM in MAME (the region is filled with 0xFF), so the
//!     BIOS finds no header and shows its "no cartridge" screen. Adopted:
//!     the last instruction word the 68000 has taken (prefetch register IRC)
//!     for an unmapped address (plan D1, board reference), and all-ones for
//!     an absent cartridge. The composition does not re-read program memory,
//!     so a recursion guard of 0xFFFF does not apply; before the first
//!     prefetch, IRC is the power-on value 0. That difference from a re-read
//!     of the program counter is recorded in [U-2401].
//!     \[1]\[6]\[11]
//! 20. **Latch and register write widths.** The latch and output ranges decode
//!     the odd byte. An even-byte write or a read of a write-only register has
//!     no defined result in any reference. A word write to 3A00xx or 3800xx is
//!     ignored by Geolith, routed to the odd byte by MAME's `umask 0x00ff`
//!     map entry, and passed to a generic splitter by `FBNeo` that was not
//!     inspected. Adopted: only odd-byte writes act, every
//!     other access to these two ranges is ignored on write and open bus on
//!     read. [U-2413] \[1]\[6]
//!
//! ## Firmware roles and accepted images (MAME set, per board row)
//!
//! Roles: **BIOS** (68000 system ROM, byte-swapped pairs in MAME's loader),
//! **SM1** (Z80 system ROM), **SFIX** (system fix-layer ROM), **L0** (000-lo,
//! the Y-zoom ROM). All values below are from the MAME `neogeo` and `aes`
//! BIOS tables at the pinned revision. CORPUS0 (#824) found every one of them
//! in the maintainer's private corpus; sizes, byte order, accepted rows, the
//! game-carried images and the missing firmware are in
//! `crates/top-content/src/firmware/neogeo.rs`. Hash equality is the
//! identification; the file names are MAME's. SHA-1:
//! \[1]
//!
//! ```text
//! MVS boards (MV-1 .. MV-6F), 68000 BIOS, 128 KiB unless stated
//! sp-s2.sp1      4f5ed7105b7128794654ce82b51723e16e389543   Europe, 1 slot (also seen on 2 and 4 slot)
//! sp-s.sp1       09576ff20b4d6b365e78e6a5698ea450262697cd   Europe, 4 slot, earlier
//! sp-45.sp1      cdf1f49e3ff2bac528c21ed28449cf35b7957dc1   Asia, NEO-MVH MV-1C, 512 KiB mask ROM
//! sp-s3.sp1      720a3e20d26818632aedf2c2fd16c54f213543e1   Asia, MV-1B
//! sp-u2.sp1      5c6bba07d2ec8ac95776aa3511109f5e1e2e92eb   US, 2 slot
//! sp-e.sp1       5dbff7531cf04886cde3ef022fb5ca687573dcb8   US, 6 slot (older)
//! sp1-u2         62d372269e1b3161c64ae21123655a0a22ffd1bb   US, 4 slot
//! sp1-u4.bin     866817f47aa84d903d0b819d61f6ef356893d16a   US, 4 slot (MV-4F)
//! sp1-u3.bin     73d774746196f377111cd7aa051cc8bb5dd948b3   US, 6 slot
//! vs-bios.rom    ecf01eda815909f1facec62abf3594eaa8d11075   Japan, versus BIOS, v3
//! sp-j2.sp1      b6f97acd282fd7e94d9426078a90f059b5e9dd91   Japan, older
//! sp1.jipan.1024 18a987ce2229df79a8cf6a84f968f0e42ce4e59d   Japan, older
//! japan-j3.bin   e92910e20092577a4523a6b39d578a71d4de7085   Japan, MV-1B, latest
//! sp1-j3.bin     46b2b409b5b68869e367b40c846373623edb632a   Japan, 6 slot
//! sp-j3.sp1      52c21ea817928904b80745a8c8d15cbad61e1dc1   Japan, NEO-MVH MV-1C, 512 KiB mask ROM
//! sp-1v1_3db8c   fe1c6dd3dfcf97d960065b1bb46c1e11cb7bf271   Japanese hotel custom board
//!
//! AES (all 128 KiB)
//! neo-epo.bin    1b3b22092f30c4d1b2c15f04d1670eb1e9fbea07   Asia console
//! neo-po.bin     4e4a440cae46f3889d20234aebd7f8d5f522e22c   Japan console
//! neodebug.rom   081c49aa8cc7dad5939833dc1b18338321ea0a07   official development ROM, home base board
//!
//! Universe BIOS (a hack, identified firmware per ADR-0016 conventions; 128 KiB each)
//! 4.0 938a0bda7d9a357240718c2cec319878d36b8f72   3.3 0ad92efb0c2338426635e0159d1f60b4473d0785
//! 3.2 c92f18c3f1edda543d264ecd0ea915240e7c8258   3.1 29329a3448c2505e1ff45ffa75e61e9693165153
//! 3.0 97a5eff3b119062f10e31ad6f04fe4b90d366e7f   2.3 5b02900a3ccf3df168bdcfc98458136fd2b92ac0
//! 2.3 older 1b8a72c720cdb5ee3f1d735bbcf447b09204b8d9  2.2 5241a4fb0c63b1a23fd1da8efa9c9a9bd3b4279c
//! 2.1 c23732c4491d966cf0373c65c83c7a4e88f0082c   2.0 37bcd4d30f3892078b46841d895a6eff16dc921e
//! 1.3 eca8851d30557b97c309a0d9f4a9d20e5b14af4e   — usable on MVS and AES down to here —
//! 1.2 682e13ec1c42beaa2d04473967840c88fd52c75a   1.2 older af88ef837f44a3af2d7144bb46a37c8512b67770
//! 1.1 4153d533c02926a2577e49c32657214781ff29b7   1.0 3b4c0cd26c176fc6b26c3a2f95143dd478f6abf9
//!                                                  — 1.2 and older: MVS only (incompatible with AES)
//!
//! Other roles (128 KiB each)
//! sm1.sm1        42f9d7ddd6c0931fd64226a60dc73602b2819dcf   Z80 system ROM — MVS rows only
//! sfix.sfix      fd4a618cdcdbf849374f0a50dd8efe9dbab706c3   system fix ROM — MVS rows only
//! 000-lo.lo      5992277debadeb64d1c1c64b0a92d9293eaf7e4a   L0 zoom ROM — MVS and AES rows
//! ```
//!
//! Role rules (consensus MAME's two BIOS definitions \[1]; Geolith's MVS
//! loader needs `sm1` and `sfix`, its AES loader needs only the BIOS and `000-lo`
//! \[8]):
//!
//! - An **MVS** row loads BIOS + SM1 + SFIX + L0. The SM1/SFIX shown is from one
//!   board (MAME says a NEO-MVH MV1FS board and asks whether other boards use
//!   other system sets). MAME's board table says the MV-1B has no SM1 ROM, so
//!   it would run the cartridge's M1 as the AES does; MAME does not model that
//!   and loads SM1 for every MVS row. [U-2410]
//! - An **AES** row loads BIOS + L0 and **never** the SM1/SFIX pair; it uses the
//!   cartridge's M1 and S.
//! - The development ROM `neodebug.rom` is a diagnostic AES row.
//! - The Universe BIOS is identified firmware with *per-claim eligibility*:
//!   it is a third-party hack, not a vendor image. As ADR-0016 does for the
//!   Neo Geo CD (its section on firmware identity, around line 156), it is a
//!   separate firmware identity that a claim must name; claims that need
//!   vendor behaviour (movies, netplay, accuracy) refuse it, because the
//!   guest can enable cheats after boot. The L0 hash is the
//!   one already catalogued for the Neo Geo CD (`crates/top-content/src/firmware/ngcd.rs`),
//!   so L0 is a shared role across both systems.
//!
//! ## Chipset revisions
//!
//! MAME's board table groups the MVS by video chipset \[1]. What each
//! generation changes at the system level (the video-chip differences are
//! S-NG-AV's):
//!
//! ```text
//! Generation 1  LSPC-A0 + PRO-B0 + PRO-C0     MV-1, MV-2B, MV-4, MV-6       original, full I/O, card header
//! Generation 2  LSPC2-A2 + NEO-B1             MV-1F, MV-1FZ, MV-2F, MV-4F   PAL flag in status register; no card header on MV-1F/1FZ
//! Generation 3  NEO-MGA + NEO-GRC             MV-1A, MV-1ACH, MV-1AX        drops coin lockouts and mahjong inputs; MV-1AX soldered BIOS
//! Generation 4  NEO-GRC2                      MV-1B                         soldered BIOS, no SM1 ROM, 8-pin header (trackball / 4-player)
//! Generation 5  NEO-GRZ                       MV-1C                         vertical slot; 8-pin header; mask-ROM BIOS
//! ```
//!
//! MAME models only the generation-2 combination in code (LSPC2, one set of
//! timings for every MVS and AES); the differences above are the board table's
//! comments, not emulated behaviour. In particular no reference gives a
//! different timer, interrupt or latch behaviour for the older chip set; the
//! rows exist for S-NG-AV and I-NG-VARIANTS to qualify. [U-2411] \[1]
//!
//! ## "Debug DIPs"
//!
//! The development BIOS and the AES jumper JP1 exist for debugging: shorting
//! JP1 raises a 68000 bus error and the development BIOS responds with its
//! monitor (MAME `aes` port). Separately, `FBNeo` exposes two *debug DIP*
//! bytes by writing them to the memory the 32-bit pointer stored at address
//! `$00010E` of the cartridge header points at: byte 0 at the pointer, byte 1
//! at the pointer + 1 (`FBNeo`: its frontend writes them whenever the value
//! changes; reset clears them). The pointer is part of the cartridge header
//! (S-NG-CART); the bytes live in the game's own RAM. Single-source (`FBNeo`);
//! no other reference models them. [U-2412] \[1]\[11]
//!
//! # Known unknowns
//!
//! - [U-2400] — Cartridge and card wait states on 68000 accesses
//! - [U-2401] — Open bus, empty slot and unmapped writes
//! - [U-2402] — Interrupt instants and raster timer phase
//! - [U-2403] — Interrupt request lifetime and the power-on level-3 request
//! - [U-2404] — Palette bank latch polarity
//! - [U-2405] — Z80 command, NMI and reply protocol and the BIOS handshake
//! - [U-2406] — AES crystal and field rate
//! - [U-2407] — Watchdog scope on AES and across reset
//! - [U-2408] — System-type and slot-count sense bits
//! - [U-2409] — Bank select out of range and the initial window
//! - [U-2410] — BIOS role matrix per board and the 512 KiB BIOS
//! - [U-2411] — Chipset revision differences at the system level
//! - [U-2412] — Debug DIPs and the development BIOS
//! - [U-2413] — Latch power-on state and write widths
//! - [U-2414] — Z80 ROM source swap side effects
//!
//! # References
//!
//! All pinned revisions are those in `docs/process/CLEAN-ROOM.md` (the Neo Geo
//! AES / MVS cartridge row). Citations name behaviour; nothing is copied.
//!
//! 1. MAME driver `src/mame/snk/neogeo.cpp`, [`7713cf71`](https://github.com/mamedev/mame/blob/7713cf7196a5f412c206117ce2c0d01320e5379f/src/mame/snk/neogeo.cpp)
//!    — `ref: mame@7713cf7196a5f412c206117ce2c0d01320e5379f:src/mame/snk/neogeo.cpp`:
//!    known issues 28–36, board table 60–135, connector pins 392–460,
//!    watchdog 500–515, timer constants 754–757, display-position timers
//!    760–883, Z80 NMI 885–889, system outputs 929–1000, command write 1002–1007,
//!    unmapped read 1016–1036, battery SRAM 1043–1054, memory card 1063–1109,
//!    audio bank read 1112–1118, vector and audio-source latch 1127–1139, bank
//!    select 1141–1160, Z80 bank init 1313–1352, slot switch 1392–1546,
//!    machine start and reset 1548–1687, vector overlay 1689–1707, 68000 maps
//!    1709–1766, Z80 maps 1777–1805, input ports 1813–1903, JP1 1901–1905,
//!    system latch wiring 1921–1996, board models 2013–2122, AES start 2124–2149,
//!    BIOS roles and sets 2190–2412.
//! 2. MAME `src/mame/snk/neogeo.h` — `ref: mame@7713cf7196a5f412c206117ce2c0d01320e5379f:src/mame/snk/neogeo.h:32-40`
//!    (clock macros and the `VBlank` request delay).
//! 3. MAME `src/mame/snk/neogeo_v.cpp` — `ref: mame@7713cf7196a5f412c206117ce2c0d01320e5379f:src/mame/snk/neogeo_v.cpp:82-93,176-270`
//!    (palette bank and shadow latches, status register, register widths).
//! 4. MAME `src/mame/snk/neogeo_spr.h` — `ref: mame@7713cf7196a5f412c206117ce2c0d01320e5379f:src/mame/snk/neogeo_spr.h:10-15`
//!    (raster totals).
//! 5. MAME `src/mame/snk/ng_memcard.cpp` — `ref: mame@7713cf7196a5f412c206117ce2c0d01320e5379f:src/mame/snk/ng_memcard.cpp:95-117`
//!    (card read and write conditions).
//! 6. Geolith `src/geo_m68k.c` — [`b165a0df`](https://github.com/libretro/geolith-libretro/blob/b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43/src/geo_m68k.c)
//!    `ref: Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo_m68k.c`:
//!    cartridge reads 790–978, writes 980–1250, reset 1280–1296, acknowledge
//!    1339–1367, bank select 196–215 and 1477.
//! 7. Geolith `src/geo_z80.c` — `ref: Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo_z80.c:61-284`
//!    (memory and port map, bank select, NMI, reset, initial banks).
//! 8. Geolith `src/geo.c` — `ref: Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo.c:48-54,174-293,482-497,733-822`
//!    (clock dividers, line and frame lengths, watchdog constant, BIOS selection
//!    per system, reset, watchdog and run loop).
//! 9. Geolith `src/geo_lspc.c` and `src/geo_lspc.h` — `ref: Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo_lspc.c:473-505,1017-1036`
//!    and `src/geo_lspc.h:35-48` (status register, timer control, `VBlank` request
//!    and reload points, raster constants).
//! 10. Geolith `src/geo_m68k.h` — `ref: Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo_m68k.h:51-59`
//!     (interrupt levels and timer control bits).
//! 11. `FBNeo` `src/burn/drv/neogeo/neo_run.cpp` — [`c6e0c699`](https://github.com/finalburnneo/FBNeo/blob/c6e0c6995e71524e90757740645c857257cefd44/src/burn/drv/neogeo/neo_run.cpp)
//!     `ref: FBNeo@c6e0c6995e71524e90757740645c857257cefd44:src/burn/drv/neogeo/neo_run.cpp`:
//!     refresh 86–95, board type 436–453, IRQ bookkeeping 1846–1866, Z80 ports
//!     1708–1822, command send 1901–1909, byte and word handlers 2035–2310,
//!     system and latch writes 2122–2306, timer control 2389–2490, reset
//!     3764–3861, levels 4045–4051, debug DIPs 4885–4896, watchdog 4944–4953.
//! 12. Neo Geo CD IRQ routing — `crates/top-core/src/ngcd/irq.rs` and
//!     `docs/adr/0016-neo-geo-cd-family.md` (contrast only).
//! 13. M-NG plan r2, decisions D1 (references), D3 (time units) and phase 1:
//!     <https://plans.paulo.dev/p/m-ng-neo-geo-aes-mvs-b5b38b21>.
//! 14. `docs/process/CLEAN-ROOM.md`, "Existing emulators are the baseline" and
//!     "Third-party data in the repository".
//! 15. Community developer pages (the neogeodev wiki) were **not** re-read for
//!     this spec. Where the emulator sources cite community register names
//!     (Geolith comments), this header uses its own wording instead.
//!
//! Provenance. Written 2026-12-17 by an agent that read the references above
//! only as evidence. No reference-source file was copied. The scratch clones
//! were fetched at the pinned revisions and removed afterwards. This spec makes
//! no hardware measurement; `hw-measured` appears nowhere.
//!
//! The index of unknowns is `docs/unknowns/INDEX.md`.

/// MVS master clock (MMC), Hz. Consensus \[2]\[8].
pub const MVS_MASTER_HZ: u32 = 24_000_000;

/// AES documented crystal, Hz. Single-source (MAME comment, neogeo.cpp:33);
/// the AES core in MAME and the other references uses [`MVS_MASTER_HZ`].
/// [U-2406]
pub const AES_DOCUMENTED_CRYSTAL_HZ: u32 = 24_167_829;

/// MVS calendar chip crystal, Hz. Single-source (MAME board drawing, neogeo.cpp:145).
pub const RTC_CRYSTAL_HZ: u32 = 32_768;

/// Master clocks per 68000 clock. Consensus \[2]\[8].
pub const MCLK_PER_68000: u32 = 2;
/// Master clocks per Z80 clock. Consensus \[2]\[8].
pub const MCLK_PER_Z80: u32 = 6;
/// Master clocks per YM2610 clock. Consensus \[2]\[8].
pub const MCLK_PER_YM2610: u32 = 3;
/// Master clocks per dot. Consensus \[2]\[8].
pub const MCLK_PER_DOT: u32 = 4;

/// Dots per line. Consensus \[4]\[9].
pub const DOTS_PER_LINE: u32 = 384;
/// Lines per field. Consensus \[4]\[9]\[11].
pub const LINES_PER_FIELD: u32 = 264;
/// Master clocks per line. Consensus \[8].
pub const MCLK_PER_LINE: u32 = 1_536;
/// Master clocks per field. Consensus \[8].
pub const MCLK_PER_FIELD: u32 = 405_504;

/// Watchdog timeout in master clocks. Consensus (MAME, Geolith) \[1]\[8];
/// `FBNeo` uses eight fields (3,244,032).
pub const WATCHDOG_MCLK: u32 = 3_244_030;

/// 68000 interrupt level of the `VBlank` request. Consensus \[1]\[10]\[11].
pub const IRQ_LEVEL_VBLANK: u8 = 1;
/// 68000 interrupt level of the raster (timer) request. Consensus \[1]\[10]\[11].
pub const IRQ_LEVEL_RASTER: u8 = 2;
/// 68000 interrupt level of the power-on request. Single-source in `FBNeo` (absent)
/// but consensus between MAME and Geolith \[1]\[10].
pub const IRQ_LEVEL_POWER_ON: u8 = 3;

/// Master clocks after the `VBlank` line's start at which level 1 is requested.
/// Consensus on the figure (MAME comment, Geolith 29 CPU cycles) \[2]\[9].
pub const VBLANK_IRQ_DELAY_MCLK: u32 = 58;
/// Master clocks after the `VBlank` line's start of the timer reload point.
/// Consensus (MAME, Geolith) \[1]\[9].
pub const TIMER_RELOAD_POINT_MCLK: u32 = 1_146;

/// Raster timer control bit: enable (mode register bit 4). Consensus \[1]\[10]\[11].
pub const TIMER_CTRL_ENABLE: u8 = 0x10;
/// Raster timer control bit: reload when the low word is written. Consensus \[1]\[10]\[11].
pub const TIMER_CTRL_RELOAD_ON_WRITE: u8 = 0x20;
/// Raster timer control bit: reload at the `VBlank` reload point. Consensus \[1]\[10].
pub const TIMER_CTRL_RELOAD_AT_VBLANK: u8 = 0x40;
/// Raster timer control bit: reload when the counter reaches zero. Consensus \[1]\[10].
pub const TIMER_CTRL_RELOAD_AT_ZERO: u8 = 0x80;

/// Work RAM size in bytes, mirrored through the 1 MiB at 100000. Consensus \[1]\[6].
pub const WORK_RAM_BYTES: usize = 0x1_0000;
/// Battery-backed RAM size in bytes (MVS). Consensus \[1]\[6].
pub const BACKUP_RAM_BYTES: usize = 0x1_0000;
/// Original memory-card size in bytes. Consensus \[1]\[5]\[6].
pub const MEMCARD_BYTES: usize = 0x800;
/// First address of the cartridge's banked P window. Consensus \[1]\[6].
pub const P_WINDOW_BASE: u32 = 0x20_0000;
/// First address of the bank-select write range. Consensus \[1]\[6].
pub const P_BANK_SELECT_BASE: u32 = 0x2F_FFF0;
/// Size of the BIOS window at C00000 in bytes. Consensus (MAME map) \[1]\[6].
pub const BIOS_WINDOW_BYTES: usize = 0x2_0000;

const _: () = {
    assert!(MCLK_PER_LINE == DOTS_PER_LINE * MCLK_PER_DOT);
    assert!(MCLK_PER_FIELD == MCLK_PER_LINE * LINES_PER_FIELD);
    assert!(VBLANK_IRQ_DELAY_MCLK < TIMER_RELOAD_POINT_MCLK);
    assert!(TIMER_RELOAD_POINT_MCLK < MCLK_PER_LINE);
    // The watchdog is a little under eight fields.
    assert!(WATCHDOG_MCLK < 8 * MCLK_PER_FIELD);
    assert!(WATCHDOG_MCLK + 8 > 8 * MCLK_PER_FIELD);
};

#[cfg(test)]
mod tests {
    use super::*;

    /// The field rate in micro-hertz is the figure all three references agree on.
    #[test]
    fn field_rate_is_the_consensus_value() {
        let micro_hz = u64::from(MVS_MASTER_HZ) * 1_000_000 / u64::from(MCLK_PER_FIELD);
        assert_eq!(micro_hz, 59_185_606);
    }

    /// The documented AES crystal on the MVS raster would give about 59.599 Hz.
    #[test]
    fn documented_aes_crystal_field_rate() {
        let micro_hz = u64::from(AES_DOCUMENTED_CRYSTAL_HZ) * 1_000_000 / u64::from(MCLK_PER_FIELD);
        assert_eq!(micro_hz, 59_599_483);
    }
}
