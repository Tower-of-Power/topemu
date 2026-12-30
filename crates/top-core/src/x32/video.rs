// SPDX-License-Identifier: MPL-2.0
//! MARS VDP: registers, framebuffers, scanout decode, raster timing and
//! page switching.
//!
//! The pixel switch (which source wins), the 4g recording contract and the
//! host layer tap are in `video::scanout` and
//! `crates/top-session/src/x32_video.rs`. System-level citations are numbered
//! in the composition header (`crates/top-core/src/x32/mod.rs`); mux claims
//! C1–C13 are the numbered references at the end of this header.
//!
//! #### VDP, framebuffer and composition
//!
//! MD / SH-2 addresses below are absolute. FM gates the VDP registers, both
//! framebuffer aliases and CRAM. When the other side owns the interface,
//! \[1]'s mapping rules specify undefined reads and ignored writes. \[1] states that an FM
//! write changes access authorization immediately. The cartridge profile
//! applies the hand-over at the next contract B boundary
//! (rule B/3, in the `input` module header). Before SH-2 software
//! returns ownership to the MD, drain outstanding framebuffer writes via
//! a read of framebuffer, VDP registers or CRAM, or a VDP register/CRAM
//! write. \[3] warns that switching before the write queue drains can
//! disrupt the pending transaction and lock both sides. (\[1] pp. 16, 18,
//! 21, 28, \[3] §3, `official`; see FM divergence for \[1]'s software
//! coordination wording.)
//!
//! | MD | SH-2 cache-through | Register, access and defined fields | Evidence |
//! |---|---|---|---|
//! | $A15180 | $20004100 | Bitmap mode B/W. 15 region read-only (0 PAL, 1 NTSC), 7 PRI, 6 240-line select (PAL only), 1:0 mode (0 blank, 1 packed, 2 direct, 3 RLE). PRI, height select and mode initialize to 0. Change height during `VBlank` per the documented PAL setup constraint. \[1] warns of abnormal behavior if 240 is set on NTSC. | \[1] pp. 36, 40, 56 `official` |
//! | $A15182 | $20004102 | Shift B/W, bit 0 SFT, one dot left when enabled. Rendering uses the line-latched setting. | \[1] pp. 38, 41, 51 and \[7] #14 `official` |
//! | $A15184 | $20004104 | Autofill length B/W, bits 7:0. See length convention below. | \[1] pp. 38, 53 and \[2] p. 36 `official` |
//! | $A15186 | $20004106 | Autofill start W, read/write 16-bit word address (framebuffer byte address bits 16:1). Page-local low-byte increment. | \[1] pp. 38, 53 `official` |
//! | $A15188 | $20004108 | Autofill data W, read/write word, write starts the operation. | \[1] pp. 38, 53 `official` |
//! | $A1518A | $2000410A | Frame control B/W. Read 15 VBLK, 14 HBLK, 13 PEN (1 palette permitted), 1 FEN (1 framebuffer busy), 0 FS (active display page). Write FS to request page; effect described below. \[1] marks FEN/FS together as R/W but defines no software FEN command. | \[1] pp. 37, 42–43, 53, 56 `official`; software FEN write U-0050 `unknown` |
//! | $A15200–$A153FF | $20004200–$200043FF | Shared palette W. Entry i uses base + 2i. Format bit 15 through, 14:10 blue, 9:5 green, 4:0 red. CRAM persists across page swaps. | \[1] pp. 41–44 `official` |
//!
//! DRAM0 and DRAM1 each hold 65,536 16-bit words. FS=0 initially displays
//! DRAM0 and maps DRAM1 for drawing. CPU access always addresses the draw
//! page. When a swap commits, both roles change together. A request during
//! active display waits until `VBlank`. A write in `VBlank` or while the 32X is
//! blank is permitted to switch without waiting for the next frame. Read FS
//! as the active page even when another is requested. Writing the same FS
//! again requests that page again. It does not toggle. Exact commit timing
//! inside blank and queued-beat behavior across swaps remain open.
//! (\[1] pp. 37, 41–43, `official`; exact commit U-0055
//! `unknown`.)
//!
//! A normal word write replaces both bytes including zeros. A normal byte
//! write of zero is suppressed. For an overwrite word write, test the
//! two lanes independently and preserve the old value wherever the new
//! byte is zero. Overwrite byte writes also suppress zero. The two windows
//! read the same draw-page contents in \[10] and \[9] (\[10] bus-external.cpp:10–13,
//! bus-internal.cpp:24–28; \[9] api.rs:365–376 and vdp.rs:564–621,
//! `consensus` for mirrored reads; \[1] pp. 41, 45, `official` for writes).
//!
//! **Scanout.** The first 256 words in each page are the line table. For a
//! visible row y, take the unsigned 16-bit word at index y in the display page
//! as the start word address in that page. A 32X nonblank line emits 320
//! pixels. At 224 or 240 active rows, line entries beyond the active height
//! are unused. A 320-word direct-color line consumes enough RAM that only
//! 204 independent rows fit alongside the table. Software can reuse row
//! pointers. A row crossing word $FFFF continues at word $0000 of the same
//! page (see "Page end" below). A also decodes framebuffer mirrors across the broader CS2 range, including the alias at $24040000 discussed in the [32XDK video notes](https://github.com/viciious/32XDK/wiki/Video). The full physical extent and ownership behavior of those aliases are U-0201. (\[1] pp. 40,
//! 46–52, `official`; \[10] vdp.cpp:40–66 and \[9] vdp.rs:410–497
//! `consensus` for the pointer; \[10] bus-internal.cpp:24–28,43–61 `single-source` for full CS2 alias extent.)
//!
//! | Mode | Interpret scan data | Evidence |
//! |---|---|---|
//! | Blank | Suppress 32X output and preserve MD video. | \[1] pp. 36, 40, 48 `official` |
//! | Packed | Two 8-bit CRAM indices per word, high byte first. With SFT=1 start at the low byte of the first word and take the next 320 pixels. SFT is ineffective when the line table entry's low byte is $FF. | \[1] pp. 50–51, \[7] #14 `official`; \[9] vdp.rs:499–503 also reports hardware verification |
//! | Direct | One BGR555-plus-through word per pixel. CRAM is bypassed. SFT effects outside packed mode are disputed below. | \[1] pp. 44, 49, 51 `official` |
//! | RLE | Each word is high-byte run field and low-byte CRAM index. Emit run field + 1 pixels, including a one-pixel run for zero, and clip the last run at x=320. | \[1] Fig. 3.13 (PDF 52), including the high-byte length-minus-one label, `official` |
//!
//! **Page end.** The scan address is a 16-bit word counter inside the displayed
//! page: after word $FFFF comes word $0000 of that page, never the other page.
//! This holds in packed, direct and RLE modes, and every active row yields 320
//! pixels. The counter uses all 16 pointer bits, so the wrapped part of a row
//! shows the line table. Write P for the pointer, S for the effective shift
//! (0 or 1) and x for the output pixel.
//!
//! | Mode | Word read | Crosses the page end when |
//! |---|---|---|
//! | Packed | (P + floor((x + S) / 2)) mod $10000, high byte for even x + S | P > $FF60, or P ≥ $FF60 with S = 1 |
//! | Direct | (P + x + S) mod $10000 | P > $FEC0, or P ≥ $FEC0 with S = 1 |
//! | RLE | Run words P, P + 1, ... mod $10000 until 320 pixels are out. A run word at $FFFF is emitted in full before word $0000 | The runs up to $FFFF give fewer than 320 + S pixels |
//!
//! S follows the low byte of the original pointer, not of the wrapped address.
//! Example: P = $FFF0 in packed mode with S = 0 takes pixels 0–31 from words
//! $FFF0–$FFFF and pixels 32–319 from words $0000–$008F. With S = 1 the row
//! starts at the low byte of $FFF0 and pixel 319 is the high byte of $0090.
//! Confidence: `consensus` for the wrap in all three modes (ares vdp.cpp:40–68,
//! 95–102; jgenesis vdp.rs:410–497; `S32X_MiSTer` VDP.sv:414–461). \[1] p. 47
//! says the VDP mechanically displays 320 pixels and shows overwrite-window
//! data past the page, which rules out a blank or shortened row (`official`);
//! that the next word is $0000 is not stated there. Two models differ.
//! `PicoDrive` reads on linearly (draw.c:223–224, 309–310) and MAME wraps only in
//! direct mode (mega32x.cpp:1534–1616). No board capture confirms the wrap, so
//! the hardware question stays in U-0055. Sources, at the revisions read:
//! [ares](https://github.com/ares-emulator/ares/blob/99a40a48677075c4b6b120ef69c656fe48fbed98/ares/md/m32x/vdp.cpp),
//! [jgenesis](https://github.com/jsgroth/jgenesis/blob/65e14f99bd03166defb2f04817bbf23334b44774/backend/s32x-core/src/vdp.rs),
//! [S32X_MiSTer](https://github.com/MiSTer-devel/S32X_MiSTer/blob/28ab9a4b5e6807d339f5996fe9acc069a0879989/rtl/32X/VDP.sv),
//! [PicoDrive](https://github.com/irixxxx/picodrive/blob/ea492ccde64acd11eb0e492001b9274d4d410d90/pico/32x/draw.c)
//! and [MAME](https://github.com/mamedev/mame/blob/416c6b059ff40a3f207ef89d88f48fb7673a4de6/src/mame/shared/mega32x.cpp).
//!
//! **Timing.** Use the MD master clock M and the SH-2 clock S. \[1] p. 54
//! gives M=53.693175 MHz NTSC and 53.203424 MHz PAL, MD CPU=M/7 and
//! S=3M/7 (about 23.01136 and 22.80147 MHz). \[1] Figs. 3.15–3.17 describe
//! the nominal H40 scanline as 3420 M clocks, with 2560 active and 860
//! blank. Use the clock values printed in the timing figures, as the blank
//! includes unequal dot periods. They place `VBlank` assertion 224 M clocks
//! after `HBlank` begins on the transition line (marked 27 dots), and the
//! XHDISP offset at 24 M clocks. PEN opens 24 M clocks after `HBlank` starts
//! in palette-driven modes. The mode, PRI and SFT latch is 668 M clocks
//! after `HBlank` starts, 192 M clocks before it ends. A write reaching the
//! latch before that point affects the upcoming line. \[1] Fig. 3.17 labels
//! this point "76 dot (668 Mck)"; the dot count and the printed M clocks
//! do not convert at a flat 8 M clocks per dot (76 × 8 = 608), because
//! dots in blank do not all have the same period (\[1] Fig. 3.15: blank
//! 100 dot = 860 M clocks, display 320 dot = 2560 M clocks). The printed
//! 668 M clocks is the `official` nominal here. jgenesis instead latches
//! 608 M clocks after its `HBlank` start (see Divergences), so a write
//! landing between 608 and 668 M clocks after `HBlank` start is assigned
//! to different lines by the two readings; which is right on hardware is
//! U-0270 `unknown`. \[1] specifies 40 S
//! clocks of FEN during VDP-side DRAM refresh, during which DRAM can still
//! be accessed. The printed field ranges correspond to 224+38 NTSC,
//! 224+89 PAL V28, or 240+73 PAL V30 lines. (\[1] pp. 54–56,
//! `official`; exact MD-relative phase, same-edge behavior and observed
//! IRQ latency in U-0055
//! and U-0202, `unknown`.)
//!
//! **PEN and FEN.** In packed/RLE, CRAM is normally available during
//! `HBlank` and `VBlank` after PEN opens. \[1] states that a palette transaction
//! issued at PEN=0 waits until authorized, and cautions against access in
//! the last 1 µs before PEN falls because data may be unreliable. In
//! direct and blank modes there is no palette fetch conflict. Apply
//! ownership before considering this availability. FEN from autofill
//! requires software to wait before SH-2 framebuffer access. Refresh FEN
//! still permits access. Access attempts during an active fill, pending
//! page flip, or the PEN closing edge need hardware validation.
//! (\[1] pp. 37, 44, 53, 56, 85, `official`; U-0050
//! and U-0055
//! `unknown`.)
//!
//! **Autofill.** DATA starts a fill on the CPU-side page. Each word receives
//! the full DATA value, including zero. Increment only the low byte of the
//! word address (256 words / 512 bytes per page). Use an encoded length
//! of word count minus one, so $00 is one word and $FF is 256.
//! For example, writing $0F at start $20FE writes 16 words through
//! $200D and leaves $200E. Sega's documents contradict each other here:
//! \[1]'s register text says "word length (0–255)", \[2]'s register text
//! (p. 36) says "word length − 1 (0–255)", and the Fig. 3.14 worked example,
//! unchanged in both revisions (\[1] p. 53, \[2] p. 51), programs $10 and shows
//! 16 words with the address ending at $200E. The minus-one encoding is
//! adopted because A, J, P and \[12] all implement it and \[2]'s register text
//! agrees; the official example does not support it.
//! \[1] and \[2] give a budget of 7 + 3 × length cycles, with "length" undefined
//! between the two encodings. Interpret the cycle
//! unit as S provisionally, as A and J do. For 1 and 256 words this
//! yields 10 and 775 S clocks, roughly 0.435 and 33.68 µs NTSC.
//! The exact units, individual word effect times, re-trigger and
//! fill/swap interactions remain
//! U-0055.
//! Keep the fill busy state separate from periodic refresh.
//! (\[1] pp. 38, 53 and \[2] pp. 36, 51, Fig. 3.14
//! `official` but mutually inconsistent on the encoding; \[10] vdp.cpp:86–93,
//! \[9] vdp/registers.rs:153–185 and vdp.rs:716–739, \[11] memory.c:721–736 and
//! \[12] VDP.sv:141–151,195–204 for count minus one, `consensus`; A and J for
//! the cycle-unit interpretation, `consensus`.)
//!
//! **Legacy cooperative board (Approximate).** With MD ownership, a Main
//! draw-page write during autofill reaches `page_write` from `Video::access`
//! on the serial board and reports `VdpTiming`. `Video::cooperative_access`
//! drops it even outside the fill range. This can change the displayed
//! pixels before either mux path runs. Hardware behaviour remains open
//! under U-0050 and U-0055. Use serial Exact to reproduce the model.
//!
//! **Signal path.** The independent video mux spec defines the
//! source flags, pixel selection and per-mode tests. In the active aperture, pass
//! MD for bitmap blank. Otherwise pass 32X if MD signals transparency or PRI
//! differs from through (\[1] Figs. 3.3, 3.9 and \[8] IC6/IC12, `official`).
//! Register 7 can select a backdrop whose colour code is nonzero. Its YS
//! qualification is U-0333.
//! Timing at the switch and H32 alignment remain in
//! U-0051.
//!
//! #### Decode the display page
//!
//! The first 256 words of the selected 65,536-word page are a line table. For each
//! active line, its entry is a **word offset** within that page. Start there, even
//! if the previous line used the same pointer or a different mode. Decode 320
//! pixels. Shared pointers allow direct-colour images to cover 224 or 240 lines
//! although only 204 distinct full-width rows fit after the table. \4, \5
//!
//! | M1:M0 | Source of colour and through |
//! |---|---|
//! | 00 | Blank. Pass MD video. |
//! | 01 | Packed. Each word supplies two palette indices, high byte first. Each indexes one of 256 common CRAM words. |
//! | 10 | Direct. Each framebuffer word supplies through at bit 15, blue at 14:10, green at 9:5 and red at 4:0. Bypass CRAM. |
//! | 11 | Run length. The high byte encodes the number of pixels minus one, the low byte the palette index. Repeat that entry's colour **and through** for 1–256 pixels. Clip at 320 and start the next line from its own pointer. |
//!
//! In packed mode, SFT=1 moves the picture left one dot, starting at the first
//! word's low byte. Sega warns that SFT becomes ineffective when the line
//! pointer's low byte is `$FF`. R4 describes a one-dot left shift in the register
//! definition and illustrates horizontal scrolling in packed mode. \5, \6, \9
//!
//! **Provisional direct and RLE rule (`single-source`, C13).** Let P be the
//! line table's word offset for this line. Set the skip to one if the latched
//! SFT bit is set and the low byte of P differs from `$FF`, otherwise zero.
//! For visible dots x = 0 through 319, emit decoded pixel x + skip, including
//! its through bit. In direct mode read the word at P + x + skip. In RLE mode
//! start at P and consume the skip from the first expanded run. A first run of
//! length one is exhausted by the skip, while a longer first run still emits
//! length minus one dots before the second run begins. Clip after emitting 320
//! dots, then restart from the next line's entry. With a skip, the final dot
//! therefore uses source pixel 320 (zero-based). This rule assumes the source
//! data fits on the page. U-0335 tracks confirmation at both edges and at
//! pointers ending in `$FF`. \4–\6, \9, \13
//!
//! Use a normal word write to put `$0000` into a test page. Zero-byte framebuffer
//! writes preserve the addressed lane, and a word write through the overwrite
//! window preserves each zero lane. These are storage rules; the mux receives
//! the resulting word. Palette access is word-wide. In packed/RLE modes observe
//! PEN in H/V blank and finish before the final 1 µs before it drops. Direct
//! and blank modes also permit palette access during display. \7
//!
//! #### Page switching and raster changes
//!
//! FM (MD `$A15100` or SH `$20004000`, bit 15) grants CPU access to the VDP,
//! palette and draw page. Zero grants the MD, one grants the SH side. Complete
//! outstanding SH framebuffer writes before returning FM to the MD. FS (MD
//! `$A1518A` or SH `$2000410A`, bit 0) designates the **display** page. With
//! FS=0 at reset, the VDP displays page 0 and the owner draws page 1. A write of
//! 1 requests page 1. During active bitmap display the old page remains visible
//! and readable as FS until the switch at the next `VBlank`. Both page roles swap
//! together, and the palette stays common. A switch is permitted during `VBlank`
//! or in bitmap blank mode. The precise commit edge in those intervals and a
//! swap overlapping a queued access remain open. \7, \8; U-0055 below
//!
//! Bitmap mode and PRI share MD `$A15180` / SH `$20004100` (bits 1:0 and 7).
//! SFT is bit 0 of the next word. Mode and shift can change between successive
//! lines. Figure 3.17 places the nominal register latch 668 MD master clocks
//! after `HBlank` begins. A write completed early in interval C supplies line n;
//! one completed in D supplies n+1. Sega warns against a write coinciding with
//! the latch. Decode a direct line, then a run-length line, then a blank line
//! from the settings for **each** line. A blank band leaves the MD visible for
//! that band. Do not assign an observed line slip to the latch from the IRQ
//! handler's entry time alone. \9, \13; U-0270 below
//!
//! | Documented progressive pairing | 32X active lines | `VBlank` in lines | MD setting for active 32X |
//! |---|---:|---:|---|
//! | NTSC | 224 | 38 | H40 / 28 cells vertically |
//! | PAL, 240 bit clear | 224 | 89 | H40 / 28 cells vertically |
//! | PAL, 240 bit set | 240 | 73 | H40 / 30 cells vertically |
//!
//! Region readback is bit 15 of the bitmap register (1 NTSC, 0 PAL).
//! Program the PAL height (bit 6) in `VBlank`. Sega warns of errors for 240 on
//! NTSC. In the matched H40 diagram the active 320 dots span 2560 master
//! clocks, blank spans 860, XHDISP follows HBLANK by 24, and VBLANK changes
//! 224 clocks after HBLANK on the transition line. Table 3.1 permits MD H32
//! with the 32X in bitmap blank. Active H32 overlays, interlace, unmatched
//! heights and mid-field MD width changes have no documented crop, scaling,
//! phase or lock-recovery rule in these figures. \9, \10; U-0051 below
//!
//! #### H/V observations on the SH side
//!
//! - Frame control bits 15 and 14 report VBLK and HBLK (one during the respective
//!   blank). The documented SH register map supplies these flags and H Count.
//!   It has no readable vertical line number or MD-style horizontal dot counter.
//!   The MD's `$C00008` HV port is a separate observation on the 68000 side. \8, \11
//! - Shared `$20004004[7:0]` programs the H interrupt interval in eligible
//!   lines minus one. Zero requests each eligible `HBlank`. R4 uses the falling
//!   `HBlank` edge to load the interval. Starting from zero, write 1 during `HBlank`
//!   and the next request is the second following `HBlank`. Write it before `HBlank`
//!   instead, and the old interval can still request at that next `HBlank`. \11
//! - HEN (`$20004000[7]`, shared) permits H interrupts during `VBlank` when set.
//!   H and V enables (bits 2 and 3) are independent per SH-2, reset clear, and
//!   a set bit enables the source. H signals level 10, V level 12 at `VBlank`. Each CPU
//!   clears its own H or V with a word write to `$20004018` or `$20004016`,
//!   respectively. A request already asserted before masking survives until
//!   cleared per R4. Arrival while masked, last-line eligibility and the effect
//!   of mid-count writes are separate questions. The CPU's SR interrupt mask
//!   governs acceptance after the board presents its level. \11; U-0202 below
//!
//! #### Page switching and raster changes
//!
//! FM (MD `$A15100` or SH `$20004000`, bit 15) grants CPU access to the VDP,
//! palette and draw page. Zero grants the MD, one grants the SH side. Complete
//! outstanding SH framebuffer writes before returning FM to the MD. FS (MD
//! `$A1518A` or SH `$2000410A`, bit 0) designates the **display** page. With
//! FS=0 at reset, the VDP displays page 0 and the owner draws page 1. A write of
//! 1 requests page 1. During active bitmap display the old page remains visible
//! and readable as FS until the switch at the next `VBlank`. Both page roles swap
//! together, and the palette stays common. A switch is permitted during `VBlank`
//! or in bitmap blank mode. The precise commit edge in those intervals and a
//! swap overlapping a queued access remain open. \7, \8; U-0055 below
//!
//! Bitmap mode and PRI share MD `$A15180` / SH `$20004100` (bits 1:0 and 7).
//! SFT is bit 0 of the next word. Mode and shift can change between successive
//! lines. Figure 3.17 places the nominal register latch 668 MD master clocks
//! after `HBlank` begins. A write completed early in interval C supplies line n;
//! one completed in D supplies n+1. Sega warns against a write coinciding with
//! the latch. Decode a direct line, then a run-length line, then a blank line
//! from the settings for **each** line. A blank band leaves the MD visible for
//! that band. Do not assign an observed line slip to the latch from the IRQ
//! handler's entry time alone. \9, \13; U-0270 below
//!
//! | Documented progressive pairing | 32X active lines | `VBlank` in lines | MD setting for active 32X |
//! |---|---:|---:|---|
//! | NTSC | 224 | 38 | H40 / 28 cells vertically |
//! | PAL, 240 bit clear | 224 | 89 | H40 / 28 cells vertically |
//! | PAL, 240 bit set | 240 | 73 | H40 / 30 cells vertically |
//!
//! Region readback is bit 15 of the bitmap register (1 NTSC, 0 PAL).
//! Program the PAL height (bit 6) in `VBlank`. Sega warns of errors for 240 on
//! NTSC. In the matched H40 diagram the active 320 dots span 2560 master
//! clocks, blank spans 860, XHDISP follows HBLANK by 24, and VBLANK changes
//! 224 clocks after HBLANK on the transition line. Table 3.1 permits MD H32
//! with the 32X in bitmap blank. Active H32 overlays, interlace, unmatched
//! heights and mid-field MD width changes have no documented crop, scaling,
//! phase or lock-recovery rule in these figures. \9, \10; U-0051 below
//!
//! #### H/V observations on the SH side
//!
//! - Frame control bits 15 and 14 report VBLK and HBLK (one during the respective
//!   blank). The documented SH register map supplies these flags and H Count.
//!   It has no readable vertical line number or MD-style horizontal dot counter.
//!   The MD's `$C00008` HV port is a separate observation on the 68000 side. \8, \11
//! - Shared `$20004004[7:0]` programs the H interrupt interval in eligible
//!   lines minus one. Zero requests each eligible `HBlank`. R4 uses the falling
//!   `HBlank` edge to load the interval. Starting from zero, write 1 during `HBlank`
//!   and the next request is the second following `HBlank`. Write it before `HBlank`
//!   instead, and the old interval can still request at that next `HBlank`. \11
//! - HEN (`$20004000[7]`, shared) permits H interrupts during `VBlank` when set.
//!   H and V enables (bits 2 and 3) are independent per SH-2, reset clear, and
//!   a set bit enables the source. H signals level 10, V level 12 at `VBlank`. Each CPU
//!   clears its own H or V with a word write to `$20004018` or `$20004016`,
//!   respectively. A request already asserted before masking survives until
//!   cleared per R4. Arrival while masked, last-line eligibility and the effect
//!   of mid-count writes are separate questions. The CPU's SR interrupt mask
//!   governs acceptance after the board presents its level. \11; U-0202 below
//!
//! #### Divergences
//!
//! - Sega's Fig. 3.9 uses the MD colour code. The earlier composition text treated
//!   every backdrop as transparent. The register-7 report distinguishes them even
//!   with MD display disabled. U-0333 tracks when the MD actually asserts YS. \1, \13
//! - Fig. 3.17 calls the latch both 76 dots and 668 master clocks. `HBlank` has a
//!   different dot schedule from active picture. A fixed eight-clock conversion
//!   gives 608 and cannot resolve the capture edge. \9, \10
//! - HW Info item 4 gives a relative displacement of ⅔ dot left on target 1.0,
//!   ½ dot left or right on target 2.0, and a production range from ½ dot left
//!   to ½ dot right, "undefined by MD version". Item 5 says target 1.0
//!   brightness differs slightly from the MD while target 2.0 brightness is
//!   identical, and that 1.x contours can be unstable with colour variation at
//!   draw-data borders. TI item 21 says target 3.0, WS and production units use
//!   a different encoder and filter from target 2.0x, with somewhat more vivid
//!   colour and less blur. These observations lack a board-specific switching
//!   delay, H32 coordinate transform or DAC transfer curve. \12, \13
//! - R4 warns about a 320-pixel fetch extending past page end. It gives no
//!   beat-by-beat address trace there. The adopted wrap is in "Page end"
//!   above. Keep that boundary separate from RLE clipping within an ordinary
//!   line. [R4 PDF 47, Display precautions, `official`]
//!
//! #### Test expectations
//!
//! | Fixture | Expected observation and confidence |
//! |---|---|
//! | MD nonzero tile index, a transparent hole over another tile, and a hole down to register 7. Use the same black CRAM word in each. Cross all four PRI/through pairs and bitmap blank. | Compare **source IDs** to the selection table for each sampled YS state (C1, `official`). Sweep register 7 separately as a U-0333 measurement. |
//! | Direct words `$0000/$8000`, packed word `$0001` with CRAM[0]/[1] set to those words, and RLE words `$0000/$FF01`. | Direct and packed yield two black pixels with opposite through values. RLE yields one pixel of index 0 then 256 of index 1. Add a run crossing dot 319 and check the next line starts from its own pointer. Compare unoccluded codes and select runs (C1, C4, C5, `official`). |
//! | Alternate direct, RLE, packed and blank in bands. Complete writes well before and well after the Fig. 3.17 latch. Use repeated pointers on adjacent lines and distinguishable data under each decoder. | Only the intended lines change mode. SFT shifts packed data except at a pointer ending in FF (C5, C6, C9, `official`). Sweep the disputed latch window (U-0270). |
//! | Toggle SFT on a direct row and on RLE rows starting with one or four red pixels followed by blue. Mark source pixel 320 green. | At an ordinary pointer, SFT=1 starts direct output at the second word. The shifted RLE rows start with blue or three reds, respectively. All three rows end in green. At a pointer ending in FF, both SFT settings give the unshifted row (C13, `single-source`; U-0335). |
//! | Put distinct sentinels in the two pages. Write FS during active display, poll FS into `VBlank`, then write the new draw page. Repeat while bitmap blank, and change FM independently after draining writes. | Active FS and displayed sentinel agree; the old display page becomes drawable. Changing FM alone leaves the displayed sentinel unchanged (C7, C8, `official`). Record the precise swap edge as a measurement. |
//! | Count H/V requests on both SH CPUs with opposite enables, H Count 0/1 and both HEN states. Repeat for each documented region/height. | Compare H cadence to the two R4 examples and check V level/clear locally (C11, `official`). Capture H/V status separately from ISR entry. For H32, interlace and mid-field MD width changes, record output and phase under U-0051. |
//!
//! # Known unknowns
//!
//! - U-0333 — MD transparency at register-7 backgrounds, border, gain
//!   operators and display transitions.
//! - U-0334 and U-0106 — Relative 32X/MD analogue transfer on identified
//!   boards and the MD DAC levels.
//! - U-0051 — Source phase and delay, H32/H40 transitions, height
//!   mismatches, interlace and borders.
//! - U-0335 — Direct/RLE one-dot skip, first-run consumption, last visible
//!   pixel and the pointer-low-byte exception on named hardware.
//! - U-0270 — Mode, PRI and SFT sampling near the nominal latch and writes
//!   coincident with it.
//! - U-0055 and U-0050 — Page end, in-blank FS commit, outstanding writes
//!   and access boundaries.
//! - U-0202 — H Count reload, mask/expiry races and raster IRQ ordering.
//!
//! # References (video mux claims)
//!
//! 1. Sega MAR-32-R4, Figs. 3.3 and 3.9 (PDF 39 and 48): two-stage priority,
//!    colour-code-zero transparency, bitmap blank and both PRI/through polarities.
//!    Black and entry-zero cases follow by varying the independent colour and
//!    through fields in Figs. 3.6 and 3.10–13. `official` (truth table derived).
//! 2. Sega 32X Service Manual 012, §6, IC6 pin list p. 27 (HSYNC, VSYNC, YS in,
//!    OYS out), IC12 p. 31 (three switched pairs into the matrix): separate MD RGB
//!    and 32X RGB inputs, MD timing/transparency input, output select before
//!    encoding. `official`.
//! 3. Sega Genesis Software Manual reference 106, VDP sections CRAM, Background
//!    Color and Priority: MD CRAM, register 7 and plane transparency. `official`
//!    (Sega fields), `hw-measured` (MD operator choice as scoped in the MD VDP spec).
//! 4. Sega MAR-32-R4, Figs. 3.4–3.6, Table 3.2 and Figs. 3.8, 3.10–11 (PDF 41–44,
//!    46–50): CRAM and direct BGR555 words, packed byte order, page organisation
//!    and supported sizes. `official`.
//! 5. Sega MAR-32-R4, Figs. 3.12–13, PDF 51–52: packed one-dot shift and RLE
//!    count/index order, count bias and clipping (Fig. 3.13 high byte is length-1;
//!    79 encodes 80 pixels). `official`.
//! 6. Sega Technical Bulletin #14, 1994-09-23, also Technical Information
//!    MAR-41-R8 item 14: line-table address low byte FF disables shift. `official`.
//! 7. Sega MAR-32-R4, PDF 16, 18, 21, 28, 37, 41–45 and SH-2 precautions item 5
//!    (PDF 85); Hardware Manual Supplement 1, §3: FM permissions, buffered-write
//!    drain, zero-write handling and palette windows. `official`.
//! 8. Sega MAR-32-R4, Frame Buffer Control Register and Switching Frame Buffers,
//!    PDF 37, 42–43: FS request and active-page readback, VBLK/HBLK and the
//!    blank-mode exception. `official`.
//! 9. Sega MAR-32-R4, Bitmap Mode and Screen Shift Control registers, PDF 36, 38,
//!    VDP Register PDF 41, Fig. 3.17 PDF 56: bitmap/SFT settings and the documented
//!    line latch. `official` (nominal); exact capture is U-0270.
//! 10. Sega MAR-32-R4, Tables 3.1–2 and Figs. 3.15–17, PDF 40, 46, 55–56: region,
//!     width/height pairings, progressive output and H/V intervals. `official`.
//! 11. Sega MAR-32-R4, SH register list and interrupt precautions, PDF 28–32, 37,
//!     71; Genesis Software Manual reference 106, HV counter; Hitachi SH7604
//!     Hardware Manual §5.2.3 and Table 5.3 (CPU acceptance): raster status, SH
//!     register inventory, interval examples, masks, clear ports and IRL levels.
//!     `official`.
//! 12. Sega 32X Hardware Information MAR-25-R5/R6, printed p. 3 items 4–5, and
//!     Technical Information MAR-41-R8 item 21: target-dependent displacement,
//!     edge instability and encoder/filter revision. `official` for the
//!     revision descriptions.
//! 13. Developer console observations: [register 7](https://github.com/jsgroth/jgenesis/issues/688#issuecomment-4920813228),
//!     [mixed direct/RLE](https://github.com/jsgroth/jgenesis/issues/686),
//!     [blank bands](https://github.com/jsgroth/jgenesis/issues/692),
//!     [SFT in three modes](https://github.com/jsgroth/jgenesis/issues/693#issuecomment-5120395915)
//!     and [edge fringes](https://github.com/jsgroth/jgenesis/issues/584). The
//!     stimuli are identified but lack board and calibrated pin captures.
//!     `single-source` leads.
//!     System-level manual citations (R4, R8, SP1, TI, TB, SM, desk notes) are
//!     numbered in the composition header (`crates/top-core/src/x32/mod.rs`).
//!     R4 references use PDF leaf numbers (including the cover); SM and HW Info
//!     references use printed pages.

