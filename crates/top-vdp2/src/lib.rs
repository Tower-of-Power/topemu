// SPDX-License-Identifier: MPL-2.0
//! # Sega Saturn VDP2 (Sega 315-5690)
//!
//! ## Used in
//!
//! Sega Saturn, all console models.
//!
//! ## Overview
//!
//! VDP2 generates the raster. It draws four normal scroll planes (NBG0 to
//! NBG3) and two rotation planes (RBG0, RBG1), reads the VDP1 display buffer
//! as the sprite layer, and combines everything by priority with windows,
//! colour calculation, colour offset, shadow, a line colour screen and a
//! back screen. It owns 512 KiB of VRAM in up to four banks (A0, A1, B0, B1)
//! and 4 KiB of colour RAM. Official \[1].
//!
//! It runs on the system clock; the dot clock is the system clock / 4 in the
//! normal modes and / 2 in the high-resolution modes. A line has 427 dots in
//! the 320-dot modes and 455 in the 352-dot modes; a field has 263 lines on
//! NTSC and 313 on PAL without interlace. \[1] gives no totals; the figures
//! are a reading of \[3].
//!
//! ## Register / port map
//!
//! Offsets from the VDP2 register base (CPU address `05F8_0000h`); 16-bit
//! registers. Official \[1].
//!
//! ```text
//! 000 TVMD     002 EXTEN    004 TVSTAT   006 VRSIZE
//! 008 HCNT     00A VCNT     00C (none)   00E RAMCTL
//! 010 CYCA0L   012 CYCA0U   014 CYCA1L   016 CYCA1U
//! 018 CYCB0L   01A CYCB0U   01C CYCB1L   01E CYCB1U
//! 020 BGON     022 MZCTL    024 SFSEL    026 SFCODE
//! 028 CHCTLA   02A CHCTLB   02C BMPNA    02E BMPNB
//! 030 PNCN0    032 PNCN1    034 PNCN2    036 PNCN3
//! 038 PNCR     03A PLSZ     03C MPOFN    03E MPOFR
//! 040 MPABN0   042 MPCDN0   044 MPABN1   046 MPCDN1
//! 048 MPABN2   04A MPCDN2   04C MPABN3   04E MPCDN3
//! 050 MPABRA   052 MPCDRA   054 MPEFRA   056 MPGHRA
//! 058 MPIJRA   05A MPKLRA   05C MPMNRA   05E MPOPRA
//! 060 MPABRB   062 MPCDRB   064 MPEFRB   066 MPGHRB
//! 068 MPIJRB   06A MPKLRB   06C MPMNRB   06E MPOPRB
//! 070 SCXIN0   072 SCXDN0   074 SCYIN0   076 SCYDN0
//! 078 ZMXIN0   07A ZMXDN0   07C ZMYIN0   07E ZMYDN0
//! 080 SCXIN1   082 SCXDN1   084 SCYIN1   086 SCYDN1
//! 088 ZMXIN1   08A ZMXDN1   08C ZMYIN1   08E ZMYDN1
//! 090 SCXN2    092 SCYN2    094 SCXN3    096 SCYN3
//! 098 ZMCTL    09A SCRCTL   09C VCSTAU   09E VCSTAL
//! 0A0 LSTA0U   0A2 LSTA0L   0A4 LSTA1U   0A6 LSTA1L
//! 0A8 LCTAU    0AA LCTAL    0AC BKTAU    0AE BKTAL
//! 0B0 RPMD     0B2 RPRCTL   0B4 KTCTL    0B6 KTAOF
//! 0B8 OVPNRA   0BA OVPNRB   0BC RPTAU    0BE RPTAL
//! 0C0 WPSX0    0C2 WPSY0    0C4 WPEX0    0C6 WPEY0
//! 0C8 WPSX1    0CA WPSY1    0CC WPEX1    0CE WPEY1
//! 0D0 WCTLA    0D2 WCTLB    0D4 WCTLC    0D6 WCTLD
//! 0D8 LWTA0U   0DA LWTA0L   0DC LWTA1U   0DE LWTA1L
//! 0E0 SPCTL    0E2 SDCTL    0E4 CRAOFA   0E6 CRAOFB
//! 0E8 LNCLEN   0EA SFPRMD   0EC CCCTL    0EE SFCCMD
//! 0F0 PRISA    0F2 PRISB    0F4 PRISC    0F6 PRISD
//! 0F8 PRINA    0FA PRINB    0FC PRIR     0FE (none)
//! 100 CCRSA    102 CCRSB    104 CCRSC    106 CCRSD
//! 108 CCRNA    10A CCRNB    10C CCRR     10E CCRLB
//! 110 CLOFEN   112 CLOFSL   114 COAR     116 COAG
//! 118 COAB     11A COBR     11C COBG     11E COBB
//!
//! TVMD    bit 15 DISP, bit 8 BDCLMD, bits 7..6 LSMD, bits 5..4 VRESO,
//!         bits 2..0 HRESO
//! EXTEN   bit 9 EXLTEN, bit 8 EXSYEN, bit 1 DASEL, bit 0 EXBGEN
//! TVSTAT  bit 9 EXLTFG, bit 8 EXSYFG, bit 3 VBLANK, bit 2 HBLANK, bit 1 ODD,
//!         bit 0 PAL (read only)
//! VRSIZE  bit 15 VRAMSZ, bits 3..0 version (read)
//! RAMCTL  bit 15 CRKTE, bits 13..12 CRMD, bit 9 VRBMD, bit 8 VRAMD,
//!         bits 7..0 rotation data bank selects (2 bits per bank)
//! CYCxxx  four 4-bit access codes per register, slot 0 in the top nibble;
//!         two registers (L then U) give the eight slots of a bank
//! BGON    bits 12..8 transparency off for R0, N3, N2, N1, N0;
//!         bits 5..0 display on for R1, R0, N3, N2, N1, N0
//! SPCTL   bits 13..12 SPCCCS, bits 10..8 SPCCN, bit 5 SPCLMD, bit 4 SPWINEN,
//!         bits 3..0 SPTYPE
//! CCCTL   bit 15 BOKEN, bits 14..12 BOKN, bit 10 EXCCEN, bit 9 CCRTMD,
//!         bit 8 CCMD, bits 6..0 colour calculation enables
//! ```
//!
//! ## Behaviour and quirks
//!
//! 1. **VRAM access is scheduled by software.** Each bank has eight access
//!    slots per unit of dots. The cycle pattern registers give each slot to
//!    the pattern name read or the character read of one normal plane, to a
//!    vertical cell scroll table read, to the CPU, or to nothing. A plane
//!    needs 1, 2 or 4 pattern name slots for a reduction of 1, 1/2 or 1/4,
//!    and as many character slots times 1, 2, 4 or 8 for a colour depth of 4,
//!    8, 16 or 32 bits, in an order that leaves time between the pattern name
//!    and the character. Official \[1] pp. 31 to 36;
//!    [`Registers::check_cycle_pattern`] checks a setting against it. The
//!    chip checks nothing. Here a plane reads a bank if at least one slot of
//!    the bank serves it, and reads 0 from any other bank. Reading of \[3].
//!    The shifts that late slots cause are known but not modelled: U-4820.
//! 2. **Register latching.** \[1] pp. 125 and 128 say that a scroll value or a
//!    coordinate increment written in horizontal blanking changes the picture
//!    from the next line, and p. 16 asks for DISP to be set in vertical
//!    blanking. Reading of \[3] for the whole rule: a line is drawn from the
//!    registers, VRAM and colour RAM as they are at its dot 0. The table
//!    addresses are read at the first active line only and counted from there.
//!    NBG2 and NBG3 count rows from their vertical scroll value: the first
//!    active line loads it, and so does a write, so the line after a write
//!    shows the row written. Clearing DISP blanks at once; setting it waits
//!    for the next field. [`latch_class`] gives the class of each register;
//!    what a console does between two dots 0 is U-4821.
//! 3. **Resolutions.** `HRESO` 0 to 3 select 320, 352, 640 and 704 dots; 4
//!    to 7 are the same widths for the 31 kHz monitor and are out of scope.
//!    `VRESO` 0 to 2 select 224, 240 and 256 lines; 256 exists on PAL only
//!    and code 3 is not allowed. `LSMD` 0 is no interlace, 2 single-density
//!    and 3 double-density interlace. Official \[1] pp. 16 to 18. On NTSC the
//!    codes 2 and 3 count as 0 and 1; on PAL code 3 counts as 2. Reading of
//!    \[3].
//! 4. **Colour RAM modes.** `CRMD` 0: 1024 colours of 15 bits; a write to one
//!    half also goes to the other. 1: 2048 colours of 15 bits. 2: 1024 colours
//!    of 24 bits in two words. Official \[1] pp. 43 to 46. In mode 2 the two
//!    words of a colour sit in the two halves of the memory, so data written
//!    in one mode and read in another moves; code 3 acts as 2; a byte write
//!    stores the whole word on the bus. Reading of \[3].
//! 5. **Read access.** Only the first registers (TVMD to RAMCTL) are
//!    documented as readable; reads of the others are part of U-4801. A read
//!    of TVSTAT clears the two latch flags. Official \[1] p. 22.
//! 6. **Counter latch.** HCNT and VCNT hold the counters as last latched: by
//!    the external latch signal when EXTEN bit 9 enables it (the light gun),
//!    otherwise by a read of EXTEN. Official \[1] p. 19.
//! 7. **Counter format.** HCNT holds the dot from bit 1 up, with bit 0 for
//!    the half dot of the high-resolution modes. VCNT holds the line; in
//!    double-density interlace the line from bit 1 up, with bit 0 set in the
//!    even field. Official \[1] p. 24 for all but one row: its table puts the
//!    line of the other modes at bit 1 too, while \[3] and \[4] both put it at
//!    bit 0. This crate follows them (U-4822). Both counters end at `1FFh`: the
//!    lines from vertical sync and the dots from horizontal sync on read as
//!    negative numbers. Reading of \[3]. The half dot is always 0 here.
//! 8. **Raster edges.** HBLANK rises after the last active dot and falls at
//!    dot 0. Horizontal sync starts at dot 347 (320-dot modes) or 375, and the
//!    line counter, VBLANK and the field flag step there. The VBLANK flag
//!    rises with the step past the last active line and falls with the step to
//!    line 0; it also reads 1 while DISP is 0. The blanking output to the
//!    other chips falls one line earlier and does not follow DISP. Reading of
//!    \[3]; no console measurement (U-4802).
//! 9. **Interlace.** The field flag flips at vertical sync, which starts one
//!    line earlier than without interlace. The odd field has one line less
//!    than the even one, 262 and 263 on NTSC. The odd field shows the upper
//!    row of each pair. Without interlace the flag reads 1 (official \[1] p. 23).
//!    Reading of \[3] for the rest.
//! 10. **Pattern names.** An entry has two words, or one word completed by ten
//!     supplement bits. The entry gives the character number in units of 32
//!     bytes for every colour depth. The cells of a 2 x 2 character follow one
//!     another in memory, and a flip acts on the whole character. The console
//!     has 4 Mbit of VRAM, so the top bit of a character number and of a map
//!     address is lost. Official \[1] pp. 53 to 78.
//! 11. **Maps.** A normal plane repeats a map of 2 x 2 planes of 1, 2 or 4
//!     pages. The nine map bits count pages of the current page size, and a
//!     plane of several pages ignores the low bits. Official \[1] pp. 79 to 88.
//!     With reduction up to 1/4, the map of NBG0 goes on below with the four
//!     planes of NBG2, and that of NBG1 with those of NBG3. Official \[1] p. 85,
//!     figure 4.16; neither \[3] nor \[4] models it. Bitmaps start on a 128 KiB
//!     boundary and repeat. Official \[1] pp. 86 and 93.
//! 12. **Coordinates.** NBG0 and NBG1 take `scroll + increment * counter` with
//!     8 fraction bits, and drop the fraction of the result. NBG2 and NBG3 have
//!     no fraction and an increment of 1. Official \[1] pp. 122 to 128. In the
//!     high-resolution modes the counter counts the narrow dots.
//! 13. **Planes that lose their slots.** NBG2 is not displayed while NBG0
//!     needs four character slots or more, and NBG3 likewise for NBG1; an NBG0
//!     of 16.7 million colours removes NBG1 to NBG3. Official \[1] p. 61 and
//!     p. 130, table 5.2. With RBG0 and RBG1 both on, no normal plane is
//!     displayed. Official \[1] p. 49.
//! 14. **Transparency.** Colour code 0 is transparent in the palette formats,
//!     and a clear top bit in the direct formats, unless BGON bits 8 to 12 say
//!     otherwise. Official \[1] pp. 48 and 57.
//! 15. **Colour RAM entry.** The palette number sits above the colour code to
//!     give 11 bits, and the offset of CRAOFA or CRAOFB is added to the top
//!     three. Official \[1] pp. 214 to 217.
//! 16. **Sprite types.** SPCTL selects one of sixteen layouts of priority
//!     bits, ratio bits, shadow bit and colour code; types C to F share bits
//!     between the fields. With SPCLMD set, a pixel with its top bit set is a
//!     15-bit colour and uses priority and ratio register 0. Official \[1]
//!     pp. 200 to 208. The types do not follow the frame buffer shape: an 8-bit
//!     pixel read as a 16-bit type has its top byte set, a 16-bit pixel read as
//!     an 8-bit type gives its low byte. Reading of \[3] and \[4].
//! 17. **Sprite transparency.** Data of 0 is transparent. The highest even
//!     colour code of the type is the normal shadow. In types 2 to 7 a pixel
//!     with nothing but the shadow bit is a shadow without a colour, or
//!     transparent when the bit is used as the sprite window. Reading of \[3].
//! 18. **Priority.** The highest priority number shows; 0 is transparent. With
//!     equal numbers the order is sprite, RBG0, NBG0 or RBG1, NBG1, NBG2, NBG3.
//!     Official \[1] pp. 224 to 226.
//! 19. **Special priority.** SFPRMD can take the low bit of the priority number
//!     from the pattern name (mode 1), or from the pattern name and the colour
//!     code together (mode 2). Official \[1] pp. 227 to 229. In the settings that
//!     \[1] forbids, a direct colour in mode 2 acts as in mode 1, and mode 3
//!     clears the bit. Reading of \[3].
//! 20. **Colour calculation enables.** CCCTL bits 0 to 6 request calculation
//!     for NBG0 (or RBG1), NBG1 (or the external screen), NBG2, NBG3, RBG0,
//!     line colour and sprites respectively. Bit 10 enables extended
//!     calculation and bit 15 gradation. Selecting a mode or a gradation
//!     screen alone enables neither. Official \[1] pp. 240 to 242.
//!
//! 21. **Rotation coordinates.** RPTA is a word address with bit 0
//!     ignored and bit 6 forced to 0 for A or 1 for B. Xst and Yst load
//!     on line zero. Following lines add the signed vertical increment
//!     except where a one-shot RPRCTL bit requests a reload. Sample both
//!     tables at active line entry while rotation is enabled (U-4821).
//!     For each output axis the matrix projects the view-relative start,
//!     horizontal step and viewpoint relative to the centre. Scale the
//!     first two together, then add the third, centre and translation.
//!     Official \[1] pp. 147, 151–158, 163–164. Coordinates, matrix and
//!     steps have ten fraction bits, scales have sixteen. Truncating each
//!     projected start and step before scaling and using the new line's
//!     increment are single-source \[3].
//! 22. **RBG0.** A fixed parameter set (RPMD 0 or 1) selects a
//!     four-by-four map of planes. Each plane uses the ordinary cell,
//!     page and pattern rules with CHCTLB, PNCR, PLSZ and MPOFR. RAMCTL
//!     assigns banks to pattern names (2) or characters (3). CRAOFB low
//!     selects the palette offset. Screen-over 0 repeats the map. Mode 1
//!     repeats the set's OVPNR character outside the map, using one-word
//!     decoding and PNCR supplements regardless of the map's entry size.
//!     Mode 2 clips to the display area, mode 3 to a 512-dot square.
//!     PRIR supplies priority, with
//!     the RBG0 special priority field. Official \[1] pp. 60–64, 79–88,
//!     115–116, 149–150, 214–217, 224–229. Missing bank assignments give
//!     zero data as for normal cells (U-4820).
//!     CHCTLB bit 9 selects a 512-wide bitmap. Bit 10 selects 256 or
//!     512 rows. The selected set's MPOFR field counts 128 KiB units,
//!     RAMCTL assignment 3 supplies the dots and BMPNB supplies the
//!     palette and special bits. The bitmap dimensions replace the map
//!     bounds. Mode 1 is forbidden, mode 3 repeats a short bitmap twice
//!     within the square. Official \[1] pp. 60–62, 81, 86, 112–115, 149,
//!     283–284.
//!
//! 23. **Colour calculation.** Keep the first three visible dots in priority
//!     order, with BACK below the layers. Only the top enables the final
//!     operation. For scroll layers SFCCMD 0 adds no test, 1 requires
//!     the special bit, 2 also tests SFCODE (palette only), and 3 checks the palette MSB
//!     or direct RGB. SPCTL tests the sprite's resolved priority against
//!     SPCCN (less or equal, equal, greater or equal), or the colour MSB
//!     for condition 3. Official \[1] pp. 207, 220–226, 230–231, 245–247.
//!     CCCTL bit 8 selects saturated addition. Otherwise bit 9 chooses
//!     the top or second ratio r in CCR registers. Weight the top by
//!     (31 − r)/32 and the second by (r + 1)/32. Official \[1] pp. 234–235,
//!     240–244. Truncate once after summing (consensus \[3]\[4]).
//! 24. **Offset.** After composition, CLOFEN and CLOFSL for the winning
//!     screen select whether to add A or B's signed nine-bit components.
//!     Clamp each result to 0–255. BACK uses bit 5, sprites bit 6.
//!     Official \[1] pp. 256, 258–260, 294.
//! 25. **Back screen.** BKTA is a VRAM word address. Ignore bit 18 on
//!     4 Mbit chips. Read RGB555 without bit 15. BKCLMD selects a single
//!     colour or successive words, one per field line. Double density
//!     interleaves the two fields. Official \[1] pp. 175–177. Sample the
//!     base on line zero and advance according to line mode (single-source
//!     \[3], U-4821).
//! 26. **Line colour screen.** LCTA addresses VRAM words like BKTA,
//!     including the field stride in per-line mode (LCCLMD). The low
//!     eleven bits of each word select a colour RAM entry without an
//!     offset. After priority, LNCLEN bits 0–4 select scroll winners and
//!     bit 5 selects sprites. Insert the colour below the selected winner.
//!     CCRLB bits 0–4 supply its ratio when using the second image ratio.
//!     Only the winner enables ordinary calculation. CCCTL bit 5 controls
//!     the next stage of extended calculation. Official \[1] pp. 172–174,
//!     216, 230–231, 242–244. Base and step sampling as for BACK
//!     (single-source \[5] M6, U-4821).
//! 27. **Shadow.** A winning normal shadow reveals the underlying
//!     image, halving its final components after calculation and offset
//!     if the corresponding SDCTL bit (0–5) is set. An MSB-only shadow
//!     also requires SDCTL bit 8. In sprite types 2–7 a coloured sprite
//!     with the shadow bit set shades itself independently of SDCTL.
//!     Normal shadow takes precedence and sprite windows disable MSB
//!     shadow. Official \[1] pp. 225, 256–260.
//! 28. **Extended calculation.** In normal display, CCCTL bit 10
//!     can replace the second colour with the mean of the second and
//!     third before the ordinary calculation. The second screen must
//!     enable calculation. In colour RAM modes 1 and 2, the third must
//!     be RGB. BACK is RGB and has no calculation enable. Lower images
//!     use the screen enable alone. SFCCMD only tests the winner.
//!     With line insertion the line becomes second, and the previous
//!     second and third become third and fourth. Apply the same rule,
//!     then if the third also enables calculation, halve its contribution
//!     in mode 0 (weights 2:1:0 over four). In modes 1 and 2, replace
//!     the third by its mean with the fourth only for an RGB fourth.
//!     Official \[1] pp. 236–238, 241–242, 246. Truncate each mean
//!     (single-source \[5] M9).
//! 29. **Gradation.** CCCTL bit 15 overrides extended calculation
//!     and line insertion in normal display with colour RAM mode 0. Bits 14–12 select
//!     sprite, RBG0, NBG0, reserved, NBG1, NBG2, NBG3 or reserved.
//!     When that screen ranks first or second its filtered colour takes
//!     second place. Average the two preceding samples of the screen,
//!     then average with the current one. Official \[1] pp. 238–241.
//!     Repeat the first sample at the left edge and truncate each mean
//!     (single-source \[5] M9). See U-4873 for boundaries and ratios.
//!
//! ## Known unknowns
//!
//! - U-4820: display result of illegal or late VRAM cycle patterns.
//! - U-4821: which registers latch per line, per field or at once.
//! - U-4802: the dot of each blanking edge on a console.
//! - U-4873: gradation at boundaries and second-image ratio selection.
//! - U-4822: the bit position of the line in VCNT without double density.
//!
//! ## References
//!
//! 1. Sega, *VDP2 User's Manual*: registers, VRAM access, scroll screens,
//!    rotation, windows, priority and colour calculation chapters. Document
//!    ST-058-R2-060194; page numbers are the printed ones.
//! 2. Tower of Power, `docs/research/saturn/README.md` §4.1 and §4.3.
//! 3. Mednafen, Saturn module, `vdp2.c` and `vdp2_render.c`, read for
//!    behaviour (plan decision D1). Rotation at libretro-mirrors/mednafen-git
//!    `f0ee9d595db68ad5247ba5ac6a8367fdced9c3fc`, `src/ss/vdp2.cpp:119–177`
//!    (fields and increments), `src/ss/vdp2.cpp:507–543` (line sampling and
//!    projection), `src/ss/vdp2_render.cpp:2051–2054` (scaling).
//!    Colour and latch references at `src/ss/vdp2_render.cpp:718–773,
//!    817–827,923–934,2319–2348,2368–2408,2416–2606,3066–3094,3121–3147`.
//! 4. Ymir, `vdp2_regs.hpp`, read as the second reference. Colour at
//!    StrikerX3/Ymir `e12c8689a1fb8d85d679315abc815a6add9fd310`,
//!    `libs/ymir-core/src/ymir/hw/vdp/renderer/vdp_renderer_sw.cpp:4137–4239`.
//! 5. Tower of Power, `docs/research/saturn/vdp2.md`, R-06 register
//!    sampling and colour calculation corner cases (M6, M8, M9, Y4).
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

