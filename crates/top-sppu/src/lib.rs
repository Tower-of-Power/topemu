// SPDX-License-Identifier: MPL-2.0
//! Super NES picture processing units — S-PPU1 (5C77), S-PPU2 (5C78), and their S-CPUN integration.
//!
//! # Used in
//!
//! Super Famicom and Super NES, NTSC and PAL. The discrete baseline reports
//! S-PPU1 revision 1 and S-PPU2 revision 3. See §9 for evidenced revision
//! differences and the limits of identification from registers (consensus
//! \[1]\[2]\[4], board evidence in \[8]\[9]).
//!
//! # Overview
//!
//! The units turn 64 KiB of word-addressed VRAM, 544 bytes of OAM and 256
//! 15-bit CGRAM words into video. S-PPU1 supplies tile and object data and
//! the Mode 7 multiplier. S-PPU2 handles palette and color composition and
//! exposes the beam counters. The board supplies the master clock, about
//! 21.47727 MHz for NTSC and 21.28137 MHz for PAL. One ordinary dot is four
//! master clocks and can carry two color samples. The digital colors use
//! five bits each for red, green and blue (consensus \[1]\[2]\[3],
//! single-source (Fullsnes) for clock rates \[5]).
//!
//! `TopEmu` uses one catch-up renderer for Play and Exact. A bus strobe or cut
//! observes the fetch and latch sequence in addition to the emitted samples.
//! §2 defines the reference ordering and §10 defines the state a cut retains.
//! These are project requirements from epic #651 \[10].
//!
//! # Register / port map
//!
//! ```text
//! Address     Name       Access and fields
//! $2100       INIDISP    W  Force blank 7, brightness 3:0
//! $2101       OBSEL      W  OBJ size pair 7:5, second table gap 4:3, base 2:0
//! $2102/03    OAMADD     W  Word address low 8 / bit 8, rotation at $2103.7
//! $2104       OAMDATA    W  OAM data, low table commits a byte pair
//! $2105       BGMODE     W  BG4..BG1 large tiles 7:4, BG3 boost 3, mode 2:0
//! $2106       MOSAIC     W  Block size minus one 7:4, BG4..BG1 enables 3:0
//! $2107–0A    BGnSC      W  BG1..4 map bases 7:2, tall 1, wide 0
//! $210B/0C    BGnNBA     W  BG2:BG1 and BG4:BG3 character bases, one nibble each
//! $210D–14    BGnHOFS/   W  BG1..4 H then V, 10-bit values with shared latches
//!             BGnVOFS       $210D/0E also write 13-bit Mode 7 H/V offset
//! $2115       VMAIN      W  Increment after high byte 7, remap 3:2, step 1:0
//! $2116/17    VMADD      W  Word address low/high, preloads read buffer
//! $2118/19    VMDATA     W  VRAM word low/high byte
//! $211A       M7SEL      W  Outside-map behavior 7:6, V/H flip 1:0
//! $211B–1E    M7A..D     W  Signed 16-bit matrix entries, 8 fractional bits
//! $211F/20    M7X/Y      W  Signed 13-bit centers, shared Mode 7 latch
//! $2121       CGADD      W  CGRAM word index, resets byte phase to low
//! $2122       CGDATA     W  CGRAM low/high data pair, high bit ignored
//! $2123–25    WnSEL      W  BG1/2, BG3/4, OBJ/color (low/high nibble)
//!                           Per nibble W2 enable/invert then W1 enable/invert
//! $2126–29    WH0..3     W  W1 left/right then W2 left/right
//! $212A/2B    WnLOG      W  Two bits per target, BG1..4 then OBJ/color
//! $212C/2D    TM/TS      W  Main/sub layer enables, OBJ and BG4..BG1 in 4:0
//! $212E/2F    TMW/TSW    W  Main/sub layer window enables, same order
//! $2130       CGWSEL     W  Main black 7:6, math prevent 5:4, sub select 1,
//!                           direct color 0
//! $2131       CGADSUB    W  Subtract 7, halve 6, backdrop/OBJ/BGs in 5:0
//! $2132       COLDATA    W  B/G/R write enables 7:5, component value 4:0
//! $2133       SETINI     W  External sync 7, EXTBG 6, pseudo-hires 3,
//!                           overscan 2, OBJ interlace 1, screen interlace 0
//! $2134–36    MPYL/M/H   R  Signed 24-bit Mode 7 product, little endian
//! $2137       SLHV       R  Conditionally latch H/V, return CPU open bus
//! $2138       RDOAM      R  OAM byte and advance
//! $2139/3A    RDVRAM     R  Buffered VRAM word low/high byte
//! $213B       RDCGRAM    R  CGRAM low/high bytes, bit 7 of high from PPU2 bus
//! $213C/3D    OPHCT/VCT  R  Latched H/V, separate alternating 8+1-bit reads
//! $213E       STAT77     R  Time 7, range 6, pin 5, PPU1 bus 4, revision 3:0
//! $213F       STAT78     R  Field 7, latch 6, PPU2 bus 5, PAL 4, revision 3:0
//! ```
//!
//! Register layout is consensus \[1]\[2]\[3]\[4]. The discrete baseline
//! holds the STAT77 pin at zero. SETINI external-sync effects are unknown
//! (U-1529 \[1]\[6]). See §8 for readback from write-only addresses.
//!
//! # Behaviour and quirks
//!
//! ## 1. Raster and blanking
//!
//! Use master clocks from line start (`t`) for deadlines, counter dots
//! (`H`) for latches and logical output positions (`x`, 0–255) for colors.
//! A normal line has 340 dots, H=0–339. H=323 starts at t=1292 and H=327
//! at t=1310. Each lasts six clocks, giving 1,364 clocks total. NTSC
//! non-interlace field 1 at V=240 has 340 four-clock dots (1,360 clocks).
//! Mesen2 applies its short-line test without checking region and still
//! subtracts the extended-dot offsets on that line. Use its short-line
//! duration for NTSC and the region and dot exceptions supported by the
//! hardware timing report and ares. The PAL discrepancy and exceptional
//! dot measurements are tracked in U-1520 (hw-measured \[5] for sampled
//! counter values, emulator discrepancy \[1]\[2]).
//!
//! ```text
//!                         Field 0 (STAT78.7=0)   Field 1 (STAT78.7=1)
//! NTSC non-interlace      262                    262, short V=240
//! NTSC interlace          263                    262
//! PAL  non-interlace      312                    312
//! PAL  interlace          313                    312, long V=311
//! ```
//!
//! The PAL long line takes 1,368 clocks and reaches H=340. Use the ares
//! counter mapping (normal mapping plus H=340 at t=1364–1367) as the
//! provisional schedule. The position and duration of the PAL long-line
//! stretch inside the line remain unknown (U-1520 \[2]\[5]\[6]).
//! Stable field counts are consensus \[1]\[2], with the PAL long-line
//! duration corroborated by \[5]. For writes to SETINI.0 during a field,
//! Mesen2 sets the vertical length at the end of V=0 and uses the live
//! flag in its short-line predicate. ares samples its timing flag at
//! V=128 and uses that sampled flag for both decisions. Follow Mesen2's
//! sampling split for the baseline (single-source (Mesen2) \[1]\[2],
//! U-1520 for silicon).
//!
//! V=0 primes the first visible line and clears range/time overflow at
//! field wrap. Visible output is V=1–224 or V=1–239 with overscan.
//! `VBlank` starts at V=225 or 240 and lasts until V=0. Mesen2 latches
//! overscan at the end of V=0 for output placement and computes the
//! blanking limit from that setting. Write SETINI.2 before that edge to
//! select the current field's limit (single-source (Mesen2) \[1]). Stable
//! geometry is consensus \[1]\[2]\[5]. The board exposes `HBlank` in $4212.6.
//! In Mesen2 it is clear at t=4 through t=1096 inclusive and set elsewhere
//! in the line. `HBlank` indication, HDMA initiation and the three memory
//! grants have distinct edges (single-source (Mesen2) \[1], U-1521).
//!
//! ## 2. Dot table, fetch order and bus strobes
//!
//! In the Mesen2 schedule, consume pending work through the current dot
//! before applying a PPU bus strobe. The dot containing the strobe uses the
//! old inputs for work already due there. CPU, DMA and HDMA all use the
//! timestamp of the actual PPU access. For multiple accesses at one
//! timestamp, advance the pipeline once and apply accesses in bus order.
//! All H values in the table are counter dots. Same-dot silicon subphase
//! ordering is unknown (U-1521 \[1]\[2]\[3]\[5]).
//!
//! ```text
//! H or t              Work due without a CPU access (Mesen2 baseline)
//! V=0,H=0             Wrap field, clear overflow flags and prime the raster
//! H=0–255             OBJ evaluation for following line: even reads X/Y/size,
//!                     odd compares and selects; range overflow on candidate 33
//! H=0–263             BG map, offset and character words, table below
//! t=88                CGRAM contention starts on V=1 through last visible
//! H=23                Output work for x=0 and x=1 first becomes due
//! H=24–277            Output x=H-22, through x=255; palette/mix/brightness
//! H=270–337           OBJ position/attribute setup ahead of row-word fetch
//! H=272–339           OBJ VRAM words in low/high plane pairs, up to 34 tiles;
//!                     extra attribute attempt signals time overflow (§4)
//! t=1096              CGRAM CPU address selected again
//! t=1104              Board starts HDMA window on V=0 through last visible
//! Next H=0            Advance line, publish prepared OBJ data to the new line
//! First VBlank,H=0    VBlank access grant and conditional OAM address reload
//! ```
//!
//! This table is single-source (Mesen2) for absolute phases \[1]. ares and
//! bsnes v115 accuracy PPU evaluate OBJ in one slot every eight clocks,
//! start BG consumption at t=56 and split it into alternating half-dots,
//! and begin OBJ row fetch at t=1080. They update overflow status after
//! OBJ fetch. MAME composites at scanline granularity. These schedules
//! support the fetch dependency order and ordinary rendering, with
//! different visibility at a mid-line read or write \[2]\[3]\[4].
//!
//! The following is one eight-dot BG fetch group, repeated for group
//! `g=0..32` at H=8g+slot. `Mi` is BG i's tilemap word. `Pi.j` is BG
//! i's character word for planes 2j and 2j+1. A prime selects the second
//! 8-sample half of a 16-sample hires entry. OH and OV are BG3 offset
//! words. The order is consensus \[1]\[2]\[3].
//!
//! ```text
//! Mode    0      1      2      3      4       5       6       7
//! 0       M4     M3     M2     M1     P4.0    P3.0    P2.0    P1.0
//! 1       M3     M2     M1     P3.0   P2.0    P2.1    P1.0    P1.1
//! 2       M2     M1     OH     OV     P2.0    P2.1    P1.0    P1.1
//! 3       M2     M1     P2.0   P2.1   P1.0    P1.1    P1.2    P1.3
//! 4       M2     M1     OH     P2.0   P1.0    P1.1    P1.2    P1.3
//! 5       M2     M1     P2.0   P2.0'  P1.0    P1.1    P1.0'   P1.1'
//! 6       M2     M1     OH     OV     P1.0    P1.1    P1.0'   P1.1'
//! 7       Affine map and character lookup per output position, see §6
//! ```
//!
//! Map fetch retains the tile word (tile number, flips, palette, priority)
//! and effective V scroll. Character fetch uses that word and V scroll,
//! samples the character base and live size/row controls, and retains each
//! plane pair independently. Offset fetches supply the following group's
//! map lookups. At output, fine H scroll selects group
//! `floor((x + (HOFS & 7))/8)`. In true hires the same expression selects
//! the map entry and `floor((x + (HOFS & 7))/4) mod 2` selects its half.
//! Fine scroll can change which already-fetched pixels are consumed.
//! This selection reuses the fetched map and planes (single-source (Mesen2)
//! \[1]). ares samples fine scroll into the stream at its BG begin slot \[2].
//!
//! ```text
//! Writes              Value consulted and first eligible effect
//! $2100               Blank gates future fetch/compare work and ports. Blank
//!                     and brightness affect the next uncomposed output dot.
//! $2101               Size at next OBJ position sample. Tile base/gap at next
//!                     attribute sample, before its two character words.
//! $2102–04            Address/rotation changes interact with OAM immediately.
//!                     Rotation sampled at H=0. Patched bytes can affect later
//!                     reads of that entry, including the second OBJ pass.
//! $2105               Mode selects next fetch slot and next output compositor.
//!                     Size at next map/character fetch. BG3 boost at output.
//! $2106               Size/enables govern subsequent mosaic work (§5).
//! $2107–0A            First map/offset slot of the targeted BG after strobe.
//! $210B/0C            First character slot of targeted BG after strobe, even
//!                     when an earlier plane pair used the previous base.
//! $210D–14            Coarse H and effective V at next map/offset slot. Live
//!                     fine H at output and H subtile bit at large-tile fetch.
//!                     Mode 7 offsets latch when output starts for the line.
//! $2115–19            CPU VRAM port state at strobe, future VRAM fetches see
//!                     successful writes. Buffered/previous words survive.
//! $211A–20            Mode 7 screen repeat, flips, matrix and center enter the
//!                     next uncomposed affine lookup. Product reads use live A/B.
//! $2121/22            CPU CGRAM port state at strobe. Existing RGB survives;
//!                     a later palette lookup can see the newly committed word.
//! $2123–32            Windows, screen enables, direct color, math and fixed
//!                     color affect the next uncomposed output dot.
//! $2133               EXTBG and pseudo-hires at output. OBJ interlace at
//!                     compare/attribute work. Screen interlace affects BG
//!                     addressing/output and the raster decisions in §1.
//! ```
//!
//! The write table is single-source (Mesen2) \[1]. A write at H=100 leaves
//! x=0–78 composed on that line. An output-only register can first affect
//! x=79. For a fetch witness, in Mode 0 with fine scroll zero write BG1SC
//! at H=10 or H=11. Group 1's BG1 map is fetched at H=11, so x=8–15 use
//! the new map in the first case and the old map in the second. Group 2
//! sees the new map in both. The plane data and OBJ rows already fetched
//! survive a later base or memory change. Palette RGB is resolved at
//! composition. A prefetched index can therefore acquire a new RGB value.
//! Mesen2 groups output into spans and leaves some bus and force-blank
//! details dependent on which span is processed. U-1521, U-1523, U-1525
//! and U-1526 track cases where a finer silicon schedule is needed.
//!
//! ## 3. Memory ports and shared latches
//!
//! VRAM is available to the CPU in force blank or `VBlank`. On the baseline,
//! rendering, including `HBlank` and V=0 with force blank off, blocks writes.
//! The selected byte still advances the 15-bit word address. VMAIN.1:0
//! select 1, 32, 128, 128 words. VMAIN.7 chooses the low or high port as
//! the trigger. VMAIN.3:2 select identity or rotate the low 8, 9 or 10
//! address bits left by three (within that width). Each VMADD byte write
//! tries to preload the read buffer. A data read returns the old buffered
//! byte. On the selected port it refills from the current address before
//! increment, so the first selected read after preload repeats that
//! address in the buffer. A blocked refill produces zero. A buffered
//! byte from an earlier valid refill can still be returned (consensus
//! \[1]\[2]\[3], MAME differs at boundary clocks and U-1522 records the
//! unresolved silicon access \[4]\[5]).
//!
//! CGRAM uses a shared byte phase for $2122 and $213B. CGADD selects the
//! CPU word and low phase. A low write holds the byte, and a high write
//! commits the held byte plus bits 6:0 and advances the CPU index modulo
//! 256. Each read samples the effective word anew, advances on the high
//! access and takes the high read's bit 7 from PPU2 open bus. At V=0,
//! `VBlank`, force blank, t<88 or t>=1096, the effective index is the CPU
//! index. Otherwise the internal palette address supplies it. The redirected
//! access leaves the CPU phase and increment rules in effect (consensus
//! \[1]\[2]). Mesen2 updates this address during ordinary indexed BG color
//! lookups, including candidates that lose priority, and sets it to zero
//! upon backdrop lookup. Its OBJ and Mode 7 palette reads use separate
//! paths that leave that address unchanged. ares drives the latch from the
//! selected color lookup, including OBJ/Mode 7. Follow Mesen2 for simple
//! single-layer and backdrop witnesses. The precise address under mixed
//! layers or between hires samples is unknown (U-1523 \[1]\[2]\[4]).
//!
//! OAMADD reloads the CPU byte pointer from the programmed word address
//! times two. The pointer advances modulo 1024 on each read or write. In
//! blanking with access granted, $000–1FF is the 512-byte low table and
//! any pointer with bit 9 set mirrors the 32-byte high table. A low-table
//! even write holds a byte and an odd write commits the pair. High-table
//! writes set one byte at a time and even destinations also set the latch.
//! With force blank off before `VBlank`, Mesen2 reads byte 0 of the entry
//! indicated by the evaluation cursor up to H=255, then the fetch cursor.
//! A write to the same effective entry redirects into the packed high
//! table at `$200 + floor(entry/4)`. CPU pointer increment still applies.
//! ares and bsnes v115 can redirect low-table accesses within the selected
//! object's low-table bytes, and MAME writes to a fixed high-table byte.
//! Follow Mesen2 for visible contention (single-source (Mesen2)
//! \[1]\[2]\[3]\[4], U-1524).
//!
//! $210D–14 share a previous scroll byte and H writes share a separate
//! previous H byte. On a V write, take bits 7:0 from the previous scroll
//! byte and bits 9:8 from the incoming byte's low two bits. On an H write,
//! take bits 7:3 from the previous scroll byte, bits 2:0 from the previous
//! H byte, and bits 9:8 from the incoming byte. Update the shared scroll
//! byte on either write and update the H byte on H writes. $210D, $210E
//! and $211B–20 share a separate Mode 7 byte. Each write forms the low/high
//! pair from that previous byte and the new byte, then stores the new
//! byte in the latch. Display uses 13 bits for offsets and centers, 16 for
//! A–D. Interleaving writes changes the effective low byte (consensus
//! \[1]\[2]\[3]).
//!
//! ## 4. OBJ evaluation and row fetch
//!
//! Each entry has low-table bytes X low, Y, tile number, attributes, and
//! high-table bits X high and size. X is signed nine-bit and Y wraps at
//! 256. Attributes hold second-table select at bit 0, palette at 3:1,
//! BG-relative priority at 5:4 and H/V flip at 6/7. OBSEL selects these
//! small/large pairs in order (dimensions are width by height).
//!
//! ```text
//! 0  8x8 / 16x16      1  8x8 / 32x32      2  8x8 / 64x64
//! 3  16x16 / 32x32    4  16x16 / 64x64    5  32x32 / 64x64
//! 6  16x32 / 32x64    7  16x32 / 32x32
//! ```
//!
//! The VRAM word base is OBSEL.2:0 times $2000, plus an optional
//! (OBSEL.4:3+1) times $1000. Tile rows and columns add offsets within
//! their separate four-bit coordinates. A 4bpp tile spans 16 words.
//! Rectangular V flip reverses rows within each square half. OBJ interlace
//! halves the evaluation height and selects the row with twice the Y
//! displacement plus field parity before vertical flip in Mesen2
//! (base layout consensus \[1]\[2]\[3], interlace ordering single-source
//! (Mesen2) \[1], with ares and MAME applying parity after flip \[2]\[4]).
//!
//! Start at entry zero unless rotation is enabled, then begin at
//! `floor(CPU byte pointer/4) mod 128` and wrap. Evaluate the current
//! counter line for the next visible row. Read position and size first,
//! then compare against the wrapped vertical interval. Entirely offscreen
//! X entries are omitted, except X=-256 occupies capacity without drawing.
//! Keep the first 32 matching indices. Process those indices in reverse
//! for row fetch. Offscreen tiles consume no slots except the X=-256 case.
//! The first 34 tile rows can supply pixels, and the next attempted tile
//! sets time overflow. Earlier entries in rotated evaluation order win
//! overlapping nonzero OBJ pixels regardless of OBJ attribute priority.
//! The winning OBJ priority then competes against BGs (consensus for
//! limits and ordering \[1]\[2]\[3], timing single-source (Mesen2) \[1]).
//!
//! At H=270 start with the last retained object. Even setup slots sample
//! position and size again. Odd slots read tile and attributes, set the
//! priority/palette/flip and compute that tile row's address. The following
//! two slots read planes 0–1 and 2–3 while setup proceeds for the next
//! tile. With 35 or more contiguous eligible tiles, the 35th setup at
//! H=339 can set time overflow while the last permitted row completes.
//! OAM position seen by the compare can differ from position seen by the
//! fetch. A fetched row contains indices, palettes and priorities for
//! the next line, with CGRAM consulted during that line's output
//! (single-source (Mesen2) \[1]). The two overflow bits are sticky through
//! the rest of the field and clear at wrap. At `VBlank` entry Mesen2
//! reloads the CPU OAM pointer if force blank is clear. Any INIDISP
//! write on the first `VBlank` line also reloads if force blank was set
//! before that write. Fullsnes places automatic reload at about H=10
//! (single-source (Mesen2) for baseline reload edge \[1], U-1521 \[5]).
//!
//! ## 5. Tiled backgrounds, offsets and mosaic
//!
//! Each map is one to four 32×32 screens in row-major order. The map word
//! contains V/H flip at 15/14, priority at 13, palette at 12:10 and tile
//! number at 9:0. Coordinates wrap at the map size. A tiled BG uses 8×8
//! or 16×16 entries. Modes 5/6 use entries 16 samples wide with selectable
//! heights 8 or 16. For large entries, select the constituent 8×8 tile
//! with a horizontal increment of 1 and a vertical increment of 16,
//! including flip. Each 8×8 tile occupies 8 words per plane pair, with
//! bit 7 the leftmost unflipped sample. Zero is transparent. Mode 0 gives
//! each BG a separate 32-color block. In other indexed modes the entry
//! selects a palette of 4 or 16 colors for 2/4bpp. An indexed 8bpp layer
//! uses the pixel index across all 256 colors (consensus \[1]\[2]\[3]\[4]).
//!
//! The table gives each BG's bpp and priority order from highest to lowest.
//! `n+` and `n-` are BG n with the priority flag set and clear. `On`
//! is the chosen OBJ at attribute priority n. Backdrop follows all entries.
//!
//! ```text
//! Mode      BG1/2/3/4    Order (high to low)
//! 0         2/2/2/2      O3 1+ 2+ O2 1- 2- O1 3+ 4+ O0 3- 4-
//! 1         4/4/2/–      O3 1+ 2+ O2 1- 2- O1 3+ O0 3-
//! 1 boost   4/4/2/–      3+ O3 1+ 2+ O2 1- 2- O1 O0 3-
//! 2         4/4/–/–      O3 1+ O2 2+ O1 1- O0 2-
//! 3         8/4/–/–      O3 1+ O2 2+ O1 1- O0 2-
//! 4         8/2/–/–      O3 1+ O2 2+ O1 1- O0 2-
//! 5         4/2/–/–      O3 1+ O2 2+ O1 1- O0 2-
//! 6         4/–/–/–      O3 1+ O2 O1 O0 1-
//! 7         8/–/–/–      O3 O2 O1 1 O0
//! 7 EXTBG   8/7/–/–      O3 O2 2+ O1 1 O0 2-
//! ```
//!
//! Priorities are consensus \[1]\[2]\[3]\[4]. With direct color enabled,
//! BG1 in modes 3/4 constructs RGB555 from pixel bits `BBGGGRRR` and
//! palette bits `bgr`, giving `RRRr0 GGGg0 BBb00` by component from high
//! to low. Mode 7 BG1 uses that mapping with the palette bits set to zero.
//! Transparency is tested on the index before conversion (consensus
//! \[1]\[2]\[4]).
//!
//! Modes 2 and 6 fetch a horizontal and vertical offset word from BG3's
//! map. The vertical word is taken eight source rows below the horizontal
//! one. Mode 4 fetches one word, with bit 15 choosing horizontal (0) or
//! vertical (1). The leftmost fetch group uses normal scroll. Later
//! groups use the previously fetched offset, with bits 13 and 14
//! enabling replacement for BG1 and BG2 respectively. Only BG1 renders
//! in Mode 6. Horizontal replacement keeps the fine part and supplies
//! the coarse part. Vertical replacement supplies all ten bits. Mesen2
//! applies Mode 6's horizontal replacement in the doubled coordinate
//! before halving it for its map lookup (base sequence consensus
//! \[1]\[2]\[3], detailed Mode 6 addressing single-source (Mesen2) \[1]).
//!
//! Mosaic repeats the first index, palette and priority of a horizontal
//! block of 1–16 logical dots on enabled BGs and repeats the first source
//! row over the vertical block. Hires mosaics use the even sample for the
//! repeated index. Mesen2 aligns horizontal blocks to x=0, primes the
//! vertical counter at V=0 and restarts it when switching from all BG
//! mosaic enables clear to any enabled. Map and character stages consult
//! the effective vertical mosaic row separately. This permits register
//! changes to split a group with some words already fetched. With EXTBG,
//! Mesen2 uses each layer's enable for vertical mosaic, while ares uses
//! BG1's enable for both. The baseline uses the Mesen2 rule
//! (stable ordinary blocks consensus \[1]\[2]\[3], live changes and
//! EXTBG single-source (Mesen2) \[1], U-1525).
//!
//! ## 6. Mode 7
//!
//! H/V scroll and center are signed 13-bit. Matrix A–D are signed 16-bit
//! with eight fractional bits. Form each scroll-minus-center difference
//! using the full signed operands. Keep its low ten bits and use difference
//! bit 13 as the sign, filling bits above bit 9 with ones when set. With
//! clipped differences dx and dy, vertical raster coordinate y, and
//! horizontal coordinate x, the fixed-point X origin is the sum of
//! A×dx, B×dy and B×y with each product individually rounded down to
//! a multiple of 64, plus center X×256. Y uses C and D and center Y.
//! Add A×x and C×x at full precision, then floor each result divided by
//! 256. Apply flips as x→255-x and y→255-y for a full line. A display cut
//! cannot change that physical coordinate. Mesen2 uses the current span
//! end as its H-flip origin when doing a partial update, unlike ares and
//! bsnes v115. Use the full-line result for partition-invariant output,
//! with mid-line H-flip and mosaic interactions tracked in U-1526
//! (arithmetic consensus \[1]\[2]\[3]\[4], live scroll latch
//! single-source (Mesen2) \[1]).
//!
//! The Mode 7 map is 128×128 entries in the low bytes of VRAM words.
//! The high bytes hold 8×8 indexed tiles, 64 words per tile. The resulting
//! coordinates in 0–1023 choose the map entry and the in-tile pixel.
//! M7SEL.7 clear wraps coordinates to ten bits. With bit 7 set,
//! out-of-range pixels are transparent when bit 6 is clear or use tile
//! zero and the original in-tile coordinates when bit 6 is set.
//! EXTBG supplies a second interpretation of the same sample: BG1 has
//! all eight index bits, BG2 uses bit 7 for priority and 6:0 for the
//! color index. BG2 has its own enable, window and color-math inputs.
//! $2134–36 expose signed A times signed high byte of B in low-to-high
//! order in the reference, with no scheduled multiply delay (consensus
//! for map/EXTBG and product \[1]\[2]\[3]). U-1526 tracks multiplication
//! while Mode 7 is actively drawing \[6].
//!
//! ## 7. Windows, color math and sample output
//!
//! Windows compare logical x against inclusive left/right limits. An
//! inverted window negates its inside test. A disabled window contributes
//! no comparison. With both enabled, select OR, AND, XOR or XNOR by
//! the two-bit logic code in that order. Each screen's layer mask chooses
//! whether the layer is suppressed at matching x. Resolve main and sub
//! independently. Main backdrop uses CGRAM zero, and an empty sub screen
//! falls back to fixed color for math when sub screen is selected as
//! the operand (consensus \[1]\[2]\[3]\[4]).
//!
//! Color-window modes independently blacken the primary operand and
//! prevent the operation in these regions: nowhere, outside, inside,
//! everywhere. Eligibility comes from the winning main layer. OBJ
//! palettes 0–3 are exempt from math. $2132 can update any combination
//! of the three fixed-color components with one write. Apply add or
//! ordered subtraction per channel, with lower saturation at zero and
//! upper saturation at 31. For half addition divide the unbounded sum
//! by two before upper saturation. For half subtraction divide the
//! nonnegative difference by two, discarding the remainder. Requested
//! half is suppressed on the fallback from sub to fixed color and on
//! color-window blacking under region modes 1 and 2. Mesen2 preserves
//! half in unconditional black mode 3 when the other conditions allow
//! it, while ares suppresses half when the primary input is blacked
//! (ordinary arithmetic consensus \[1]\[2]\[3]\[4], mode 3
//! single-source (Mesen2) \[1], U-1527).
//!
//! Apply brightness after mixing. For digital output Mesen2 scales
//! each 5-bit channel by `floor(channel × brightness/15)`. Force blank
//! selects black, gates fetch activity and grants access to memory ports
//! independently of brightness. A mid-line blank/unblank changes the
//! output and leaves the earlier fetch history in place. The first
//! unblanked pixels can therefore depend on incomplete fetches. Phase
//! and 1CHIP recovery measurements are pending (single-source (Mesen2)
//! \[1], U-1521 and U-1525, observed board differences in \[8]\[9]).
//!
//! In low-resolution output, emit 256 main samples. Modes 5/6 supply
//! genuinely distinct BG samples to the even (sub) and odd (main) halves
//! of each dot. Pseudo-hires also emits sub, then main, but uses ordinary
//! BG addressing. OBJ and window positions stay in logical dots. For
//! hires math, the main sample uses the current sub sample as its
//! eligible operand. The sub sample uses the previous main sample as
//! the paired operand, seeded with zero in the baseline. Retain the
//! unmixed colors and the eligibility state needed across a cut. Mesen2
//! uses the previous main position's eligibility and subscreen coverage
//! with the current position's color window. ares retains a separate
//! pipeline stage for the sub sample and seeds it with the backdrop
//! and math disabled (sample order consensus \[1]\[2]\[3], first
//! sample and write edges single-source (Mesen2) \[1], U-1527).
//!
//! A 512-sample presentation row represents ordinary dots by duplicating
//! each main sample and hires dots by preserving both. If a field
//! contains both widths, this expansion applies to earlier rows and to
//! the low-resolution portion of the current row. SETINI screen
//! interlace places output on the row selected by field parity. Modes
//! 5/6 also address BGs at 2×V plus parity. In Mesen2 a 512-wide
//! presentation can double progressive rows and keep the previous
//! parity when weaving an interlaced field. Cropping and host layout
//! are presentation choices. Field parity, the visible raster and
//! emitted sample order are machine outputs (geometry consensus
//! \[1]\[2]\[3], Mesen2 packing single-source \[1]).
//!
//! ## 8. Counters, status and open bus
//!
//! $2137 latches H and V when $4201.7 is high and returns CPU open bus.
//! A falling $4201.7 latches them without $2137. The external latch
//! input (for example Super Scope) can independently schedule a
//! beam-position deadline. When due it records both coordinates and
//! sets the latched flag. §2's timing reaches that edge without requiring
//! a subsequent read. Use the captured coordinates for $213C/$213D.
//! Their independent phases alternate low byte and bit 8 in bit 0.
//! During the high read, bits 7:1 come from PPU2 open bus. $213F resets
//! both phases to low. Capturing H/V leaves their read phases alone
//! (consensus \[1]\[2]\[3]\[5], hardware external phase U-1528).
//!
//! STAT77 reports time/range in bits 7/6, zero at bit 5, PPU1 open bus
//! at bit 4 and the board's S-PPU1 revision at bits 3:0. STAT78 reports
//! field at 7, latch flag at 6, PPU2 open bus at 5, PAL at 4 and the
//! S-PPU2 revision at 3:0. Mesen2 returns the old flag and clears it
//! after the read if $4201.7 is high. ares and bsnes v115 force bit 6
//! high while $4201.7 is low. Use Mesen2's return and clear rules
//! for the baseline (status fields consensus \[1]\[2]\[3], low-pin
//! visibility single-source (Mesen2) \[1], U-1528).
//!
//! The two PPU read latches are independent from each other and the
//! board's CPU open bus. PPU1 updates on $2134–36, $2138–3A and $213E.
//! PPU2 updates on $213B–3D and $213F. A partial read incorporates the
//! prior undriven bits, then the returned byte becomes the new latch.
//! Reads of $21x4–6 and $21x8–A for x=0,1,2 return PPU1 open bus.
//! Other write-only reads return CPU open bus in the baseline. Writes
//! leave these PPU read latches alone (consensus \[1]\[2]\[3]\[6]).
//!
//! ## 9. Board evidence
//!
//! | Evidence | Observable | Confidence |
//! | --- | --- | --- |
//! | Discrete baseline (5C77-01/5C78-03) | Revision nibble pair 1/3 and separate PPU read buses. | consensus \[1]\[2]\[4] |
//! | Earlier discrete S-PPU2 | Revision 2 nibble is reported, alongside revision 3. ares also permits 1. Its setting alone does not establish a board or additional behavior. | single-source (`SNESdev`) for board survey \[8], emulator comparison \[2]\[4] |
//! | Japanese NTSC 1CHIP-02 (S-CPUN) | Reports the same PPU revision pair 1/3 as the discrete baseline. The pair cannot identify S-CPUN. | hw-measured \[8] |
//! | Captured 1CHIP versus discrete video | Faster dark-to-bright transitions on the captured 1CHIP and higher analog RGB level reported for stock 1CHIP. This characterizes the video path. | hw-measured \[9] |
//!
//! D4 requires named board profiles. The evidence above supplies a
//! discrete 1/3 baseline and a limited description of observed 1CHIP
//! differences. Exact revision-dependent blank release, brightness
//! artifacts and a 5C78 die-to-board map remain open (U-1529 \[8]\[9]\[10]).
//!
//! ## 10. Catch-up and retained state
//!
//! From epic #651 and ADR-0013 \[10], Play and Exact use the same
//! advance operation. At a cut, commit all earlier deadlines in
//! timestamp order, then retain the phase at the cut, including any
//! unfinished transaction. Advance even when no samples are requested
//! and when no CPU access occurs. Skipping the host presentation is
//! independent of guest fetches and sprite flags. A debugger snapshot
//! at an unrelated time cannot resample inputs or consume a CPU port.
//! Keep enough state to resume these dependencies.
//!
//! - Raster master phase, H/V and field, active blanking limits, sampled
//!   overscan/interlace state and pending external latch requests.
//! - Registers, read buses, shared scroll/Mode 7 byte latches, H/V read
//!   phases, latched counters, each memory pointer and its effective
//!   address state, staged write bytes and the VRAM read word.
//! - BG group/slot and fetched map words, effective vertical scroll,
//!   offset words and partial plane pairs. Keep the output cursor,
//!   mosaic row/block origin and repeated index/priority, and Mode 7
//!   scroll latch and any due affine work.
//! - OBJ visit and compare phase with sampled position/size, selected
//!   indices, rotated order, range/time counters and flags, pending
//!   attributes, partial planes and both lines of OBJ data.
//! - Any sample pair in flight, its palette and math dependencies,
//!   previous raw main sample and eligibility, and the emitted prefix
//!   when needed to continue or replay a partially delivered raster.
//!
//! Event partitions must preserve the same guest state and ordered
//! raster/port effects as an uninterrupted advance. Retain consumed
//! inputs or their sufficient derived values until the final use.
//! Source-side serialization is comparison evidence \[1]\[2]. This
//! list is an architecture requirement \[10] and does not assign a
//! savestate wire format.
//!
//! # Known unknowns
//!
//! - [U-1520] — Exceptional scanline counters and field-control sampling.
//! - [U-1521] — Bus, blanking and fetch subphases, including overflow and OAM reload.
//! - [U-1522] — VRAM denial data and boundary grants.
//! - [U-1523] — Internal CGRAM address with competing layers and half-dots.
//! - [U-1524] — OAM redirection and irregular OBJ selection cases.
//! - [U-1525] — Post-blank fetch recovery and live mosaic phase.
//! - [U-1526] — Mode 7 mid-line sampling, flips and multiply conflicts.
//! - [U-1527] — Hires half-dot math and clipped halving.
//! - [U-1528] — Physical H/V latch phase and flag visibility.
//! - [U-1529] — Revision deltas and SETINI external-sync pin behavior.
//!
//! # References
//!
//! 1. Mesen2 authors, [Mesen2 at 20ba206cef5ba207c21203176d02cb9f43dda9fb][mesen].
//!    Paths under `Core/SNES/`: `SnesPpu.cpp:95–106,145–410,412–527,554–576`
//!    (counters, BG fetch, line and field), `:611–795,877–936` and
//!    `SnesPpuTypes.h:38–50` (OBJ and raster sequencing),
//!    `SnesPpu.cpp:797–876,938–1100,1142–1270,1285–1512,1627–1892`
//!    (rendering, palette, composition, ports and status),
//!    `:1894–2275,2278–2442,2541–2601` (writes, retained state, mode selection).
//!    `SnesMemoryManager.cpp:206–263` and `InternalRegisters.cpp:255–266,329–339`
//!    describe board timing and latches. `Core/Shared/SettingTypes.h:572–601`
//!    defines SNES settings.
//! 2. ares authors, [ares at f14ca4059b788e1f8e57ccafa98d70b0bdfcb558][ares],
//!    accuracy PPU. Paths under `ares/sfc/ppu/`:
//!    `counter/inline.hpp:19–76`, `main.cpp:1–95,106–183,212–221`,
//!    `background.cpp:1–212`, `object.cpp:1–161`, `mode7.cpp:1–65`,
//!    `mosaic.cpp:1–26`, `window.cpp:1–48`, `dac.cpp:1–175`,
//!    `io.cpp:1–185,187–639,640–738`, `ppu.cpp:25–58,94–106` and
//!    `serialization.cpp:1–258`.
//! 3. Near and contributors, [bsnes v115 at 8e80d2f8a43e34a82931e25143b279e5fbcfaedc][bsnes],
//!    accuracy PPU. Paths under `bsnes/sfc/ppu/`:
//!    `main.cpp:1–195`, `object.cpp:1–164`, `io.cpp:1–198,653–755`,
//!    `mode7.cpp:1–68`, `screen.cpp:1–177`.
//! 4. MAME contributors, [MAME 0.283 at 494babc31137219742579374753848207c35339d][mame].
//!    The local [MAME-for-ai checkout][mame-for-ai] is the wrapper and
//!    does not vendor the PPU. Compared upstream
//!    `src/devices/video/snes_ppu.cpp:369–385,476–536,597–983,1023–1169`,
//!    `:1251–1409,1457–1714,1875–2018` and
//!    `src/mame/nintendo/snes_m.cpp:31–60,93–180`.
//! 5. Martin Korth, [Fullsnes][fullsnes], “SNES Timing H/V Counters”,
//!    “SNES Timing H/V Events” and “SNES Timing PPU Memory Accesses”.
//!    The H-latch count survey records extended dots and H=340. The
//!    timing narrative's separate four-five-clock-dot description is
//!    insufficient to place PAL long-line subphases.
//! 6. `SNESdev`, [Timing][timing], [PPU registers][registers],
//!    [PPU memory accesses][memory] and [Open bus][open-bus]. Anomie,
//!    [SNES timing notes][anomie] (latch/blank edges).
//! 7. `SNESdev` [PPU registers, CGWSEL][registers] reports a historical
//!    black-box Snes9x 1.43 difference: enabling either main-clip bit
//!    suppresses color math for the line. Mesen2 applies the window
//!    per pixel (§7). This is a published behavior comparison. No
//!    Snes9x source was used and no current black-box run was performed.
//! 8. `SNESdev`, [Version differences][versions] and the
//!    [Japanese 1CHIP hardware readback][japanese-1chip] in “US and JP
//!    SNES differences”.
//! 9. ikari, [1CHIP picture-quality comparison][picture], and `RetroRGB`,
//!    [SNS-CPU-1CHIP brightness and signal observations][brightness].
//! 10. Tower of Power, [epic #651][epic], [spec issue #808][issue],
//!     [ADR-0013][adr], the [clean-room policy][clean-room] and the
//!     [Mesen2 oracle qualification][oracle] (Q2 bus/HDMA and Q3
//!     256/512-sample and interlaced frame captures).
//!
//! Source comparisons are static inspections. Reference fixture runs
//! should pin the listed builds, the console region and board metadata
//! per capture, initialize guest state deterministically, use zero RAM
//! where configurable, connect standard pads, and start without save data.
//! For Mesen2 use no randomized power-on, zero extra scanlines, no layer
//! suppression and frame skipping disabled. Across references use stock
//! speed with cheats, run-ahead, HD Mode 7, and presentation enhancement
//! options disabled. Record those settings and precise bus timestamps
//! with any capture. No oracle binaries or vendor sources were used.
//!
//! Clean-room provenance: Stage 1 author `gpt-6.2-sol` may also implement
//! #880 or #882. Stage 2 implements from this header and project-authored
//! fixtures under \[10].
//!
//! [mesen]: https://github.com/SourMesen/Mesen2/tree/20ba206cef5ba207c21203176d02cb9f43dda9fb/Core/SNES
//! [ares]: https://github.com/ares-emulator/ares/tree/f14ca4059b788e1f8e57ccafa98d70b0bdfcb558/ares/sfc/ppu
//! [bsnes]: https://github.com/bsnes-emu/bsnes/tree/8e80d2f8a43e34a82931e25143b279e5fbcfaedc/bsnes/sfc/ppu
//! [mame]: https://github.com/mamedev/mame/blob/494babc31137219742579374753848207c35339d/src/devices/video/snes_ppu.cpp
//! [mame-for-ai]: https://github.com/paulomanrique/mame-for-ai/tree/38d342ae00aeed50494d00697b8ca14d56c7bdc1
//! [fullsnes]: https://patrickjohnston.org/ASM/ROM%20data/snestek.htm
//! [timing]: https://snes.nesdev.org/wiki/Timing
//! [registers]: https://snes.nesdev.org/wiki/PPU_registers
//! [memory]: https://snes.nesdev.org/wiki/Reading_and_writing_PPU_memory
//! [open-bus]: https://snes.nesdev.org/wiki/Open_bus
//! [anomie]: https://github.com/gilligan/snesdev/blob/master/docs/timing.txt
//! [versions]: https://snes.nesdev.org/wiki/Version_differences
//! [japanese-1chip]: https://forums.nesdev.org/viewtopic.php?t=19441
//! [picture]: https://sd2snes.de/blog/archives/75
//! [brightness]: https://retrorgb.com/snes1chip.html
//! [epic]: https://github.com/Tower-of-Power/topemu/issues/651
//! [issue]: https://github.com/Tower-of-Power/topemu/issues/808
//! [adr]: https://github.com/Tower-of-Power/topemu/blob/main/docs/adr/0013-debugger-stop-and-replay.md
//! [oracle]: https://github.com/Tower-of-Power/topemu/blob/main/docs/tools/SNES-MESEN-ORACLE.md
//! [clean-room]: https://github.com/Tower-of-Power/topemu/blob/main/docs/process/CLEAN-ROOM.md
//!
//! [U-1520]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-1520-sppu-raster-counter.md
//! [U-1521]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-1521-sppu-pipeline-edges.md
//! [U-1522]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-1522-sppu-vram-grants.md
//! [U-1523]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-1523-sppu-cgram-bus.md
//! [U-1524]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-1524-sppu-oam-bus.md
//! [U-1525]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-1525-sppu-mosaic-blank.md
//! [U-1526]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-1526-sppu-mode7-live.md
//! [U-1527]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-1527-sppu-hires-math.md
//! [U-1528]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-1528-sppu-counter-latch.md
//! [U-1529]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-1529-sppu-board-revisions.md
//!
//! # Fixture list
//!
//! These are project-authored fixtures for the implementation cuts.
//! Compare ordered bus effects and native output samples on Play and Exact,
//! then repeat with debugger cuts. Expectations marked Mesen2 describe
//! emulator evidence. Hardware edge confirmation belongs to the unknowns.
//!
//! 1. **Mid-line map and character writes** (Mesen2 \[1], §2).
//!    Use Mode 0 BG1 with zero fine scroll and solid distinguishable
//!    tiles. Move its map write from H=10 to H=11. x=8–15 switch from
//!    the new tile/palette to the old one, and x=16–23 use the new map
//!    in both cases. In Mode 1 change the BG1 character base at H=14.
//!    Group 1 uses the old planes 0–1 and the new planes 2–3. With old
//!    plane 0 all ones and new plane 2 all ones, its index is 5.
//! 2. **Stop during OBJ evaluation** (Mesen2 \[1], §4).
//!    Put 33 8×8 objects in range, with a transparent first object
//!    and distinct overlap colors in the following entries. Cut
//!    after H=64 and before H=65 with candidate 33 sampled. STAT77.6
//!    is clear at the cut and becomes set at H=65. The following
//!    line uses the first 32 indices in rotated order, and restore
//!    reproduces the chosen visible OBJ and flag transition. In a
//!    second scene use five visible 64-wide objects (40 tiles). Only
//!    34 tiles contribute and STAT77.7 sets on the extra attempt,
//!    even when the CPU never touches a PPU port during fetch.
//! 3. **Palette write across restore** (Mesen2 \[1], §3).
//!    Use backdrop only. Set CGADD to $37 on a visible line, stage
//!    the low byte of blue at H=99, cut before the high write at
//!    H=100, then finish the pair. Output x≤78 keeps its original
//!    backdrop and x≥79 is blue. Both resumed and continuous runs
//!    commit index zero and advance the CPU index from $37 to $38.
//!    Palette $37 retains its sentinel.
//! 4. **Contended VRAM/CGRAM/OAM** (Mesen2 \[1], §3).
//!    An active-display $2118 write at H=40 with VMAIN=$00 increments
//!    VMADD from $0040 to $0041 and changes no VRAM word. A blanked
//!    readback verifies both sentinels. With backdrop only, an active
//!    CGDATA pair targeting $37 changes CGRAM zero. Evaluate without
//!    rotation and strobe $2104 at H=40, after entry 20's position read.
//!    Verify the byte at OAM $205 changes and the addressed CPU entry
//!    retains its sentinel. A $2138 read at this phase returns the
//!    byte at $050. Repeat the ports in force blank to verify the
//!    programmed addresses and pair latches.
//! 5. **HDMA brightness witness** (Mesen2 \[1], §2).
//!    Use CGRAM zero=$7FFF, initial brightness 15, and one HDMA
//!    transfer setting INIDISP=$05 after visible line N. The line N
//!    prefix and suffix are full white. Line N+1 starts with channel
//!    values 10 on all three channels. Record the PPU write's actual
//!    bus timestamp after the t=1104 initiation point. Both policies
//!    must produce the same transition and ordered effects.
//! 6. **Mode 7 edge precision** (consensus \[1]\[2]\[3], §6).
//!    On V=1, with center and vertical offset zero, set A=85, B=1,
//!    C=D=0 and H offset=1024. The clipped dx is zero. At x=3 source
//!    X is zero because 1×y truncates to zero separately, and x=4
//!    takes source X=1. Distinct indices at those source coordinates
//!    witness the boundary. With A=256, B=0 and H offset=-1, x=0
//!    samples source -1 and x=1 samples source zero. Test the wrapped
//!    map, transparent outside, and tile-zero fill with distinct edge
//!    indices. For source byte $81, EXTBG BG2 resolves palette index
//!    $01 and its high priority while BG1 uses $81.
//! 7. **Mixed 256/512-sample raster** (consensus \[1]\[2]\[3], §7).
//!    Use an ordinary line of solid green, a Mode 5 line with indexed
//!    red at even texels and blue at odd texels, and a pseudo-hires
//!    line with solid red on sub and blue on main. Mask and math
//!    disabled. A 512-wide output row has green/green pairs in the
//!    first line, red/blue pairs selected by pattern in Mode 5, and
//!    red/blue pairs from separate low-resolution layers in pseudo-hires.
//!    Switch pseudo-hires on at H=100 on an additional line. The first
//!    79 dots expand from 256-sample output by duplication, followed
//!    by alternating sub/main pairs. In interlace record distinct
//!    colors per parity and verify that restoring one field preserves
//!    ownership of the other field's rows.
//! 8. **Counter and status cut** (baseline \[1], hardware exceptions §1).
//!    Latch near H=323, H=327 and the line wrap on both regions. Verify
//!    widths and field periods from §1, including missing NTSC stretches
//!    on the short line and the extra H count on the PAL long line.
//!    Read H low, latch again and verify the next H read is still high.
//!    Read STAT78 and verify both counter ports restart at low. Cut
//!    before a programmed external latch with no PPU read at the edge.
//!    Uninterrupted and resumed runs report the same latched pair.
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