mod scanout;
pub(crate) use scanout::Capture;
use top_bus::{AdapterObservation, CycleReq, Size, observe::MarsFill};
use top_state::{MemBlock, MemClass, MemId, pod_struct};

#[derive(Clone, Copy)]
#[allow(clippy::struct_excessive_bools)] // Independent register bits and external timing lock.
pub(super) struct Registers {
    mode: u8,
    line_mode: u8,
    line_shift: bool,
    shift: bool,
    length: u8,
    start: u16,
    data: u16,
    display: bool,
    requested: bool,
    fill: Option<Fill>,
    queue: [Option<Buffered>; 4],
    origin: u64,
    synced: bool,
    pub half: Option<Half>,
}
pod_struct!(Registers {
    1 => mode: u8, 2 => shift: bool, 3 => length: u8, 4 => start: u16,
    5 => data: u16, 6 => display: bool, 7 => requested: bool, 8 => fill: Option<Fill>, 9 => queue: [Option<Buffered>; 4], 10 => origin: u64, 11 => synced: bool, 12 => half: Option<Half>, 13 => line_mode: u8, 14 => line_shift: bool,
});

#[derive(Clone, Copy, Default)]
pub(super) struct Half {
    pub at: u64,
    pub data: u16,
}
pod_struct!(Half { 1 => at: u64, 2 => data: u16 });