mod access;
mod latch;
mod mix;
mod plane;
mod raster;
mod sprite;

pub use access::{CycleFault, PlaneAccess};
pub use latch::{LatchClass, latch_class};
pub use mix::{LINE_WIDTH, front};
pub use plane::{Format, Pattern, PlaneDot};
pub use raster::{Edge, LineKind, SYNC_DOT_320, SYNC_DOT_352, Vertical};
pub use sprite::{SpriteDot, SpriteKind};

use top_state::{
    MemBlock, MemClass, MemId, StateError, Stateful, file, ordered_blocks, pod_struct,
};

/// VRAM size in bytes.
pub const VRAM_BYTES: usize = 0x8_0000;
/// Colour RAM size in bytes.
pub const COLOUR_RAM_BYTES: usize = 0x1000;
/// Words in one half of the colour RAM.
const COLOUR_RAM_HALF: usize = COLOUR_RAM_BYTES / 4;
/// Number of 16-bit registers (offsets 0 to `11Eh`).
pub const REGISTERS: usize = 144;
/// Dots per line in the 320-dot modes, at the normal dot clock.
pub const LINE_DOTS_320: u32 = 427;
/// Dots per line in the 352-dot modes, at the normal dot clock.
pub const LINE_DOTS_352: u32 = 455;
/// Lines per field without interlace, NTSC.
pub const FIELD_LINES_NTSC: u16 = 263;
/// Lines per field without interlace, PAL.
pub const FIELD_LINES_PAL: u16 = 313;