#[cfg(test)]
extern crate alloc;

mod color;
mod memory;
mod ppu;
mod raster;
mod render;
mod view;

#[cfg(test)]
mod tests;

pub use color::{
    PRESENTATION_LUT_VERSION, PRESENTATION_RGB8_LUT_V1, PixelAspectRatio,
    SNES_HIRES_PIXEL_ASPECT_RATIO, SNES_MAX_INTERLACED_HEIGHT, SNES_MAX_PROGRESSIVE_HEIGHT,
    SNES_PIXEL_ASPECT_RATIO, SNES_PPU_SOURCE_ID, SNES_PRESENT_WIDTH, SOURCE_BLANK_BIT,
    brightness_scale_channel, canonical_pixel_code, direct_color_bgr555, expand_span_to_row_512,
    force_blank_pixel_code, pixel_bgr555, pixel_brightness, pixel_is_blank, pixel_to_rgb8,
    scale_bgr555,
};
pub use memory::{CGRAM_LEN, OAM_LEN, PpuRam, VRAM_LEN};
pub use ppu::{
    BgTileSlot, ExternalLatch, MosaicBgSample, ObjEvalSample, ObjFetchJob, ObjPixel, ObjSetupPos,
    PixelSink, Ppu, PpuCore, StagedHalfPixel, StagedPixel, TimedWrite,
};
pub use raster::{PpuProfile, Raster};
pub use view::PpuPortLatches;
pub use view::{
    BgLayerView, BgTileFormat, EvaluatedSpritesView, LayerMask, Mode7View, PpuStateView,
    SpriteEntryView, TileBpp, TilemapEntry, TilemapGeometry, WindowLogic, WindowTargetView,
    WindowView, bg_pixel_bgr555, bg_tile_format, decode_mode7_tile, decode_tile_2bpp,
    decode_tile_4bpp, decode_tile_8bpp, decode_tile_entry_pixel, decode_tile_pixel, palette_bgr555,
    palette_rgb8, palette_scaled_5bit, render_presentation_line_rgb8,
};