#[derive(Clone, Copy, Default)]
struct Fill {
    end: u64,
    start: u16,
    data: u16,
    length: u8,
    page: bool,
    start_written: bool,
}
pod_struct!(Fill { 1 => end: u64, 2 => start: u16, 3 => data: u16, 4 => length: u8, 5 => page: bool, 6 => start_written: bool });

#[derive(Clone, Copy, Default)]
struct Buffered {
    at: u64,
    page: bool,
    offset: u32,
    data: u16,
    byte: bool,
}
pod_struct!(Buffered { 1 => at: u64, 2 => page: bool, 3 => offset: u32, 4 => data: u16, 5 => byte: bool });

impl Registers {
    pub(super) fn raster_phase(&self) -> RasterPhase {
        RasterPhase {
            origin: self.origin,
            synced: self.synced,
        }
    }

    const POWER: Self = Self {
        mode: 0,
        line_mode: 0,
        line_shift: false,
        shift: false,
        length: 0,
        start: 0,
        data: 0,
        display: false,
        requested: false,
        fill: None,
        queue: [None; 4],
        origin: 0,
        synced: false,
        half: None,
    };

    pub fn valid(self, cut: u64) -> bool {
        let count = self.queue.iter().take_while(|w| w.is_some()).count();
        let mut previous = None;
        self.queue[count..].iter().all(Option::is_none)
            && self.queue.iter().flatten().all(|w| {
                let valid = w.at >= cut
                    && previous.is_none_or(|t| t < w.at)
                    && w.offset < 0x4_0000
                    && (w.byte || w.offset & 1 == 0);
                previous = Some(w.at);
                valid
            })
            && self.origin < 313 * Video::LINE
            && (self.mode | self.line_mode) & !0xc3 == 0
            && self.fill.is_none_or(|f| f.end >= cut)
            && self.half.is_none_or(|h| h.at < cut)
    }
}