/// Register offsets from the VDP2 register base.
pub mod reg {
    pub const TVMD: u32 = 0x000;
    pub const EXTEN: u32 = 0x002;
    pub const TVSTAT: u32 = 0x004;
    pub const VRSIZE: u32 = 0x006;
    pub const HCNT: u32 = 0x008;
    pub const VCNT: u32 = 0x00A;
    pub const RAMCTL: u32 = 0x00E;
    pub const CYCA0L: u32 = 0x010;
    pub const CYCA0U: u32 = 0x012;
    pub const CYCA1L: u32 = 0x014;
    pub const CYCA1U: u32 = 0x016;
    pub const CYCB0L: u32 = 0x018;
    pub const CYCB0U: u32 = 0x01A;
    pub const CYCB1L: u32 = 0x01C;
    pub const CYCB1U: u32 = 0x01E;
    pub const BGON: u32 = 0x020;
    pub const MZCTL: u32 = 0x022;
    pub const SFSEL: u32 = 0x024;
    pub const SFCODE: u32 = 0x026;
    pub const CHCTLA: u32 = 0x028;
    pub const CHCTLB: u32 = 0x02A;
    pub const BMPNA: u32 = 0x02C;
    pub const BMPNB: u32 = 0x02E;
    pub const PNCN0: u32 = 0x030;
    pub const PNCN1: u32 = 0x032;
    pub const PNCN2: u32 = 0x034;
    pub const PNCN3: u32 = 0x036;
    pub const PNCR: u32 = 0x038;
    pub const PLSZ: u32 = 0x03A;
    pub const MPOFN: u32 = 0x03C;
    pub const MPOFR: u32 = 0x03E;
    pub const MPABN0: u32 = 0x040;
    pub const MPCDN0: u32 = 0x042;
    pub const MPABN1: u32 = 0x044;
    pub const MPCDN1: u32 = 0x046;
    pub const MPABN2: u32 = 0x048;
    pub const MPCDN2: u32 = 0x04A;
    pub const MPABN3: u32 = 0x04C;
    pub const MPCDN3: u32 = 0x04E;
    pub const MPABRA: u32 = 0x050;
    pub const MPCDRA: u32 = 0x052;
    pub const MPEFRA: u32 = 0x054;
    pub const MPGHRA: u32 = 0x056;
    pub const MPIJRA: u32 = 0x058;
    pub const MPKLRA: u32 = 0x05A;
    pub const MPMNRA: u32 = 0x05C;
    pub const MPOPRA: u32 = 0x05E;
    pub const MPABRB: u32 = 0x060;
    pub const MPCDRB: u32 = 0x062;
    pub const MPEFRB: u32 = 0x064;
    pub const MPGHRB: u32 = 0x066;
    pub const MPIJRB: u32 = 0x068;
    pub const MPKLRB: u32 = 0x06A;
    pub const MPMNRB: u32 = 0x06C;
    pub const MPOPRB: u32 = 0x06E;
    pub const SCXIN0: u32 = 0x070;
    pub const SCXDN0: u32 = 0x072;
    pub const SCYIN0: u32 = 0x074;
    pub const SCYDN0: u32 = 0x076;
    pub const ZMXIN0: u32 = 0x078;
    pub const ZMXDN0: u32 = 0x07A;
    pub const ZMYIN0: u32 = 0x07C;
    pub const ZMYDN0: u32 = 0x07E;
    pub const SCXIN1: u32 = 0x080;
    pub const SCXDN1: u32 = 0x082;
    pub const SCYIN1: u32 = 0x084;
    pub const SCYDN1: u32 = 0x086;
    pub const ZMXIN1: u32 = 0x088;
    pub const ZMXDN1: u32 = 0x08A;
    pub const ZMYIN1: u32 = 0x08C;
    pub const ZMYDN1: u32 = 0x08E;
    pub const SCXN2: u32 = 0x090;
    pub const SCYN2: u32 = 0x092;
    pub const SCXN3: u32 = 0x094;
    pub const SCYN3: u32 = 0x096;
    pub const ZMCTL: u32 = 0x098;
    pub const SCRCTL: u32 = 0x09A;
    pub const VCSTAU: u32 = 0x09C;
    pub const VCSTAL: u32 = 0x09E;
    pub const LSTA0U: u32 = 0x0A0;
    pub const LSTA0L: u32 = 0x0A2;
    pub const LSTA1U: u32 = 0x0A4;
    pub const LSTA1L: u32 = 0x0A6;
    pub const LCTAU: u32 = 0x0A8;
    pub const LCTAL: u32 = 0x0AA;
    pub const BKTAU: u32 = 0x0AC;
    pub const BKTAL: u32 = 0x0AE;
    pub const RPMD: u32 = 0x0B0;
    pub const RPRCTL: u32 = 0x0B2;
    pub const KTCTL: u32 = 0x0B4;
    pub const KTAOF: u32 = 0x0B6;
    pub const OVPNRA: u32 = 0x0B8;
    pub const OVPNRB: u32 = 0x0BA;
    pub const RPTAU: u32 = 0x0BC;
    pub const RPTAL: u32 = 0x0BE;
    pub const WPSX0: u32 = 0x0C0;
    pub const WPSY0: u32 = 0x0C2;
    pub const WPEX0: u32 = 0x0C4;
    pub const WPEY0: u32 = 0x0C6;
    pub const WPSX1: u32 = 0x0C8;
    pub const WPSY1: u32 = 0x0CA;
    pub const WPEX1: u32 = 0x0CC;
    pub const WPEY1: u32 = 0x0CE;
    pub const WCTLA: u32 = 0x0D0;
    pub const WCTLB: u32 = 0x0D2;
    pub const WCTLC: u32 = 0x0D4;
    pub const WCTLD: u32 = 0x0D6;
    pub const LWTA0U: u32 = 0x0D8;
    pub const LWTA0L: u32 = 0x0DA;
    pub const LWTA1U: u32 = 0x0DC;
    pub const LWTA1L: u32 = 0x0DE;
    pub const SPCTL: u32 = 0x0E0;
    pub const SDCTL: u32 = 0x0E2;
    pub const CRAOFA: u32 = 0x0E4;
    pub const CRAOFB: u32 = 0x0E6;
    pub const LNCLEN: u32 = 0x0E8;
    pub const SFPRMD: u32 = 0x0EA;
    pub const CCCTL: u32 = 0x0EC;
    pub const SFCCMD: u32 = 0x0EE;
    pub const PRISA: u32 = 0x0F0;
    pub const PRISB: u32 = 0x0F2;
    pub const PRISC: u32 = 0x0F4;
    pub const PRISD: u32 = 0x0F6;
    pub const PRINA: u32 = 0x0F8;
    pub const PRINB: u32 = 0x0FA;
    pub const PRIR: u32 = 0x0FC;
    pub const CCRSA: u32 = 0x100;
    pub const CCRSB: u32 = 0x102;
    pub const CCRSC: u32 = 0x104;
    pub const CCRSD: u32 = 0x106;
    pub const CCRNA: u32 = 0x108;
    pub const CCRNB: u32 = 0x10A;
    pub const CCRR: u32 = 0x10C;
    pub const CCRLB: u32 = 0x10E;
    pub const CLOFEN: u32 = 0x110;
    pub const CLOFSL: u32 = 0x112;
    pub const COAR: u32 = 0x114;
    pub const COAG: u32 = 0x116;
    pub const COAB: u32 = 0x118;
    pub const COBR: u32 = 0x11A;
    pub const COBG: u32 = 0x11C;
    pub const COBB: u32 = 0x11E;
}

