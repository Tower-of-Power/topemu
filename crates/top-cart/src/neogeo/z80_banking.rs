// SPDX-License-Identifier: MPL-2.0
//! NEO-ZMC Z80 memory controller: fixed and banked windows of the M1 ROM (S-NG-CART, part 5).
//!
//! This is a specification module. It holds no code yet. I-NG-CART1 implements
//! it. It shares the cartridge overview in [`super`] and the sample buses in
//! [`super::pcm_buses`]. The Z80 core and the sound latch are S-NG-SYS and
//! S-NG-AV.
//!
//! # Used in
//!
//! Every Neo Geo AES and MVS cartridge. The NEO-ZMC and NEO-ZMC2 chips sit on
//! the CHA board. Later cartridges fold the same bank scheme into larger
//! protection and decryption chips (CMC) that behave the same towards the Z80
//! \[1].
//!
//! # Overview
//!
//! The Z80 has 64 KiB of address space. The lower 32 KiB is fixed. Four windows
//! from `$8000` up are banked from M1. The top 2 KiB is RAM. A bank is selected
//! by *reading* a Z80 I/O port. The upper 8 bits of the port address, which the
//! Z80 drives from register A or B during an I/O instruction, are the bank
//! number. The value read back is not used.
//!
//! # Memory map (Z80)
//!
//! ```text
//! Range           Size    Content
//! $0000..$7FFF    32 KiB  fixed: M1 bytes $0000..$7FFF, or the BIOS Z80 ROM (SM1) when the
//!                         BIOS bit of the system latch selects the board ROM
//! $8000..$BFFF    16 KiB  window 3: M1 bank, unit 16 KiB
//! $C000..$DFFF     8 KiB  window 2: M1 bank, unit 8 KiB
//! $E000..$EFFF     4 KiB  window 1: M1 bank, unit 4 KiB
//! $F000..$F7FF     2 KiB  window 0: M1 bank, unit 2 KiB
//! $F800..$FFFF     2 KiB  Z80 RAM
//! ```
//!
//! # Port map (Z80 I/O, low 8 bits of the port address)
//!
//! ```text
//! Port   Read                               Write
//! $00    sound command from the 68000,      clear the pending-command flag
//!        acknowledges the NMI request
//! $04-07 YM2610 registers                   YM2610 registers
//! $08    select window 0 bank (2 KiB)       NMI enable
//! $09    select window 1 bank (4 KiB)       (none; Geolith also treats it as NMI enable)
//! $0A    select window 2 bank (8 KiB)       (none; Geolith also treats it as NMI enable)
//! $0B    select window 3 bank (16 KiB)      (none; Geolith also treats it as NMI enable)
//! $0C    (see S-NG-SYS)                     reply to the 68000
//! $18    (see quirk 7)                      NMI disable
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Bank number is the high port byte.** A read of port `$08..$0B` selects
//!    the bank given by bits 15 to 8 of the I/O address. With `IN A,(n)` those
//!    bits are the old value of A. With `IN r,(C)` they are B. The 8-bit
//!    port number is `n` or C. The `top-z80` I/O read hook must therefore pass
//!    the full 16-bit I/O address. A core that passes only the low byte cannot
//!    implement this chip. Confidence `consensus` (MAME, Geolith, `FBNeo`)
//!    \[2]\[3]\[4].
//! 2. **Window assignment.** Port `$08` selects the 2 KiB window at `$F000`,
//!    `$09` the 4 KiB window at `$E000`, `$0A` the 8 KiB window at `$C000`,
//!    `$0B` the 16 KiB window at `$8000`. Confidence `consensus`.
//! 3. **Bank width and base.** The bank address is the bank number times the
//!    window size, taken inside a 256 KiB bank space. The usable bank bits are
//!    4 for 16 KiB, 5 for 8 KiB, 6 for 4 KiB and 7 for 2 KiB, so the high port
//!    bits above those are ignored. The window shows M1 bytes starting at that
//!    address, counted from the start of the M1 member. Confidence
//!    `consensus` (the three emulators apply the same masks \[2]\[3]\[4]).
//! 4. **Reset mapping.** All four windows start linear: the window at `$8000`
//!    shows M1 `$8000..$BFFF`, `$C000` shows `$C000..$DFFF`, `$E000` shows
//!    `$E000..$EFFF` and `$F000` shows `$F000..$F7FF`, so the Z80 sees the M1
//!    image of a 64 KiB program at its natural addresses. Confidence
//!    `consensus (MAME, Geolith, FBNeo)` for the emulation contract \[2]\[3]\[4].
//!    Both MAME and Geolith state in comments that the real chip starts with
//!    every bank at zero and that the linear start exists for games that never
//!    bank \[2]\[3]. The comment is `single-source` (a quote of the community wiki
//!    and a hardware verification claim, not re-read). U-2416.
//! 5. **Small M1 images.** A 64 KiB M1 has no banking need. The linear reset
//!    mapping shows it at its natural addresses (`$F800..$FFFF` of the image is
//!    hidden behind Z80 RAM). A 32 KiB image is not in the catalogue. MAME
//!    doubles the member in memory so that bank math needs no special case
//!    \[5]; `TopEmu` keeps M1 once and wraps a bank address with the rule in
//!    quirk 6.
//! 6. **Bank address beyond the M1 size.** MAME masks the bank address with
//!    `(M1 size - 1) & $3FFFF`. For a power-of-two M1 of at most 256 KiB this is a
//!    wrap by the M1 size (a 64 KiB M1 repeats every 64 KiB, a 128 KiB M1 every
//!    128 KiB). `FBNeo` and Geolith do not wrap by the M1 size and index their buffer with the
//!    bank address as is \[3]\[4].
//!    Contract: MAME, `single-source (MAME)`. Two catalogue facts are outside
//!    the rule: M1 sizes above 256 KiB (512 KiB for 12 entries), whose upper
//!    part no 18-bit bank address reaches, and one 192 KiB M1. U-2424.
//! 7. **Port decode.** MAME ignores bits 4 to 7 of the low port byte for these
//!    reads, so `$18..$1B`, `$28..$2B` and so on also bank-select. Geolith and
//!    `FBNeo` decode the whole low byte and treat `$18` as the NMI-disable write
//!    port only \[2]\[3]\[4]. The writes at `$08` and `$18` (NMI enable and
//!    disable) are read-versus-write splits at the same decode in all three, and
//!    games use `$08`/`$18` for NMI. Contract: only `$08..$0B` read ports select
//!    banks (the cleaner consensus of Geolith and `FBNeo`). Whether a read at
//!    `$18..$1B` or the other mirrors selects a bank on hardware is U-2417.
//! 8. **The fixed window and the BIOS.** The 32 KiB fixed window reads the cartridge
//!    M1 or the BIOS ROM, chosen by the system latch (S-NG-SYS). Banked windows
//!    always read the cartridge M1. On an AES the Z80 BIOS ROM may be absent, and
//!    then the fixed window always reads the cartridge M1 \[2].
//! 9. **RAM.** `$F800..$FFFF` is 2 KiB RAM. The mirror and bus behaviour of writes
//!    into ROM ranges is S-NG-SYS.
//! 10. **State.** The four bank numbers (not their addresses) are the saved
//!     state, with the system latch bit. Order of stores for the savestate chunk
//!     is S-NG-SYS. A restored state must show the same windows.
//! 11. **Bank selection is not instruction timing.** The bank takes effect for
//!     the next opcode or data fetch after the I/O read completes. A fetch in
//!     the same instruction that selected the window (the rest of the M1 cycle of
//!     the next instruction) belongs to the Z80 timing spec. U-2417 lists the
//!     sub-cycle case.
//!
//! # Known unknowns
//!
//! - U-2416: reset value of the banks on hardware (zero versus linear).
//! - U-2417: decode of mirrors of the select ports, the bank bits above the
//!   window-specific width, and the effective cycle of a switch.
//! - U-2424: M1 sizes that are not powers of two or exceed 256 KiB.
//!
//! # References
//!
//! 1. MAME board notes for the NEO-ZMC family (`ref:
//!    MAME@7713cf7:src/mame/snk/neogeo.cpp:185-212`) and the comment on
//!    banking by later chips (`:1339-1349`).
//! 2. MAME Z80 map, port map, bank-select read, bank tables and reset hack
//!    (`ref: MAME@7713cf7:src/mame/snk/neogeo.cpp:1112-1118` bank read,
//!    `:1313-1350` tables and initial banks, `:1777-1801` maps).
//! 3. Geolith Z80 (`ref: Geolith@b165a0d:src/geo_z80.c:66-97` map,
//!    `:109-150` ports and bank math, `:246-256` reset and its comment).
//! 4. `FBNeo` Z80 (`ref: FBNeo@c6e0c69:src/burn/drv/neogeo/neo_run.cpp:881-935`
//!    bank setters, `:1262-1270` initial banks, `:1708-1740` port reads).
//! 5. MAME cartridge slot loader duplicating the Z80 member (`ref:
//!    MAME@7713cf7:src/devices/bus/neogeo/slot.cpp:252-259`).
//!
//! Provenance. The three emulators were read at the pinned revisions. No code or
//! comment text is copied. The community wiki page on Z80 banking, which MAME's
//! board notes and Geolith's reset comment name, was not re-read for this spec.