pub(super) struct Video {
    pub(super) diagnostics: crate::diagnostics::Ring,
    pub regs: Registers,
    pub pages: [MemBlock; 2],
    pub cram: MemBlock,
    pal: bool,
    pub capture: Option<alloc::boxed::Box<Capture>>,
    // Host-only mux choice. Survives restores and never enters Registers.
    pub(super) batch_lines: bool,
    raster_calendar: core::cell::Cell<Option<(u64, u64, u64, u64)>>,
    latch_calendar: core::cell::Cell<Option<(u64, u64, u64)>>,
    switch_calendar: core::cell::Cell<Option<(u64, u64, u64, u64)>>,
}

#[derive(Clone, Copy)]
enum Port {
    Page(u32),
    Palette(u32),
    Register(u32),
}

impl Port {
    fn decode(addr: u32, sh: bool) -> Option<Self> {
        let addr = if sh { addr & !0x2000_0000 } else { addr };
        match (sh, addr) {
            (false, 0x84_0000..=0x87_ffff) | (true, 0x0400_0000..=0x0403_ffff) => {
                Some(Self::Page(addr & 0x3_ffff))
            }
            (false, 0xa1_5200..=0xa1_53ff) | (true, 0x4200..=0x43ff) => {
                Some(Self::Palette(addr & 511))
            }
            (false, 0xa1_5180..=0xa1_518b) | (true, 0x4100..=0x410b) => {
                Some(Self::Register(addr & 15))
            }
            _ => None,
        }
    }
}