/// Index of the register at `offset` in the register array.
#[must_use]
pub const fn index(offset: u32) -> usize {
    (offset as usize / 2) % REGISTERS
}

/// A display layer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Layer {
    Nbg0,
    Nbg1,
    Nbg2,
    Nbg3,
    Rbg0,
    Rbg1,
    Sprite,
    Back,
}

/// Interlace mode, TVMD bits 7..6. Official \[1].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Interlace {
    None,
    SingleDensity,
    DoubleDensity,
    /// Code 1, which \[1] does not define.
    Undefined,
}

/// Colour RAM mode, RAMCTL bits 13..12. Official \[1].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ColourRamMode {
    /// 1024 colours of 15 bits; the upper half holds the same colours.
    Rgb555x1024,
    /// 2048 colours of 15 bits.
    Rgb555x2048,
    /// 1024 colours of 24 bits in two words each.
    Rgb888x1024,
}

/// Who owns one VRAM access slot. Official \[1].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Access {
    /// Pattern name read of NBG0..NBG3.
    PatternName(u8),
    /// Character (or bitmap) read of NBG0..NBG3.
    Character(u8),
    /// Vertical cell scroll table read of NBG0 or NBG1.
    VerticalCellScroll(u8),
    Cpu,
    None,
    /// Codes 8 to B, which \[1] does not define (U-4820).
    Undefined(u8),
}