pub(crate) fn selects(addr: u32, sh: bool) -> bool {
    Port::decode(addr, sh).is_some()
}

pub(crate) fn storage(addr: u32, sh: bool) -> Option<crate::Storage> {
    Some(match Port::decode(addr, sh)? {
        Port::Page(_) => crate::Storage::X32DrawPage,
        Port::Palette(_) => crate::Storage::X32Cram,
        Port::Register(_) => crate::Storage::X32VdpRegisters,
    })
}

pub(crate) fn md_clocks(req: &CycleReq) -> u32 {
    let extra = match Port::decode(req.addr, false) {
        Some(Port::Palette(_)) if req.kind.is_write() => 3,
        Some(_) if !req.kind.is_write() => 2,
        _ => 0,
    };
    4 + u32::from(req.extra_clocks) + extra
}

pub(super) fn long_vdp(req: &CycleReq) -> bool {
    req.size == Size::Long && selects(req.addr, true)
}

pub(super) fn sh_clocks(req: &CycleReq) -> u64 {
    match Port::decode(req.addr, true) {
        Some(Port::Page(_)) if req.kind.is_write() => 3,
        Some(_) => 7,
        None if super::map::system_long(req) => 6,
        None => 3,
    }
}

/// SH-facing raster programming, independent of immediate scanout writes.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct IrqRaster {
    origin: u64,
    mode: u8,
    pal: bool,
}
pod_struct!(IrqRaster {1 => origin: u64, 2 => mode: u8, 3 => pal: bool});

/// Device phase adopted from the MD raster, independent of exact VDP data.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct RasterPhase {
    origin: u64,
    synced: bool,
}
pod_struct!(RasterPhase {1 => origin: u64, 2 => synced: bool});

impl Default for IrqRaster {
    fn default() -> Self {
        // The default view is NTSC. Video::irq_raster supplies the board region.
        Self {
            origin: Registers::POWER.origin,
            mode: Registers::POWER.mode,
            pal: false,
        }
    }
}

impl Default for RasterPhase {
    fn default() -> Self {
        // Before the first MD sync, the raster runs from the power-on origin.
        Self {
            origin: Registers::POWER.origin,
            synced: Registers::POWER.synced,
        }
    }
}

impl RasterPhase {
    pub fn valid(self) -> bool {
        self.origin < 313 * Video::LINE
    }
    #[cfg(feature = "x32-bench")]
    pub fn origin_changed(self, other: Self) -> bool {
        self.origin != other.origin
    }
    pub fn rephase(self, at: u64, phase: Option<(u64, u64, bool)>, lines: u64) -> Self {
        Self {
            origin: phase.map_or(self.origin, |(phase, period, _)| {
                (at % period + period - phase) % period
            }),
            synced: phase.is_some_and(|(_, period, h40)| h40 && period == lines * Video::LINE),
        }
    }
}
impl IrqRaster {
    pub fn valid(self) -> bool {
        self.origin < 313 * Video::LINE && self.mode & !0xc3 == 0
    }
    pub fn adopt_mode(&mut self, other: Self) {
        self.mode = other.mode;
    }
    pub fn adopt_phase(&mut self, phase: RasterPhase) {
        self.origin = phase.origin;
    }
    fn phase(self, at: u64) -> u64 {
        let period = if self.pal { 313 } else { 262 } * Video::LINE;
        (at % period + period - self.origin % period) % period
    }
    fn active(self) -> u64 {
        if self.pal && self.mode & 64 != 0 {
            240
        } else {
            224
        }
    }
    pub fn edge(self, at: u64) -> u64 {
        let field = self.phase(at);
        let phase = field % Video::LINE;
        let mut next = match phase {
            0 => 0,
            p if p <= Video::HBLANK => Video::HBLANK,
            _ => Video::LINE,
        };
        if field / Video::LINE == self.active() - 1 && phase <= Video::BLANK_TRANSITION {
            next = next.min(Video::BLANK_TRANSITION);
        }
        at.saturating_add(next - phase)
    }
    pub fn irq(self, at: u64, encoder: &mut super::map::Encoder) -> Option<u8> {
        let field = self.phase(at);
        let phase = field % Video::LINE;
        if phase == Video::BLANK_TRANSITION {
            return Some(8);
        }
        let v = (self.active() - 1) * Video::LINE + Video::BLANK_TRANSITION;
        let end = (if self.pal { 313 } else { 262 } - 1) * Video::LINE + Video::BLANK_TRANSITION;
        if encoder.hen || !(v..end).contains(&field) {
            if phase == Video::HBLANK && encoder.hblank_start() {
                return Some(4);
            }
            if phase == 0 {
                encoder.hblank_end();
            }
        }
        None
    }
}

impl Video {
    /// Debugger use only: the stored byte that an SH-2 frame buffer address
    /// selects in the page being drawn, whoever owns the VDP now. The upper half
    /// is the overwrite image of the same bytes. The flag tells it apart.
    pub(super) fn debug_draw_byte(&self, address: u32) -> Option<(&MemBlock, usize, bool)> {
        let Some(Port::Page(offset)) = Port::decode(address, true) else {
            return None;
        };
        let page = &self.pages[usize::from(!self.regs.display)];
        Some((page, (offset & 0x1_ffff) as usize, offset >= 0x2_0000))
    }
    pub(super) fn raster_phase(&self) -> RasterPhase {
        RasterPhase {
            origin: self.regs.origin,
            synced: self.regs.synced,
        }
    }
    pub(super) fn adopt_phase(&mut self, phase: RasterPhase) {
        self.regs.origin = phase.origin;
        self.regs.synced = phase.synced;
    }
    pub(super) fn irq_raster(&self) -> IrqRaster {
        IrqRaster {
            origin: self.regs.origin,
            mode: self.regs.mode,
            pal: self.pal,
        }
    }

    pub fn new(pal: bool) -> Self {
        let memory = |key, len| {
            MemBlock::new(
                MemId {
                    path: *b"XVDP",
                    key,
                },
                MemClass::Volatile,
                len,
            )
        };
        Self {
            diagnostics: crate::diagnostics::Ring::default(),
            regs: Registers::POWER,
            pages: [memory(2, 0x2_0000), memory(3, 0x2_0000)],
            cram: memory(4, 512),
            pal,
            capture: None,
            batch_lines: true,
            raster_calendar: core::cell::Cell::new(None),
            latch_calendar: core::cell::Cell::new(None),
            switch_calendar: core::cell::Cell::new(None),
        }
    }

    pub fn fill_pending(&self) -> bool {
        self.regs.fill.is_some()
    }

    pub fn strict_access(&self, req: &CycleReq, fm: bool) -> bool {
        let sh = usize::from(req.master) >= super::M_MASTERS;
        if fm != sh {
            return false;
        }
        if req.kind.is_write() {
            return sh && (self.fill_pending() || self.regs.display != self.regs.requested);
        }
        matches!(Port::decode(req.addr, sh), Some(Port::Register(10)))
            && self.regs.line_mode & 1 == 0
    }