impl Access {
    /// Decode one 4-bit access code.
    #[must_use]
    pub const fn from_code(code: u8) -> Self {
        match code & 0xF {
            plane @ 0..=3 => Self::PatternName(plane),
            code @ 4..=7 => Self::Character(code - 4),
            code @ 12..=13 => Self::VerticalCellScroll(code - 12),
            14 => Self::Cpu,
            15 => Self::None,
            code => Self::Undefined(code),
        }
    }
}

/// VRAM bank: A0, A1, B0, B1.
pub const BANKS: usize = 4;
/// Access slots per bank.
pub const SLOTS: usize = 8;

/// The register file with typed views of the fields the timing and bus
/// model needs. Layer-specific fields are read by the renderer from the raw
/// words (plan tickets V2-05 onwards).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Registers {
    pub words: [u16; REGISTERS],
}

impl Registers {
    #[must_use]
    pub const fn get(&self, offset: u32) -> u16 {
        self.words[index(offset)]
    }

    /// The display is on (TVMD bit 15).
    #[must_use]
    pub const fn display(&self) -> bool {
        self.get(reg::TVMD) & 0x8000 != 0
    }

    #[must_use]
    pub const fn interlace(&self) -> Interlace {
        match (self.get(reg::TVMD) >> 6) & 3 {
            0 => Interlace::None,
            2 => Interlace::SingleDensity,
            3 => Interlace::DoubleDensity,
            _ => Interlace::Undefined,
        }
    }

    /// Active dots per line: 320, 352, 640 or 704. The 31 kHz codes give the
    /// same widths.
    #[must_use]
    pub const fn width(&self) -> u32 {
        match self.get(reg::TVMD) & 3 {
            0 => 320,
            1 => 352,
            2 => 640,
            _ => 704,
        }
    }

    /// True in the 640 and 704 dot modes, where the dot clock doubles.
    #[must_use]
    pub const fn high_resolution(&self) -> bool {
        self.get(reg::TVMD) & 2 != 0
    }

    /// True for the 31 kHz monitor codes of `HRESO`, which are out of scope.
    #[must_use]
    pub const fn exclusive_monitor(&self) -> bool {
        self.get(reg::TVMD) & 4 != 0
    }

    /// Active lines per field before interlace doubling: 224, 240 or 256
    /// (quirk 3).
    #[must_use]
    pub const fn height(&self, pal: bool) -> u32 {
        match ((self.get(reg::TVMD) >> 4) & 3, pal) {
            (0, _) | (2, false) => 224,
            (1, _) | (3, false) => 240,
            _ => 256,
        }
    }

    /// Dots per line at the normal dot clock.
    #[must_use]
    pub const fn line_dots(&self) -> u32 {
        if self.get(reg::TVMD) & 1 == 0 {
            LINE_DOTS_320
        } else {
            LINE_DOTS_352
        }
    }

    #[must_use]
    pub const fn colour_ram_mode(&self) -> ColourRamMode {
        match (self.get(reg::RAMCTL) >> 12) & 3 {
            0 => ColourRamMode::Rgb555x1024,
            1 => ColourRamMode::Rgb555x2048,
            _ => ColourRamMode::Rgb888x1024,
        }
    }

    /// VRAM A is split into A0 and A1, and VRAM B into B0 and B1.
    #[must_use]
    pub const fn bank_split(&self) -> (bool, bool) {
        let ramctl = self.get(reg::RAMCTL);
        (ramctl & 0x100 != 0, ramctl & 0x200 != 0)
    }

    /// A layer is switched on in BGON. The sprite layer and the back screen
    /// have no switch.
    #[must_use]
    pub const fn enabled(&self, layer: Layer) -> bool {
        let bgon = self.get(reg::BGON);
        match layer {
            Layer::Nbg0 => bgon & 0x01 != 0,
            Layer::Nbg1 => bgon & 0x02 != 0,
            Layer::Nbg2 => bgon & 0x04 != 0,
            Layer::Nbg3 => bgon & 0x08 != 0,
            Layer::Rbg0 => bgon & 0x10 != 0,
            Layer::Rbg1 => bgon & 0x20 != 0,
            Layer::Sprite | Layer::Back => true,
        }
    }

    /// The eight access slots of each bank, as written.
    #[must_use]
    pub fn cycle_pattern(&self) -> [[Access; SLOTS]; BANKS] {
        let mut pattern = [[Access::None; SLOTS]; BANKS];
        for (bank, slots) in pattern.iter_mut().enumerate() {
            let first = index(reg::CYCA0L) + bank * 2;
            for (slot, access) in slots.iter_mut().enumerate() {
                let word = self.words[first + slot / 4];
                let nibble = (word >> (12 - 4 * (slot % 4))) & 0xF;
                *access = Access::from_code(nibble.to_be_bytes()[1]);
            }
        }
        pattern
    }
}

top_state::pod_struct!(Registers {
    1 => words: [u16; REGISTERS],
});

/// TVSTAT bits.
pub mod tvstat {
    pub const EXLTFG: u16 = 1 << 9;
    pub const EXSYFG: u16 = 1 << 8;
    pub const VBLANK: u16 = 1 << 3;
    pub const HBLANK: u16 = 1 << 2;
    pub const ODD: u16 = 1 << 1;
    pub const PAL: u16 = 1 << 0;
}

/// Registers, counters and latches.
#[expect(
    clippy::struct_excessive_bools,
    reason = "each one is an independent flip-flop of the raster"
)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Vdp2State {
    pub registers: Registers,
    /// Dot within the line, at the normal dot clock.
    pub dot: u16,
    /// Line within the field, from the first active line.
    pub line: u16,
    /// The odd field is being scanned.
    pub odd_field: bool,
    /// HCNT as latched.
    pub hcnt: u16,
    /// VCNT as latched.
    pub vcnt: u16,
    /// TVSTAT latch flags (bits 9 and 8).
    pub latch_flags: u16,
    /// Horizontal phase: active, right border, sync to the end of the line.
    pub h_phase: u8,
    /// The field has passed its last active line.
    pub past_active: bool,
    /// The field has reached vertical sync.
    pub in_sync: bool,
    /// The picture is blanked: outside the active lines, or DISP was 0.
    pub blank: bool,
    /// Vertical position of NBG0 to NBG3 on the current line, without the
    /// scroll value of NBG0 and NBG1. NBG0 and NBG1 have 8 fraction bits.
    pub line_y: [u32; 4],
    /// The same for the next line.
    pub next_y: [u32; 4],
    /// Current Xst and Yst accumulators for rotation sets A and B, Q10.
    pub rotation_origin: [[i32; 2]; 2],
    /// Current word address of the back screen in 4 Mbit VRAM.
    pub back_word: u32,
    /// Current word address of the line colour screen table.
    pub line_word: u32,
}