    pub fn buffered(&self) -> bool {
        self.regs.queue[0].is_some()
    }

    pub fn drain_edge(&self) -> u64 {
        self.regs.queue[0].map_or(u64::MAX, |w| w.at)
    }

    /// The page and drain edge of an admitted SH write are immutable.
    pub(super) fn debug_last_drain(&self) -> u64 {
        self.regs
            .queue
            .iter()
            .flatten()
            .next_back()
            .expect("admitted page write")
            .at
    }

    pub fn drain(&mut self) {
        let w = self.regs.queue[0].expect("buffer deadline");
        if w.page == self.regs.display {
            self.capture_until(w.at);
        }
        self.regs.queue.rotate_left(1);
        self.regs.queue[3] = None;
        Self::write_page(
            &mut self.pages[usize::from(w.page)],
            w.offset,
            w.data,
            w.byte,
        );
    }

    fn write_page(page: &mut MemBlock, offset: u32, data: u16, byte: bool) {
        let addr = (offset & 0x1_ffff) as usize;
        let bytes = data.to_be_bytes();
        for (i, &b) in bytes[usize::from(byte)..].iter().enumerate() {
            if b != 0 || (!byte && offset < 0x2_0000) {
                assert!(page.write(addr + i, &[b]));
            }
        }
    }

    fn page_write(&mut self, sh: bool, at: u64, offset: u32, data: u16, byte: bool) {
        let page = !self.regs.display;
        if sh {
            let last = self.regs.queue.iter().flatten().last().map_or(at, |w| w.at);
            let slot = self
                .regs
                .queue
                .iter_mut()
                .find(|w| w.is_none())
                .expect("write buffer admission");
            *slot = Some(Buffered {
                at: last
                    .max(at)
                    .saturating_add(5 * u64::from(top_time::SH2_TICKS)),
                page,
                offset,
                data,
                byte,
            });
        } else {
            Self::write_page(&mut self.pages[usize::from(page)], offset, data, byte);
        }
    }

    /// The bus consults the current owner before any availability condition.
    pub fn earliest(&self, req: &CycleReq, sh: bool, fm: bool, at: u64) -> u64 {
        if sh != fm {
            return at;
        }
        let port = Port::decode(req.addr, sh);
        let mut ready = at;
        if sh {
            let waits_for = if matches!(port, Some(Port::Page(_))) && req.kind.is_write() {
                debug_assert_ne!(req.size, Size::Long);
                self.regs.queue[3].and(self.regs.queue[0])
            } else {
                self.regs.queue.iter().flatten().last().copied()
            };
            if let Some(w) = waits_for {
                ready = ready.max(w.at);
            }
            if matches!(port, Some(Port::Page(_)))
                && let Some(fill) = self.regs.fill
            {
                ready = ready.max(fill.end);
            }
        }
        if matches!(port, Some(Port::Palette(_)))
            && self.regs.line_mode & 1 != 0
            && !self.blank(ready).1
        {
            let phase = self.phase(ready) % Self::LINE;
            let pen = Self::HBLANK + 24 * u64::from(top_time::MCLK_TICKS);
            if phase < pen {
                ready = ready.saturating_add(pen - phase);
            }
        }
        ready
    }

    fn fill(&mut self, data: u16, at: u64, observe: impl FnOnce(MarsFill)) {
        if let Some(previous) = self.regs.fill.take() {
            let count = u64::from(previous.length) + 1;
            let remaining = previous.end.saturating_sub(at);
            let unfinished = remaining.div_ceil(3 * u64::from(top_time::SH2_TICKS));
            self.commit_fill(previous, count.saturating_sub(unfinished), at, observe);
        }
        let regs = &mut self.regs;
        regs.data = data;
        let cycles = 7 + 3 * (u64::from(regs.length) + 1);
        regs.fill = Some(Fill {
            end: at.saturating_add(cycles * u64::from(top_time::SH2_TICKS)),
            page: !regs.display,
            start: regs.start,
            data,
            length: regs.length,
            start_written: false,
        });
    }

    pub fn fill_edge(&self) -> u64 {
        self.regs.fill.map_or(u64::MAX, |f| f.end)
    }

    #[cfg(test)]
    pub fn finish_fill(&mut self) {
        self.finish_fill_with(|_| {});
    }

    pub(super) fn finish_fill_with(&mut self, observe: impl FnOnce(MarsFill)) {
        let fill = self.regs.fill.take().expect("fill deadline");
        if fill.page == self.regs.display {
            self.capture_until(fill.end);
        }
        self.commit_fill(fill, u64::from(fill.length) + 1, fill.end, observe);
    }

    fn commit_fill(&mut self, fill: Fill, words: u64, at: u64, observe: impl FnOnce(MarsFill)) {
        let page = &mut self.pages[usize::from(fill.page)];
        let mut addr = fill.start;
        for _ in 0..words {
            assert!(page.write(usize::from(addr) * 2, &fill.data.to_be_bytes()));
            addr = (addr & 0xff00) | (addr.wrapping_add(1) & 255);
        }
        if !fill.start_written {
            self.regs.start = addr;
        }
        if words != 0 {
            observe(MarsFill {
                at,
                page: fill.page,
                start: fill.start,
                words,
                data: fill.data,
            });
        }
    }

    // R4 Figs. 3.15–17: supported progressive 320-dot timing.
    const LINE: u64 = 3420 * top_time::MCLK_TICKS as u64;
    const HBLANK: u64 = 2560 * top_time::MCLK_TICKS as u64;
    const BLANK_TRANSITION: u64 = Self::HBLANK + 224 * top_time::MCLK_TICKS as u64;

    pub(super) fn lines(&self) -> u64 {
        if self.pal { 313 } else { 262 }
    }
    fn active(&self) -> u64 {
        if self.pal && self.regs.mode & 64 != 0 {
            240
        } else {
            224
        }
    }

    pub fn sync(&mut self, at: u64, phase: Option<(u64, u64, bool)>) {
        let next = self.raster_phase().rephase(at, phase, self.lines());
        self.adopt_phase(next);
    }

    fn phase(&self, at: u64) -> u64 {
        let period = self.lines() * Self::LINE;
        (at % period + period - self.regs.origin % period) % period
    }

    pub fn blank(&self, at: u64) -> (bool, bool) {
        let field = self.phase(at);
        let phase = field % Self::LINE;
        let v = (self.active() - 1) * Self::LINE + Self::BLANK_TRANSITION;
        let end = (self.lines() - 1) * Self::LINE + Self::BLANK_TRANSITION;
        (phase >= Self::HBLANK, (v..end).contains(&field))
    }

    /// The next horizontal blanking edge or vertical blanking assertion (inclusive).
    /// Both H edges use the line clock even when the bitmap is blank.
    pub fn raster_edge(&self, at: u64) -> u64 {
        let field = self.phase(at);
        let phase = field % Self::LINE;
        let mut next = match phase {
            0 => 0,
            p if p <= Self::HBLANK => Self::HBLANK,
            _ => Self::LINE,
        };
        if field / Self::LINE == self.active() - 1 && phase <= Self::BLANK_TRANSITION {
            next = next.min(Self::BLANK_TRANSITION);
        }
        at.saturating_add(next - phase)
    }

    /// Reuse an inclusive raster edge only inside its original interval and
    /// with the same origin/mode. Fill and drain are already absolute leaves
    /// maintained directly by their producers and need no recomputation cache.
    pub fn calendar_raster_edge(&self, at: u64) -> u64 {
        if cfg!(feature = "calendar-reference") {
            return self.raster_edge(at);
        }
        let key = self.active(); // PAL is immutable for this Video instance.
        let value = match self.raster_calendar.get() {
            Some((origin, mode, start, edge))
                if origin == self.regs.origin && mode == key && (start..=edge).contains(&at) =>
            {
                edge
            }
            _ => {
                let edge = self.raster_edge(at);
                self.raster_calendar
                    .set(Some((self.regs.origin, key, at, edge)));
                edge
            }
        };
        #[cfg(any(debug_assertions, feature = "calendar-verify"))]
        assert_eq!(value, self.raster_edge(at), "raster calendar");
        value
    }

    /// The counter clocks before same-edge SH register effects (U-0202).
    pub fn raster_irq(&self, at: u64, encoder: &mut super::map::Encoder) -> Option<u8> {
        let phase = self.phase(at) % Self::LINE;
        if phase == Self::BLANK_TRANSITION {
            return Some(8);
        }
        if encoder.hen || !self.blank(at).1 {
            if phase == Self::HBLANK && encoder.hblank_start() {
                return Some(4);
            }
            if phase == 0 {
                encoder.hblank_end();
            }
        }
        None
    }

    pub fn latch_edge(&self, at: u64) -> u64 {
        if self.regs.line_mode == self.regs.mode && self.regs.line_shift == self.regs.shift {
            return u64::MAX;
        }
        let latch = Self::HBLANK + 668 * u64::from(top_time::MCLK_TICKS);
        at.saturating_add((latch + Self::LINE - self.phase(at) % Self::LINE) % Self::LINE)
    }