macro_rules! vdp2_versions {
    ($($id:literal => $name:ident: $ty:ty,)+) => {
        #[allow(clippy::struct_excessive_bools, reason = "independent raster signals")]
        #[derive(Clone, Copy)]
        struct Vdp2V2 {
            $($name: $ty,)+
        }
        pod_struct!(Vdp2V2 { $($id => $name: $ty,)+ });
        #[allow(clippy::struct_excessive_bools, reason = "independent raster signals")]
        #[derive(Clone, Copy)]
        struct Vdp2V3 {
            $($name: $ty,)+
            rotation_origin: [[i32; 2]; 2],
        }
        pod_struct!(Vdp2V3 {
            $($id => $name: $ty,)+
            14 => rotation_origin: [[i32; 2]; 2]; since(3),
        });
        #[allow(clippy::struct_excessive_bools, reason = "independent raster signals")]
        #[derive(Clone, Copy)]
        struct Vdp2V4 {
            $($name: $ty,)+
            rotation_origin: [[i32; 2]; 2],
            back_word: u32,
        }
        pod_struct!(Vdp2V4 {
            $($id => $name: $ty,)+
            14 => rotation_origin: [[i32; 2]; 2]; since(3),
            15 => back_word: u32; since(4),
        });
        pod_struct!(Vdp2State {
            $($id => $name: $ty,)+
            14 => rotation_origin: [[i32; 2]; 2]; since(3),
            15 => back_word: u32; since(4),
            16 => line_word: u32; since(5),
        });
        fn migrate_v2(prior: file::Prior<'_>, out: &mut Vdp2V3) -> Result<(), file::Error> {
            let mut old = Vdp2V2 { $($name: out.$name,)+ };
            prior.decode(&file::Schema {
                tag: Vdp2::CHUNK, version: 2, previous: None,
            }, &mut old)?;
            // No rotation history existed. Both sets reload on line zero.
            *out = Vdp2V3 { $($name: old.$name,)+ rotation_origin: [[0; 2]; 2] };
            Ok(())
        }
        fn migrate_v3(prior: file::Prior<'_>, out: &mut Vdp2V4) -> Result<(), file::Error> {
            let mut old = Vdp2V3 { $($name: out.$name,)+ rotation_origin: out.rotation_origin };
            prior.decode(&file::Schema {
                tag: Vdp2::CHUNK, version: 3, previous: Some(migrate_v2),
            }, &mut old)?;
            // No saved base or mode history. Reconstruct the current address
            // assuming the saved registers held from the start of the field.
            // At H-sync the counter has stepped but dot zero has not latched
            // the new line yet. Line zero will reload the base either way.
            let latched = old.line.saturating_sub(u16::from(old.h_phase == raster::H_SYNC));
            *out = Vdp2V4 {
                $($name: old.$name,)+ rotation_origin: old.rotation_origin,
                back_word: old.registers.table_address(reg::BKTAU, latched, old.odd_field),
            };
            Ok(())
        }
        fn migrate_v4(prior: file::Prior<'_>, out: &mut Vdp2State) -> Result<(), file::Error> {
            let mut old = Vdp2V4 {
                $($name: out.$name,)+ rotation_origin: out.rotation_origin, back_word: out.back_word,
            };
            prior.decode(&file::Schema {
                tag: Vdp2::CHUNK, version: 4, previous: Some(migrate_v3),
            }, &mut old)?;
            // As for BKTA in v3, the saved registers are the only history.
            let latched = old.line.saturating_sub(u16::from(old.h_phase == raster::H_SYNC));
            *out = Vdp2State {
                $($name: old.$name,)+ rotation_origin: old.rotation_origin, back_word: old.back_word,
                line_word: old.registers.table_address(reg::LCTAU, latched, old.odd_field),
            };
            Ok(())
        }
    };
}

vdp2_versions! {
    1 => registers: Registers,
    2 => dot: u16,
    3 => line: u16,
    4 => odd_field: bool,
    5 => hcnt: u16,
    6 => vcnt: u16,
    7 => latch_flags: u16,
    8 => h_phase: u8,
    9 => past_active: bool,
    10 => in_sync: bool,
    11 => blank: bool,
    12 => line_y: [u32; 4],
    13 => next_y: [u32; 4],
}

impl Vdp2State {
    /// All registers zero: display off, 320 x 224, no interlace.
    #[must_use]
    pub const fn power_on() -> Self {
        Self {
            registers: Registers {
                words: [0; REGISTERS],
            },
            dot: 0,
            line: 0,
            odd_field: true,
            hcnt: 0,
            vcnt: 0,
            latch_flags: 0,
            h_phase: 0,
            past_active: false,
            in_sync: false,
            blank: true,
            line_y: [0; 4],
            next_y: [0; 4],
            rotation_origin: [[0; 2]; 2],
            back_word: 0,
            line_word: 0,
        }
    }
}

/// A colour of the picture, 8 bits per component.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Colour {
    pub red: u8,
    pub green: u8,
    pub blue: u8,
    /// The top bit of the stored value: the colour calculation bit of a
    /// colour RAM entry, or the opaque bit of a direct colour.
    pub flag: bool,
}

impl Colour {
    /// A 15-bit colour, red in the low bits. The chip appends three 0 bits
    /// to each component. Official \[1] pp. 43 and 58.
    #[must_use]
    pub const fn from_rgb555(word: u16) -> Self {
        let [_, red] = (word << 3 & 0xF8).to_be_bytes();
        let [_, green] = (word >> 2 & 0xF8).to_be_bytes();
        let [_, blue] = (word >> 7 & 0xF8).to_be_bytes();
        Self {
            red,
            green,
            blue,
            flag: word & 0x8000 != 0,
        }
    }
}

/// Board identity of the fitted VDP2.
#[derive(Clone, Copy, Debug)]
pub struct Config {
    /// The console outputs 50 Hz video (TVSTAT bit 0).
    pub pal: bool,
    /// Value of the version field of VRSIZE.
    pub version: u8,
}

/// The instance path in the machine (ADR-0056 §3).
pub const PATH: [u8; 4] = [5, 0, 0, 0];
const VRAM_ID: MemId = MemId { path: PATH, key: 1 };
const COLOUR_RAM_ID: MemId = MemId { path: PATH, key: 2 };

/// The VDP2.
pub struct Vdp2 {
    config: Config,
    state: Vdp2State,
    vram: MemBlock,
    colour_ram: MemBlock,
}

impl Vdp2 {
    /// File schema for counters and line latches.
    pub const SCHEMA: file::Schema<Vdp2State> = file::Schema {
        tag: Self::CHUNK,
        version: Self::VERSION,
        previous: Some(migrate_v4),
    };

    /// A chip with cleared memories. The power-on contents are undefined on
    /// hardware; integration replaces the zero fill with the project's
    /// seeded fill.
    #[must_use]
    pub fn new(config: Config) -> Self {
        Self {
            config,
            state: Vdp2State::power_on(),
            vram: MemBlock::new(VRAM_ID, MemClass::Volatile, VRAM_BYTES),
            colour_ram: MemBlock::new(COLOUR_RAM_ID, MemClass::Volatile, COLOUR_RAM_BYTES),
        }
    }

    #[must_use]
    pub const fn state(&self) -> &Vdp2State {
        &self.state
    }

    #[must_use]
    pub fn vram(&self) -> &[u8] {
        self.vram.bytes()
    }

    /// Store `bytes` at byte address `address`, wrapped into VRAM. The bus
    /// writes one, two or four bytes at an aligned address, which never cross
    /// the end; a longer range that would is refused and returns `false`.
    #[must_use = "a refused write is a core bug"]
    pub fn write_vram(&mut self, address: u32, bytes: &[u8]) -> bool {
        self.vram
            .write((address as usize) & (VRAM_BYTES - 1), bytes)
    }