    pub fn calendar_latch_edge(&self, at: u64) -> u64 {
        if cfg!(feature = "calendar-reference") {
            return self.latch_edge(at);
        }
        // Equality of the actual and requested mode/shift is the only mode
        // dependency: when unequal, every rewrite still latches on this grid.
        let value =
            if self.regs.line_mode == self.regs.mode && self.regs.line_shift == self.regs.shift {
                u64::MAX
            } else {
                match self.latch_calendar.get() {
                    Some((origin, start, edge))
                        if origin == self.regs.origin && (start..=edge).contains(&at) =>
                    {
                        edge
                    }
                    _ => {
                        let edge = self.latch_edge(at);
                        self.latch_calendar.set(Some((self.regs.origin, at, edge)));
                        edge
                    }
                }
            };
        #[cfg(any(debug_assertions, feature = "calendar-verify"))]
        assert_eq!(value, self.latch_edge(at), "latch calendar");
        value
    }

    pub fn calendar_switch_edge(&self, at: u64) -> u64 {
        if cfg!(feature = "calendar-reference") {
            return self.switch_edge(at);
        }
        let key = self.active();
        let value = if self.regs.requested == self.regs.display {
            u64::MAX
        } else {
            match self.switch_calendar.get() {
                Some((origin, mode, start, edge))
                    if origin == self.regs.origin
                        && mode == key
                        && (start..=edge).contains(&at) =>
                {
                    edge
                }
                _ => {
                    let edge = self.switch_edge(at);
                    self.switch_calendar
                        .set(Some((self.regs.origin, key, at, edge)));
                    edge
                }
            }
        };
        #[cfg(any(debug_assertions, feature = "calendar-verify"))]
        assert_eq!(value, self.switch_edge(at), "switch calendar");
        value
    }

    pub fn invalidate_calendar(&self) {
        self.raster_calendar.set(None);
        self.latch_calendar.set(None);
        self.switch_calendar.set(None);
    }

    pub fn latch(&mut self) -> bool {
        self.regs.line_mode = self.regs.mode;
        self.regs.line_shift = self.regs.shift;
        let exchange =
            matches!(self.regs.line_mode & 3, 0) && self.regs.display != self.regs.requested;
        if exchange {
            self.vblank();
        }
        exchange
    }

    pub fn switch_edge(&self, at: u64) -> u64 {
        if self.regs.requested == self.regs.display {
            return u64::MAX;
        }
        let period = self.lines() * Self::LINE;
        let v = (self.active() - 1) * Self::LINE + Self::BLANK_TRANSITION;
        at.saturating_add((v + period - self.phase(at)) % period)
    }

    pub fn vblank(&mut self) {
        if self.regs.display != self.regs.requested {
            self.diagnostics.framebuffer_swap();
        }
        self.regs.display = self.regs.requested;
    }

    fn register(
        &mut self,
        req: &CycleReq,
        offset: u32,
        at: u64,
        observe: impl FnOnce(MarsFill),
    ) -> (u32, Option<AdapterObservation>) {
        use AdapterObservation::{VdpAccess, VdpTiming};
        let write = req.kind.is_write();
        let size = req.size as usize;
        let [_, _, hi, lo] = req.data.to_be_bytes();
        let data = u16::from_be_bytes([hi, lo]);
        let (hblank, vblank) = self.blank(at);
        let phase = self.phase(at) % Self::LINE;
        let busy = self.regs.fill.is_some();
        let regs = &mut self.regs;
        let port = offset & !1;
        if size == 1 && matches!(port, 6 | 8) {
            return (0, Some(AdapterObservation::VdpWidth));
        }
        let late = (Self::HBLANK + 608 * u64::from(top_time::MCLK_TICKS)
            ..=Self::HBLANK + 668 * u64::from(top_time::MCLK_TICKS))
            .contains(&phase);
        let mut observation = if write && (port == 0 || port == 2) && late {
            Some(AdapterObservation::VdpLatch)
        } else {
            (!regs.synced && !matches!((regs.mode | lo) & 3, 0))
                .then_some(AdapterObservation::VdpPhase)
        };
        if write && (size == 2 || offset & 1 != 0) {
            match port {
                0 => {
                    if (regs.mode ^ lo) & 64 != 0 && (!vblank || !self.pal) {
                        observation = Some(AdapterObservation::VdpPhase);
                    }
                    regs.mode = lo & 0xc3;
                }
                2 => regs.shift = data & 1 != 0,
                4 => regs.length = lo,
                6 => {
                    regs.start = data;
                    if let Some(fill) = &mut regs.fill {
                        fill.start_written = true;
                    }
                }
                8 => {
                    self.fill(data, at, observe);
                    return (req.data, Some(VdpTiming));
                }
                10 => {
                    regs.requested = data & 1 != 0;
                    if regs.display != regs.requested && (matches!(regs.line_mode & 3, 0) || vblank)
                    {
                        self.diagnostics.framebuffer_swap();
                        regs.display = regs.requested;
                        observation = Some(VdpTiming);
                    }
                }
                _ => unreachable!(),
            }
        }
        let word = match port {
            0 => u16::from(!self.pal) << 15 | u16::from(regs.mode),
            2 => u16::from(regs.shift),
            4 => u16::from(regs.length),
            6 => regs.start,
            8 => regs.data,
            10 => {
                let pen = regs.line_mode & 1 == 0
                    || vblank
                    || (hblank && phase >= Self::HBLANK + 24 * u64::from(top_time::MCLK_TICKS));
                if !write {
                    observation = Some(VdpAccess);
                }
                u16::from(vblank) << 15
                    | u16::from(hblank) << 14
                    | u16::from(pen) << 13
                    | u16::from(busy) << 1
                    | u16::from(regs.display)
            }
            _ => unreachable!(),
        };
        let value = if write {
            req.data
        } else if size == 2 {
            u32::from(word)
        } else {
            u32::from(word.to_be_bytes()[(offset & 1) as usize])
        };
        (value, observation)
    }

    /// Resolve accepted lanes with the same owner, draw page and zero
    /// suppression as `access` and `write_page`, before a later display swap.
    pub(crate) fn debug_lanes(
        &self,
        req: &CycleReq,
        fm: bool,
    ) -> Option<[top_bus::observe::MdCartByte; 2]> {
        use top_bus::observe::{MdCartByte as Byte, mars};
        let sh = req.master >= 3;
        let port = Port::decode(req.addr, sh)?;
        let write = req.kind.is_write();
        let miss = if write {
            Byte::IgnoredWrite
        } else {
            Byte::Unbacked
        };
        if sh != fm {
            return Some([miss; 2]);
        }
        match port {
            Port::Palette(offset) if req.size == Size::Word => {
                Some([0, 1].map(|i| Byte::Storage(mars::PALETTE, offset + i)))
            }
            Port::Page(offset) => {
                let page = mars::PAGE[usize::from(!self.regs.display)];
                let byte = req.size == Size::Byte;
                let data = req.data.to_be_bytes();
                Some([0_u8, 1].map(|i| {
                    let lane = usize::from(i) + 2 + usize::from(byte);
                    if lane >= 4 || write && (byte || offset >= 0x2_0000) && data[lane] == 0 {
                        miss
                    } else {
                        Byte::Storage(page, (offset + u32::from(i)) & 0x1_ffff)
                    }
                }))
            }
            Port::Register(_) => None,
            Port::Palette(_) => Some([miss; 2]),
        }
    }

    pub(super) fn page_engaged(&self) -> bool {
        self.regs.fill.is_some()
            || self.regs.line_mode & 3 != 0 && self.regs.requested != self.regs.display
    }
    pub(super) fn cooperative_finish_fill(&mut self) {
        self.regs.fill = None;
    }
    pub(super) fn cooperative_access(&mut self, req: &CycleReq, fm: bool, at: u64) -> u32 {
        let sh = req.master >= 3;
        let port = Port::decode(req.addr, sh);
        // The access sweep reads the selected page while MD owns draw RAM.
        // An SH palette beat has already passed the ownership check before
        // entering the active-display wait. Never revoke a paid access.
        if sh && !req.kind.is_write() && matches!(port, Some(Port::Register(10 | 11))) {
            return self.register(req, req.addr & 15, at, |_| {}).0;
        }
        let fm = fm || sh && matches!(port, Some(Port::Palette(_)));
        if sh != fm {
            return if req.kind.is_write() { req.data } else { 0 };
        }
        if let Some(Port::Page(offset)) = port {
            if self.regs.fill.is_some()
                || self.regs.line_mode & 3 != 0 && self.regs.requested != self.regs.display
            {
                return 0;
            }
            if req.kind.is_write() {
                Self::write_page(
                    &mut self.pages[usize::from(!self.regs.display)],
                    offset,
                    u16::try_from(req.data & 0xffff).unwrap(),
                    req.size == Size::Byte,
                );
                return req.data;
            }
        }
        let fill = matches!(port, Some(Port::Register(8))) && req.kind.is_write();
        if fill && self.regs.fill.is_some() {
            return req.data;
        }
        let result = self.access(req, fm, at).0;
        if fill && let Some(f) = self.regs.fill {
            self.commit_fill(f, u64::from(f.length) + 1, at, |_| {});
        }
        result
    }
    pub fn access(
        &mut self,
        req: &CycleReq,
        fm: bool,
        at: u64,
    ) -> (u32, Option<AdapterObservation>) {
        self.access_with_fills(req, fm, at, |_| {})
    }