    #[must_use]
    pub fn colour_ram(&self) -> &[u8] {
        self.colour_ram.bytes()
    }

    /// Position in the colour RAM of the word the bus addresses (quirk 4).
    const fn colour_ram_word(&self, address: u32) -> usize {
        let word = (address as usize & (COLOUR_RAM_BYTES - 1)) / 2;
        match self.state.registers.colour_ram_mode() {
            ColourRamMode::Rgb555x1024 | ColourRamMode::Rgb555x2048 => word,
            ColourRamMode::Rgb888x1024 => word / 2 + (word % 2) * COLOUR_RAM_HALF,
        }
    }

    fn colour_word(&self, word: usize) -> u16 {
        let bytes = self.colour_ram.bytes();
        u16::from_be_bytes([bytes[2 * word], bytes[2 * word + 1]])
    }

    /// Word read of colour RAM at byte address `address`, wrapped.
    #[must_use]
    pub fn read_colour_ram(&self, address: u32) -> u16 {
        self.colour_word(self.colour_ram_word(address))
    }

    /// Word write of colour RAM at byte address `address`, wrapped. The chip
    /// has no byte write here: the board passes the whole word on the bus.
    /// Returns `false` only if the memory refused the write.
    #[must_use = "a refused write is a core bug"]
    pub fn write_colour_ram(&mut self, address: u32, value: u16) -> bool {
        let word = self.colour_ram_word(address);
        let bytes = value.to_be_bytes();
        let stored = self.colour_ram.write(2 * word, &bytes);
        if self.state.registers.colour_ram_mode() == ColourRamMode::Rgb555x1024 {
            let twin = word ^ COLOUR_RAM_HALF;
            stored && self.colour_ram.write(2 * twin, &bytes)
        } else {
            stored
        }
    }

    /// The colour of entry `entry` in the current mode. The entry wraps at
    /// 1024 or 2048.
    #[must_use]
    pub fn colour(&self, entry: u16) -> Colour {
        let entry = usize::from(entry);
        match self.state.registers.colour_ram_mode() {
            ColourRamMode::Rgb555x1024 => Colour::from_rgb555(self.colour_word(entry % 1024)),
            ColourRamMode::Rgb555x2048 => Colour::from_rgb555(self.colour_word(entry % 2048)),
            ColourRamMode::Rgb888x1024 => {
                let [flag, blue] = self.colour_word(entry % 1024).to_be_bytes();
                let [green, red] = self
                    .colour_word(entry % 1024 + COLOUR_RAM_HALF)
                    .to_be_bytes();
                Colour {
                    red,
                    green,
                    blue,
                    flag: flag & 0x80 != 0,
                }
            }
        }
    }

    /// Lines per field for this console, without interlace.
    #[must_use]
    pub const fn field_lines(&self) -> u16 {
        if self.config.pal {
            FIELD_LINES_PAL
        } else {
            FIELD_LINES_NTSC
        }
    }

    /// The reset input: registers and field state as after power-on. The
    /// horizontal position, the memories and the latched counters stay.
    /// Reading of \[3].
    pub fn reset(&mut self) {
        let old = self.state;
        self.state = Vdp2State {
            dot: old.dot,
            h_phase: old.h_phase,
            hcnt: old.hcnt,
            vcnt: old.vcnt,
            latch_flags: old.latch_flags,
            ..Vdp2State::power_on()
        };
    }

    /// Side-effect-free word read of the register at `offset`. Matches
    /// [`Vdp2::read`] without latching counters on `EXTEN` or clearing latch
    /// flags on `TVSTAT`.
    #[must_use]
    pub const fn peek(&self, offset: u32) -> Option<u16> {
        match offset {
            reg::TVMD | reg::EXTEN | reg::RAMCTL => Some(self.state.registers.get(offset)),
            reg::TVSTAT => Some(self.tvstat()),
            reg::VRSIZE => Some(
                self.state.registers.get(reg::VRSIZE) & 0x8000 | (self.config.version & 0xF) as u16,
            ),
            reg::HCNT => Some(self.state.hcnt),
            reg::VCNT => Some(self.state.vcnt),
            _ => None,
        }
    }

    /// Word read of the register at `offset`. Registers that \[1] does not
    /// document as readable return `None`; the board decides the bus value
    /// (U-4801). A read of TVSTAT clears the latch flags and a read of EXTEN
    /// latches the counters, so this is a bus read, never a debugger peek.
    pub fn read(&mut self, offset: u32) -> Option<u16> {
        match offset {
            reg::TVMD | reg::RAMCTL => Some(self.state.registers.get(offset)),
            reg::EXTEN => {
                let value = self.state.registers.get(offset);
                if value & 0x200 == 0 {
                    self.latch_counters();
                }
                Some(value)
            }
            reg::TVSTAT => {
                let value = self.tvstat();
                self.state.latch_flags = 0;
                Some(value)
            }
            reg::VRSIZE => Some(
                self.state.registers.get(reg::VRSIZE) & 0x8000
                    | u16::from(self.config.version & 0xF),
            ),
            reg::HCNT => Some(self.state.hcnt),
            reg::VCNT => Some(self.state.vcnt),
            _ => None,
        }
    }

    /// Word write of the register at `offset`. Read-only registers and
    /// offsets beyond the last register ignore the write.
    pub fn write(&mut self, offset: u32, value: u16) {
        if offset >= 0x120 || matches!(offset, reg::TVSTAT | reg::HCNT | reg::VCNT) {
            return;
        }
        self.state.registers.words[index(offset)] = value;
        if offset & !1 == reg::TVMD && value & 0x8000 == 0 {
            self.state.blank = true;
        }
        self.reload_rows(offset);
    }
}

impl Stateful for Vdp2 {
    type Scalars = Vdp2State;
    type Config = Config;
    const CHUNK: [u8; 4] = *b"SAV2";
    const VERSION: u16 = 5;

    fn config(&self) -> &Self::Config {
        &self.config
    }

    fn save_scalars(&self, out: &mut Self::Scalars) {
        *out = self.state;
    }

    fn load_scalars(&mut self, source: &Self::Scalars) {
        self.state = *source;
    }

    fn validate(st: &Self::Scalars, config: &Self::Config) -> Result<(), StateError> {
        let lines = if config.pal {
            FIELD_LINES_PAL
        } else {
            FIELD_LINES_NTSC
        };
        if u32::from(st.dot) < LINE_DOTS_352
            && st.line < lines
            && st.back_word < 0x4_0000
            && st.line_word < 0x4_0000
            && st.h_phase < 3
            && st.latch_flags & !(tvstat::EXLTFG | tvstat::EXSYFG) == 0
        {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }

    ordered_blocks!(vram => VRAM_ID, colour_ram => COLOUR_RAM_ID);
}

#[cfg(test)]
mod tests;