    pub(super) fn access_with_fills(
        &mut self,
        req: &CycleReq,
        fm: bool,
        at: u64,
        observe: impl FnOnce(MarsFill),
    ) -> (u32, Option<AdapterObservation>) {
        use AdapterObservation::{VdpAccess, VdpTiming};
        let sh = usize::from(req.master) >= super::M_MASTERS;
        let write = req.kind.is_write();
        let size = req.size as usize;
        let [_, _, hi, lo] = req.data.to_be_bytes();
        let data = u16::from_be_bytes([hi, lo]);
        if fm != sh {
            return (
                if write { req.data } else { 0 },
                (!write).then_some(VdpAccess),
            );
        }
        let (_, vblank) = self.blank(at);
        let busy = self.regs.fill.is_some();
        let phase = self.phase(at) % Self::LINE;
        let port = Port::decode(req.addr, sh).expect("VDP select");
        if write && !matches!(port, Port::Page(_)) {
            self.capture_until(at);
        }
        match port {
            Port::Page(offset) => {
                let addr = (offset & 0x1_ffff) as usize;
                if write {
                    debug_assert_ne!(req.size, Size::Long);
                    self.page_write(sh, at, offset, data, size == 1);
                    (req.data, (sh || busy).then_some(VdpTiming))
                } else {
                    let page = &self.pages[usize::from(!self.regs.display)];
                    let value = page.bytes()[addr..addr + size]
                        .iter()
                        .fold(0, |v, &b| (v << 8) | u32::from(b));
                    (value, busy.then_some(VdpTiming))
                }
            }
            Port::Palette(offset) if req.size == Size::Word => {
                let addr = offset as usize;
                if write {
                    assert!(self.cram.write(addr, &req.data.to_be_bytes()[2..]));
                }
                (
                    u32::from(u16::from_be_bytes(
                        self.cram.bytes()[addr..addr + 2].try_into().unwrap(),
                    )),
                    (self.regs.line_mode & 1 != 0
                        && !vblank
                        && Self::LINE - phase <= 54 * u64::from(top_time::MCLK_TICKS))
                    .then_some(VdpAccess),
                )
            }
            Port::Register(offset) if size <= 2 => self.register(req, offset, at, observe),
            _ => (0, Some(AdapterObservation::VdpWidth)),
        }
    }
}

#[derive(Clone, Copy)]
#[allow(clippy::struct_excessive_bools)] // Independent board latches, copied without side effects.
pub struct VdpView {
    pub fill: Option<FillView>,
    pub queue: [Option<BufferedView>; 4],
    pub half: Option<(u64, u16)>,
    pub mode: u8,
    pub line_mode: u8,
    pub line_shift: bool,
    pub shift: bool,
    pub length: u8,
    pub start: u16,
    pub data: u16,
    pub display: bool,
    pub requested: bool,
    pub origin: u64,
    pub synced: bool,
}
impl Registers {
    pub(super) fn inspect(&self) -> VdpView {
        VdpView {
            fill: self.fill.map(Fill::inspect),
            queue: self.queue.map(|w| w.map(Buffered::inspect)),
            half: self.half.map(|h| (h.at, h.data)),
            mode: self.mode,
            line_mode: self.line_mode,
            line_shift: self.line_shift,
            shift: self.shift,
            length: self.length,
            start: self.start,
            data: self.data,
            display: self.display,
            requested: self.requested,
            origin: self.origin,
            synced: self.synced,
        }
    }
}

#[derive(Clone, Copy)]
pub struct FillView {
    pub end: u64,
    pub start: u16,
    pub data: u16,
    pub length: u8,
    pub page: bool,
    pub start_written: bool,
}
impl Fill {
    fn inspect(self) -> FillView {
        FillView {
            end: self.end,
            start: self.start,
            data: self.data,
            length: self.length,
            page: self.page,
            start_written: self.start_written,
        }
    }
}

#[derive(Clone, Copy)]
pub struct BufferedView {
    pub at: u64,
    pub page: bool,
    pub offset: u32,
    pub data: u16,
    pub byte: bool,
}
impl Buffered {
    fn inspect(self) -> BufferedView {
        BufferedView {
            at: self.at,
            page: self.page,
            offset: self.offset,
            data: self.data,
            byte: self.byte,
        }
    }
}

#[cfg(test)]
mod calendar_tests {
    use super::*;

    #[test]
    fn replacement_reports_the_committed_prefix_then_the_new_fill() {
        let mut video = Video::new(false);
        let write = |data| CycleReq {
            master: 0,
            addr: 0xa1_5188,
            kind: top_bus::CycleKind::Write,
            size: Size::Word,
            data,
            ..CycleReq::default()
        };
        video.regs.start = 0xff;
        video.regs.length = 3;
        video.access_with_fills(&write(0x2222), false, 0, |_| panic!("no previous fill"));
        let at = 13 * u64::from(top_time::SH2_TICKS);
        let mut receipt = None;
        video.access_with_fills(&write(0x3333), false, at, |event| {
            receipt = Some(event);
        });
        assert_eq!(
            receipt,
            Some(MarsFill {
                at,
                page: true,
                start: 0xff,
                words: 2,
                data: 0x2222,
            })
        );
        assert_eq!(&video.pages[1].bytes()[0x1fe..0x200], &[0x22, 0x22]);
        assert_eq!(&video.pages[1].bytes()[..4], &[0x22, 0x22, 0, 0]);
        let end = video.fill_edge();
        video.finish_fill_with(|event| {
            receipt = Some(event);
        });
        assert_eq!(
            receipt,
            Some(MarsFill {
                at: end,
                page: true,
                start: 1,
                words: 4,
                data: 0x3333,
            })
        );
        assert_eq!(&video.pages[1].bytes()[2..10], &[0x33; 8]);
    }

    #[test]
    fn inclusive_video_calendar_matches_each_tick_and_rewrites() {
        for pal in [false, true] {
            let mut video = Video::new(pal);
            for mode in [0, 1, 64] {
                for origin in [0, 1, Video::LINE - 1, Video::LINE + 13] {
                    video.regs.origin = origin;
                    video.regs.mode = mode;
                    video.regs.line_mode = mode ^ 1;
                    video.regs.display = false;
                    video.regs.requested = true;
                    // Include both 224- and 240-line vertical edges on PAL,
                    // plus each horizontal edge and the origin/field wrap.
                    let begin = (video.active() - 1) * Video::LINE;
                    for at in (begin..begin + 2 * Video::LINE).chain((0..2 * Video::LINE).rev()) {
                        assert_eq!(video.calendar_raster_edge(at), video.raster_edge(at));
                        assert_eq!(video.calendar_latch_edge(at), video.latch_edge(at));
                        assert_eq!(video.calendar_switch_edge(at), video.switch_edge(at));
                    }
                    video.latch(); // removes current minimum
                    video.vblank();
                    assert_eq!(video.calendar_latch_edge(begin), u64::MAX);
                    assert_eq!(video.calendar_switch_edge(begin), u64::MAX);
                    video.regs.origin = begin; // insert earlier same-edge event
                    assert_eq!(video.calendar_raster_edge(begin), begin);
                }
            }
        }
    }

    #[cfg(all(
        not(feature = "calendar-reference"),
        any(debug_assertions, feature = "calendar-verify")
    ))]
    #[test]
    #[should_panic(expected = "raster calendar")]
    fn raster_mutant_omits_origin_dependency() {
        let mut video = Video::new(false);
        let old = video.calendar_raster_edge(3);
        video.regs.origin = 3;
        // Pretend the old interval was valid after the origin rewrite.
        video.raster_calendar.set(Some((3, video.active(), 3, old)));
        video.calendar_raster_edge(3);
    }

    #[cfg(all(
        not(feature = "calendar-reference"),
        any(debug_assertions, feature = "calendar-verify")
    ))]
    #[test]
    #[should_panic(expected = "latch calendar")]
    fn latch_mutant_omits_origin_dependency() {
        let mut video = Video::new(false);
        video.regs.mode = 1;
        let old = video.calendar_latch_edge(3);
        video.regs.origin = 3;
        video.latch_calendar.set(Some((3, 3, old)));
        video.calendar_latch_edge(3);
    }

    #[cfg(all(
        not(feature = "calendar-reference"),
        any(debug_assertions, feature = "calendar-verify")
    ))]
    #[test]
    #[should_panic(expected = "switch calendar")]
    fn switch_mutant_omits_mode_dependency() {
        let mut video = Video::new(true);
        video.regs.requested = true;
        let old = video.calendar_switch_edge(3);
        video.regs.mode = 64;
        video.switch_calendar.set(Some((0, video.active(), 3, old)));
        video.calendar_switch_edge(3);
    }
}
