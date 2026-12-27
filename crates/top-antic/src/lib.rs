// SPDX-License-Identifier: MPL-2.0
//! # ANTIC — Atari Alphanumeric Television Interface Controller (C012296, C014887, C021697, C021698)
//!
//! **Used in** Atari 5200 four-port and two-port boards (NTSC C012296), and
//! Atari 400/800 and XL/XE computers with NTSC or PAL ANTIC. \[2]\[9]\[11]
//!
//! ## Overview
//!
//! Board decoding, RAM wiring, peripheral inputs and GTIA color/sprite
//! generation belong to the host. The chip receives the color clock, divides
//! it by two for the machine cycle, arbitrates the CPU bus, refreshes DRAM,
//! interprets a display list and delivers playfield symbols, timing and
//! player/missile bytes to CTIA/GTIA.
//! The console and signal roles are official. Detailed timing is single-source
//! unless otherwise marked. \[1, pp. 59–62]\[2]\[3]
//!
//! ## Register / port map
//!
//! At $D400–$D4FF, decode bits 3:0. Undefined reads and reads of write-only
//! registers return $FF. Ignore writes without a write function. The following
//! table applies to CPU accesses. \[1, pp. 60, 457–468]\[3]\[5]\[8]\[9]
//!
//! ```text
//! Offset  Read             Write         Significant bits or action
//! 0       FF               DMACTL        5 DL DMA, 4 P/M one-line, 3 player,
//!                                        2 missile, 1:0 playfield width
//! 1       FF               CHACTL        2 reflect, 1 invert, 0 blank
//! 2,3     FF               DLISTL/H      16-bit list pointer, low then high
//! 4       FF               HSCROL        3:0 horizontal delay (color clocks)
//! 5       FF               VSCROL        3:0 vertical scroll row index
//! 6       FF               ignored
//! 7       FF               PMBASE        7:2 retained, see alignment below
//! 8       FF               ignored
//! 9       FF               CHBASE        7:1 retained for address generation
//! A       FF               WSYNC         strobe, any value
//! B       VCOUNT           ignored       vertical counter bits 8:1
//! C,D     PENH/PENV        ignored       latched beam position
//! E       FF               NMIEN         7 DLI, 6 VBI
//! F       NMIST            NMIRES        read 7 DLI, 6 VBI, 5 RNMI, 4:0 ones
//!                                        write any value to clear status
//! ```
//!
//! ## Behaviour and quirks
//!
//! ### 1. Coordinates, frame and bus phases
//!
//! Use zero-based machine cycle `c=0…113` and physical scan line `y`. Each
//! cycle is two color clocks, or four high-resolution dots. NTSC uses
//! 14.31818 MHz master ÷ 8 (about 1.789773 MHz), 262 lines, 29,868 cycles.
//! PAL uses 14.18757 MHz ÷ 8 (about 1.773447 MHz), 312 lines, 35,568 cycles.
//! Display list and P/M DMA are eligible on lines 8–247 inclusive. On entry
//! to (248,0), end the presented frame and stop visible DMA before that slot.
//! Successive presentation cuts are one whole field apart. The physical beam
//! still finishes the remaining lines and wraps to (0,0) separately. Neither
//! event resets DLIST or ends execution of the CPU. VBI timing is in §8.
//! Confidence: single-source (Altirra), consensus on line 248 as the start
//! of VBLANK. \[1, pp. 61, 69, 74–75]\[3]\[8]\[9]
//!
//! Use ANTIC's pre-CPU phase to determine ownership, latch timing signals
//! and perform special reads. A real DMA or refresh slot consumes one whole
//! CPU cycle, including a pending SALLY write or dummy cycle. The CPU retries
//! its pending microcycle when granted the bus. WSYNC instead holds RDY (see
//! §8). On a CPU-owned slot, run the CPU transfer and commit any register
//! write before sampling the virtual playfield data bus. Apply queued CHBASE
//! updates due on the cycle before its fetch. Real playfield reads complete
//! in the post-CPU phase, when the CPU has been withheld. Peripheral clocks
//! advance once on every slot. This order is the Altirra transaction model. The
//! electrical phase and setup timing are tracked by U-1911. \[1, pp. 44–45,
//! 77–78, 97]\[4]\[5]\[6]
//!
//! ### 2. Mode lines, display-list DMA and vertical scrolling
//!
//! The low nibble selects the mode. Bit 7 requests DLI at the beginning of
//! the last physical scan line of the mode line. For modes 2–F, bits 6, 5 and
//! 4 request LMS, vertical scroll and horizontal scroll respectively. Mode 0
//! has no playfield, and bits 6:4 encode height minus one (1–8 scan lines).
//! Mode 1 also displays blank, normally one line, ignores bits 5:4 and always
//! takes an address operand. Bit 6 selects JVB rather than JMP. Both blank
//! modes participate as vertical-scroll-off instructions. \[1, pp. 66–74]\[3]
//!
//! At c0, snapshot DLIST and DMACTL bit 5 for the opcode. At c1 on a new
//! mode line with the list running, fetch the opcode using that snapshot
//! when enabled. In all list reads, increment only the pointer's low ten
//! bits. Thus from DLIST=$07FF an LMS reads its opcode at $07FF, low byte at
//! $0400 and high byte at $0401, leaving DLIST=$0402. DLIST writes update
//! their byte of the live pointer. A write at c0 leaves the latched opcode
//! address alone but changes the live pointer used by the increment and
//! subsequent operand reads. \[1, pp. 66–69, 87]\[3]\[5]
//!
//! If the opcode calls for an operand, c6 reads its low byte and c7 its high
//! byte. Gate each operand slot separately using DMACTL bit 5 in effect at
//! the start of that slot. If only c7 runs, it combines the high byte with
//! the last latched operand low byte (initially $00). If c7 does not run,
//! no 16-bit load is committed. LMS sets the memory-scan counter. JMP and JVB set the full
//! DLIST pointer. A vertically extended JMP reads another low/high pair on
//! each continuation scan line, from the pointer installed by the preceding
//! pair. JVB stops list reads on completion, retaining the target pointer
//! and replaying blank with the DLI request intact. A vertically extended
//! JVB finishes its first stretched interval before the one-line replays.
//! $C1 can therefore raise a DLI on every replay line through line 247.
//! \[1, pp. 67–69, 75, 87]\[3]
//!
//! Clearing only DMACTL bit 5 suppresses list bus reads, leaving the active
//! mode line in progress. At the next mode-line boundary it reuses the IR,
//! including DLI, and starts another mode line. Playfield width and P/M have
//! independent gates. Operand qualification can therefore see a retained
//! LMS/JMP IR if bit 5 returns after the opcode deadline but before c6/c7.
//! On (248,0), cancel operands and clear the abnormal clock. At (248,7)
//! retain the preceding scroll context and clear the active instruction
//! except for vertical-scroll history. At (8,1) of the next field, reopen
//! list execution at the live DLIST pointer and begin a new mode line. No
//! DLI is generated for a mode line truncated before its last row by line
//! 248. Confidence is single-source (Altirra). Atari800 suppresses replay DLI
//! and MAME blanks when bit 5 is clear. \[1, p. 69]\[3]\[8]\[9]
//!
//! The four-bit row counter advances once per physical scan line, modulo
//! 16, across the mode line. For each new mode line use the following rules.
//!
//! | Previous VS | New VS | First row | Last row comparison |
//! |-------------|--------|-----------|---------------------|
//! | 0 | 0 | 0 | normal height minus 1 |
//! | 0 | 1 | VSCROL sampled at c1 | normal height minus 1 |
//! | 1 | 1 | 0 | normal height minus 1 |
//! | 1 | 0 | 0 | VSCROL, with independent early and late samples |
//!
//! Count both the first row and the matching last row, including when
//! those are the same.
//! The first physical line always qualifies for name/bitmap DMA, even
//! when its initial row is nonzero. On the VS 1→0 line, sample VSCROL at
//! c6 for the c7 DLI comparison and at c109 for the end-of-line decision.
//! Altirra uses the late comparator at c112 for early DMA preparation and
//! again at the next c1 to decide whether to advance the row or begin an
//! instruction. On a continued mode line a c0 VSCROL write does not revise
//! the preceding late sample. VSCROL can therefore make the DLI fire on a
//! line whose successor still belongs to the same mode line, or end a mode
//! line without a DLI. Scrolling can span modes and the vertical blank.
//! Confidence: single-source (Altirra) for individual samples.
//! \[1, pp. 69, 72–76]\[3]\[5]
//!
//! Consecutive mode 2 instructions with VS=1,1,0 after VS=0 and
//! constant VSCROL=3 give rows 3–7, 0–7, 0–3. With mode F and VSCROL=13 at
//! entry, the first mode line runs rows 13,14,15,0, with bitmap DMA only on
//! row 13. On exit, VSCROL=3 yields rows 0,1,2,3. A write at or after c109
//! on an exit line can leave that line's late decision intact and still
//! set up the next entry by c0. Dynamic VSCROL can prolong an ending mode
//! line beyond 16 physical lines by repeatedly missing equality. \[1,
//! pp. 72–76]\[3]\[5]
//!
//! ### 3. Complete steady-state DMA map
//!
//! Build one slot record for each c=0…113. The composition below is exhaustive
//! for stable registers with an ordinary DMA clock, including disabled widths,
//! continuation rows, all HSCROL values, all P/M settings, and blank lines.
//! §6 changes the phase generator for register writes and residual phases.
//! A slot not claimed by real DMA or refresh is available to the CPU unless
//! WSYNC holds it. Confidence: single-source (Altirra) for individual slots.
//! \[1, pp. 79, 86–97]\[3]\[4]\[5]\[7]
//!
//! | IR mode | Height | Period P in cycles | Stream on first scan | Later scans | Output per pixel |
//! |---------|-------:|-------------------:|----------------------|-------------|------------------|
//! | 0, 1 | 1–8, 1 | — | none | none | background |
//! | 2 | 8 | 2 | name + glyph | glyph | 1 bit per half color clock |
//! | 3 | 10 | 2 | name + glyph | glyph | 1 bit per half color clock |
//! | 4 | 8 | 2 | name + glyph | glyph | 2 bits per color clock |
//! | 5 | 16 | 2 | name + glyph | glyph | 2 bits per color clock |
//! | 6 | 8 | 4 | name + glyph | glyph | 1 bit per color clock |
//! | 7 | 16 | 4 | name + glyph | glyph | 1 bit per color clock |
//! | 8 | 8 | 8 | bitmap | buffered | 2 bits per 4 color clocks |
//! | 9 | 4 | 8 | bitmap | buffered | 1 bit per 2 color clocks |
//! | A | 4 | 4 | bitmap | buffered | 2 bits per 2 color clocks |
//! | B | 2 | 4 | bitmap | buffered | 1 bit per color clock |
//! | C | 1 | 4 | bitmap | buffered | 1 bit per color clock |
//! | D | 2 | 2 | bitmap | buffered | 2 bits per color clock |
//! | E | 1 | 2 | bitmap | buffered | 2 bits per color clock |
//! | F | 1 | 2 | bitmap | buffered | 1 bit per half color clock |
//!
//! Choose fetch width from DMACTL bits 1:0. Zero produces no steady-state
//! playfield slots. Values 1, 2 and 3 select narrow, normal and wide. If
//! the mode line has HS set, widen the fetch by one tier, saturating at wide,
//! even for HSCROL=0. Use `s=0` without HS and `s=HSCROL div 2` with HS.
//! The low bit delays output by one color clock and never moves a DMA slot.
//!
//! | Fetch width | Base A | Window L | Bytes at P=2 / P=4 / P=8 |
//! |-------------|-------:|---------:|-------------------------:|
//! | Narrow | 26 | 64 | 32 / 16 / 8 |
//! | Normal | 18 | 80 | 40 / 20 / 10 |
//! | Wide | 10 | 96 | 48 / 24 / 12 |
//!
//! For each index `i=0…L/P−1`, the clock's nominal pulse is
//! `A+s+P×i`. Schedule a name read at that pulse, a bitmap read two cycles
//! later, or a glyph read three cycles later, according to the stream
//! columns above. The exclusive end for each tap is its first cycle plus
//! L. Count both real and virtual reads toward L/P. Outside the visible
//! lines, the regular playfield has no reads. Continuation bitmap lines
//! run the clock for buffer replay without external reads. The P/M
//! resolution, row number, DLI bit and LMS operands do not shift these
//! slots. The regular position cut is c105 inclusive: all scheduled
//! playfield requests c106…113 are virtual. A tap at c114 is carried into
//! the next line's c0 as virtual. Early abnormal cases are in §6.
//!
//! The special slots combine independently with the playfield table.
//!
//! | Cycle | Real read condition | Destination |
//! |------:|---------------------|-------------|
//! | 0 | visible and DMACTL bit 2 or 3 (plus late-disable case) | missiles |
//! | 1 | visible, running list, new mode line, opcode enable latched at c0 | IR |
//! | 2, 3, 4, 5 | visible and DMACTL bit 3 | players 0, 1, 2, 3 |
//! | 6, 7 | visible, pending operand and DMACTL bit 5 at slot | operand low, high |
//! | 25,29,33,37,41,45,49,53,57 | refresh requests on every line | DRAM |
//!
//! Each refresh request uses the first cycle without real DMA in its
//! four-cycle group. Drop an unserved request when the next request arrives
//! (one pending request at a time). For the final request at 57, find the
//! first cycle without real DMA up through 106 inclusive. Virtual DMA does
//! not occupy the bus and can sample during refresh. Refresh uses neither a
//! CPU read nor a normal address-decoded DMA read and exposes the board's
//! undriven-bus value. The physical DRAM row counter increments on executed
//! refresh cycles. The emulation models ownership and bus state, with no RAM
//! decay and no visible refresh address until board evidence supports one
//! (U-1908). Altirra's 5200 profile uses the floating value, while boards with
//! pull-ups may provide $FF. \[1, pp. 29–30, 87–88]\[4]\[6]\[7]
//!
//! ### 4. Data and addresses for each slot
//!
//! A name or bitmap read uses the current memory-scan address, increments
//! only its low 12 bits, and writes the next entry of the 48-byte line
//! buffer. LMS can replace all 16 bits. A first-line transfer starting at
//! $2FFF therefore uses $2FFF, $2000, $2001, … . Virtual name/bitmap
//! requests advance identically. Reset the per-line buffer cursors for
//! each physical line and preserve contents across lines, blank, JVB and
//! vertical blank. Unwritten buffer entries retain their prior value.
//! Names are replayed on later rows, and glyph reads never advance the
//! memory-scan address. Bitmap continuation rows can replay the buffer with
//! different display width or horizontal delay without a new memory read.
//! \[1, pp. 66–67, 79–80, 87–88]\[3]\[4]
//!
//! The glyph address adds eight times the masked name and the font row
//! to the aligned CHBASE.
//! In modes 2–5 the base is (CHBASE & $FC) shifted left eight and the name
//! mask is $7F. In 6–7 use (CHBASE & $FE) shifted left eight and mask $3F.
//! The font row is row & 7 in 2–4 and 6, or row div 2 in 5 and 7. XOR the
//! resulting row with 7 when CHACTL bit 2 is set. A CHBASE write at c takes
//! effect at c+2 (with line carry). CHACTL affects future fetch/decode from
//! the CPU write. Every glyph slot still occurs on doubled rows and rows
//! subsequently blanked by character attributes. \[1, pp. 63–65, 463]\[4]\[5]
//!
//! Shift bytes most significant bit first. For modes 2/3, a one selects
//! PF1 luminance in the PF2 hue, a zero selects PF2 luminance. In mode 3,
//! for masked names $60–7F zero glyph data on rows 0–1. For other names
//! zero it on rows 8–9. Mode 2 has the same 8–9 rule when those rows are
//! reached by scrolling, while 0–1 display normally. Rows 10–15 use font
//! rows 2–7. In 2/3, for names with bit 7 set, CHACTL bit 0 zeroes the
//! glyph and bit 1 inverts after blanking. Together they yield solid ones. Apply
//! descender blanking by unreflected line row. Modes 4/5 map bit pairs
//! 00/01/10/11 to background/PF0/PF1/PF2 and substitute PF3 for PF2 when
//! name bit 7 is set. In modes 6/7 name bits 7:6 select PF0–PF3 for a one,
//! and a zero is background. In bitmaps, 8/A/D/E use the four pair codes
//! as above with PF2 for 11, 9/B/C use background/PF0, and F emits the
//! high-resolution bit stream like 2/3. GTIA can reinterpret adjacent
//! high-resolution data. Odd HSCROL delays without moving its pairing.
//! Confidence: single-source (Altirra). \[1, pp. 62–65, 70–71, 73–74]\[3]
//!
//! Character data starts shifting at name time +6 (glyph time +3), bitmap
//! at bitmap time +4. Clip output in ANTIC machine-cycle beam coordinates
//! to [32,96) narrow and [24,104) normal. The wide aperture starts at
//! c22 (color clock 44) and ends before c111 (color clock 222), after
//! the GTIA blanking limit is applied.
//! Wide horizontally scrolled lines can show a few clocks of bus data at
//! the right edge when their scheduled playfield reads fall after the real
//! DMA cutoff. Those virtual samples can still reach GTIA before clock 222
//! and contribute to collisions. Confidence: single-source (Altirra).
//! \[1, pp. 69–70]
//! Odd HSCROL adds one color clock before clipping. Width zero sends
//! background. A missed playfield start with display width still enabled
//! gives zero playfield data, including the zero-symbol hires luminance.
//! If line 247 ends in mode 2, 3 or F, carry the hires blanking condition
//! into GTIA. With a nonzero playfield width during vertical blank, Altirra
//! can pass playfield and sprite activity within the aperture and can
//! disturb vertical sync. Preserve the raster cut independently (U-1913).
//! \[1, pp. 62, 69–71, 88–89]\[3]\[5]\[10]
//!
//! For player/missile DMA, use physical y, not mode row or VCOUNT's early
//! readback. With DMACTL bit 4 set, use base (PMBASE & $F8) shifted left
//! eight, section length $100, row y. With bit 4 clear, use base
//! (PMBASE & $FC) shifted left eight, section length $80, row y div 2.
//! The address is base + section×length + row, using section 3 for the
//! packed missiles and 4+i for player i. Both resolutions do the same
//! reads on every eligible line. A CPU store between adjacent two-line
//! reads can give different bytes. Missile pairs are bits 2i+1:2i,
//! player bits shift out high first. Supply the line parity to GTIA. GRACTL and
//! VDELAY gate its loads independently of ANTIC bus ownership.
//! P/M and operand reads take the live address controls at each slot,
//! except for the explicit opcode and late-missile latches. \[1, pp. 86–87,
//! 147–149, 462]\[3]\[5]
//!
//! ### 5. Virtual and phantom samples
//!
//! A virtual name or bitmap slot samples the bus into the line buffer. A virtual
//! glyph slot samples into the glyph stream and consumes the
//! corresponding name position. The CPU can execute on this slot. If a
//! refresh owns the slot, use the board's refresh bus value (see §3).
//! Otherwise use the current CPU read/write value, the held WSYNC read,
//! or the latest bus value when nothing drives it. A real special DMA
//! read concurrent with a virtual consumer supplies that byte. Keep all
//! cursor and memory-scan effects even for clipped pixels. If DMACTL
//! width goes to zero after start, ordinary running requests become
//! virtual. If the playfield never started, the slot map has no playfield requests.
//! While disabled, display only background. See U-1907 for the manual's
//! conflicting description of what is retained in the buffer and U-1910
//! for the held-read approximation. \[1, pp. 77–81, 87–89]\[3]\[4]\[5]\[6]
//!
//! Phantom P/M loads concern GTIA sampling, with no extra ANTIC reads and
//! no extra CPU stalls. Use this table for stable DMACTL on visible lines. Each
//! player's sample is the value on the bus at the indicated cycle.
//!
//! | Player bit | Missile bit | c0 | Player byte sources |
//! |------------|-------------|----|---------------------|
//! | 1 | either | real missile | real reads c2,c3,c4,c5 |
//! | 0 | 1 | real missile | bus at c2,c3,c4,c5 |
//! | 0 | 0 | none | if IR read at c1, its byte is missile data and c3,c4,c5,c6 supply players |
//! | 0 | 0, no IR read | none | no phantom P/M load |
//!
//! For a live change, Altirra qualifies the no-P/M case from DMACTL at
//! line entry (bit 5 set and bits 3:2 clear), then requires an actual IR
//! fetch. A real missile at c0 with bit 3 clear arms unshifted phantom
//! players. Each real player read takes precedence at its slot. In the
//! pre-CPU phase a phantom player uses the preceding slot's bus before
//! the next transaction. Shifted samples are delivered in c4–7, unshifted
//! in c3–6. On c6/c7 this happens before the operand read, so player 3 in
//! the shifted case can see the LMS/JMP low operand from c6. GTIA can
//! ignore any of these samples under GRACTL or VDELAY. U-1909 covers the
//! live-enable edges and shifted sampling. \[1, pp. 86–87, 147–149]\[3]\[6]
//!
//! ### 6. Live changes and abnormal DMA
//!
//! Preserve committed slots, buffers and pointer increments before
//! recalculating the unexecuted suffix. Separate the display aperture,
//! physical bus cutoff and virtual start/stop edges. Changes to DMACTL
//! width, to HSCROL bits 3:1 on a scrolled line, to the IR or first-scan
//! flag, and to carried clock phases can change the playfield suffix.
//! Changes to P/M enable/resolution, DLIST enable, operand state and
//! region can change special slots or addresses. Evaluate those slots
//! independently. HSCROL bit 0 changes display phase only, and writes to
//! CHBASE, CHACTL and PMBASE change address/decode, with the latency above.
//! Invalidate a cached suffix when its inputs change even on an internally
//! replayed bitmap line, because the clock can survive into the next line.
//! \[1, pp. 70–71, 79–86]\[3]\[5]
//!
//! `prepare_suffix` memoizes the result of `playfield_slot` and refresh
//! placement. In addition to the complete schedule key, a reused suffix
//! must begin at the same cycle with the same pending refresh. Only the
//! unexecuted slots are copied. The cache holds no addresses or bus bytes
//! and is dispensable at every cut.
//!
//! **Start and stop latches (Altirra 4.40).** Let S be the name start
//! A+s, or the bitmap start A+s+2, and E=S+L. When testing old edges at a
//! write, the old start becomes fixed at c=S−1 for text or S−3 for bitmap. The old
//! virtual end becomes fixed at c=E−1 or E−3 respectively. These
//! are the same machine cycles in either mode class: 25/17/9 for
//! narrow/normal/wide start, and 89/97/105 for stop, plus s. Capture
//! crossed old edges before applying the new width or scroll. Preserve
//! the already latched edges even if the new value is disabled. Compare
//! a prospective new S against c: if the previous start has not latched,
//! text must satisfy c ≤ max(10,S−2), bitmap c ≤ max(10,S−4). Without a
//! qualifying new start, a previous start latch or a continuing abnormal
//! phase, the line has no playfield requests. The early-cycle allowance is
//! specific to Altirra. Bus ownership still determines when CPU writes execute.
//! \[5] See U-1906 for the one-cycle stop disagreement with the manual.
//!
//! A width change that moves an unlatched stop later extends the pulse
//! train. For example, on an unscrolled mode E line, start narrow
//! and switch to normal with a CPU write at c51. The bitmap slots now
//! run c28–98 stride 2, advancing the scan counter by 36. The change
//! retains the original start and uses the new exclusive end c100. If a
//! replacement stop moves into the past, Altirra's suffix
//! calculation uses the replacement end and phase, preserving completed
//! slots. Display clipping is independent of this calculation.
//! A disable before the stop has latched removes the configured stop for
//! carry purposes (the rest of this line has only virtual playfield data).
//! At a new line reset the edge latches. An already latched edge is
//! immutable for that scan, even if apparent output width changes at
//! once. Refresh is recalculated from real slot occupancy. Apply only
//! future slots when the table changes (U-1912). \[3]\[5]\[7]
//!
//! **Pulse phases.** In the common path `A+s` starts a single periodic
//! phase and `A+s+L` clears the same phase. For abnormal DMA retain all
//! phases, indexed by cycle modulo the mode's period P. Up to S−tap use
//! the carried phases, then include the new start phase. Starting at the
//! exclusive stop edge remove the phase matching that edge, leaving the
//! others live. Apply tap delays 0/2/3 (name/bitmap/glyph) to both the
//! phase and the window boundaries. Moving the stop by a nonmultiple of
//! P leaves the starting phase in circulation. An aligned change may
//! change pitch without leaking the phase. If the width is disabled, use
//! virtual requests for a running clock. Retain its start phase into the
//! next line if no end was captured. A blank/jump opcode and entry into
//! vertical blank clear the phases. Over a 114-cycle line a surviving
//! phase p becomes (p−114) mod P. \[1, pp. 81–86]\[3]\[5]
//!
//! The physical model uses an eight-stage ring with recirculation at
//! 2, 4 or 8 clocks. Shorter periods leave a tail that can be recaptured
//! by changing the mode to 8 or 9. In Altirra, when entering a faster
//! mode, retain phases in the first P positions of the eight-phase image
//! and repeat those across the eight positions. When entering 8/9,
//! add the retained late pulses from the preceding line. For an otherwise
//! ordinary wide fetch, HSCROL 10/11 produces added phases {3}, 12/13 {4},
//! and 14/15 {3,5} on a fast preceding line. For a medium preceding line,
//! only HSCROL 14/15 qualifies, adding {3}. These are name-tap phases
//! (the bitmap tap is two later). For a changed window use the last
//! scheduled name-tap position `E−tap−P` where `tap=0` for text and
//! `tap=2` for bitmap. Each preceding pulse in c109…111 contributes
//! respectively phase 3, 4 or 5 when the mode changes to 8/9. They can
//! be present even on a continuation row with no real playfield read.
//! This is the Altirra late-tail approximation. U-1914 tracks exact
//! hardware behavior for a disrupted predecessor. \[1, pp. 74, 83–86]\[3]\[5]
//!
//! **Transfer consequences.** Real simultaneous ANTIC DMA requests
//! perform one read at the bitwise AND of their addresses and distribute
//! its byte across their consumers. Derive both addresses before advancing
//! cursors. There is no extra HALT for a second request in one slot. In
//! c1–7 a carried phase can affect special DMA even while width is zero. The
//! address mask participates in an actual special read, and a
//! playfield-only transfer follows that slot's normal enable. In Altirra,
//! c0 playfield is virtual and the missile address is unmodified. A real
//! missile supplies the bus sample under the 5200 floating-bus policy.
//! At c1–6, a real playfield-only read consumes its slot and can advance
//! the memory-scan counter, without publishing a playfield value. The
//! glyph address in the suppressed playfield-only path uses buffer
//! entry zero. If a special read takes the slot, its address is masked
//! with the carried playfield addresses. Preserve the corresponding
//! playfield cursor and scan-address consumption, with no playfield
//! store. Reset buffer cursors at the c7 status phase. At c7 Altirra
//! masks the high operand using the pre-reset cursors. The post-phase
//! playfield read uses the reset cursors and whichever memory-scan base
//! was installed by LMS. Count one HALT even if the reference makes
//! both read callbacks. U-1915 tracks these early-cycle asymmetries and
//! the difference from the manual's collision window. \[1, pp. 82, 85]\[3]\[4]\[5]
//!
//! The abnormal buffer has 63 logical positions. Positions 0–47 are stored. Reads
//! of 48–62 are $FF and writes are discarded before wrapping to 0.
//! On back-to-back bitmap pulse groups, the internal consumer uses the
//! next entry on every pulse except the last, repeating the last byte. The DMA
//! writes themselves still use the correct sequential entries.
//! An early reload ORs data into the remaining shift-register bits.
//! Attribute changes apply to the shifter output from that reload,
//! including prior residual bits. In mode 8 the presence of both even
//! and odd taps makes the shift interval two color clocks instead of
//! four, with zero output once bits run out. Clear the output shifter
//! each line. These effects do not change ownership beyond the already
//! scheduled clock pulses. \[1, pp. 81–86]\[3]\[4]
//!
//! ### 7. Worked lines
//!
//! Ranges with a stated stride are inclusive. Every unlisted slot is
//! available to the CPU unless held by WSYNC. These examples follow
//! §§2–6. \[1, pp. 87–97]\[3]\[4]\[5]\[7]
//!
//! - Line 20, first unscrolled normal mode 2, LMS, players enabled,
//!   PMBASE=$34 in one-line resolution. Missile c0 at $3314, IR c1,
//!   P0–P3 c2–5 at $3414/$3514/$3614/$3714, LMS c6/7. Names c18–96
//!   stride 2, glyphs c21–99 stride 2. First eight refresh requests drop. The
//!   final one runs at c98. Total 89 claimed slots (25 CPU slots).
//!   With memory-scan start $2FFF the 40 names leave $2027. On the next
//!   row the names and list reads vanish, glyphs keep c21–99 stride 2,
//!   and refresh occurs at c26/30/34/38/42/46/50/54/58. P/M timing and
//!   count are unchanged.
//! - First mode 4 line, displayed normal with HS and HSCROL=2 or 3,
//!   DMACTL missile-only and an IR fetch without operand. Wide fetch
//!   gives names c11–105 stride 2 (all real), glyphs c14–108 stride 2
//!   (real through c104, virtual c106 and c108). Only refresh c106 runs. The
//!   virtual glyph there sees the refresh bus. Missile c0, IR c1,
//!   and phantom players sample c2–5. 97 occupied slots (17 CPU slots).
//!   Odd HSCROL=3 delays the output one more color clock.
//! - A wide mode 2 first line at HSCROL=14 produces name requests
//!   c17–111 and glyph requests c20–114, both stride 2. Name requests
//!   c107/109/111 and glyph requests c106/108/110/112 are virtual, and
//!   the glyph at c114 is sampled at the next c0. Refresh uses c106.
//!   If the next line runs real missile DMA, the c0 virtual glyph
//!   consumes that bus value on 5200.
//! - First mode 7 line, displayed narrow with HS and HSCROL=8, DMACTL
//!   P/M off, an ordinary IR fetch at c1. Normal fetch gives 20 names
//!   c22–98 stride 4, glyphs c25–101 stride 4. Refresh shifts to
//!   c27/31/35/39/43/47/51/55/59. The IR also supplies the phantom missile.
//!   Phantom players sample c3–6. Row 1 skips the IR/name fetch. Identical
//!   glyph-row addresses are fetched again and refresh now runs
//!   at c26/30/34/38/42/46/50/54/58.
//! - First mode 9 line, displayed wide with HS and HSCROL=15, LMS,
//!   DMACTL P/M bits off. Bitmap c19/27/35/43/51/59/67/75/83/91/99/107,
//!   with a virtual read at c107. List c1/6/7, refresh c25/29/33/37/41/45/49/53/57.
//!   The pointer advances by 12. On each of the three following ordinary
//!   rows, buffered data is reused. Refresh runs on the same nine cycles
//!   and no list, bitmap or P/M slots are stolen.
//! - Visible eight-line blank, first line on y=40 with PMBASE=$34,
//!   two-line missile-only DMA and IR at c1. Missile address $3594 at
//!   c0 (base $3400 + $180 + 20). On y=41 it refetches the same address
//!   and skips c1. On either row there are nine standard refreshes.
//!   There is no playfield slot. With DMACTL bits 3:2 cleared, the first
//!   line would still supply a phantom missile at c1 and players from
//!   c3–6. The second line would supply neither.
//! - A horizontally scrolled narrow mode 8 line starts at phase 2
//!   (name tap c18, bitmap c20). Write HSCROL=4 from 0 mid-line before
//!   the stop latches. The stop phase is now 4, leaving phase 2
//!   (bitmap phase 4) live. On the next line the old phase rotates to 0
//!   (bitmap phase 2), and the scheduled start at c20 adds phase 4.
//!   The subsequent line rotates the original residual phase to 6.
//!   If instead HSCROL is changed to 2, the new stop phase is odd and
//!   cannot clear the even residual phase while this configuration holds.
//!
//! ### 8. WSYNC, interrupt and register ties
//!
//! A WSYNC strobe at c≤103 releases at the upcoming c105, while c≥104
//! waits until c105 of the next line. Allow the microcycle immediately
//! after the strobe if it is CPU owned. Start holding RDY on the next
//! read, ignoring RDY for writes, and release it before bus arbitration
//! at c105. If the immediately following slot was stolen, no CPU work
//! occurred during the grace cycle. If c105 is occupied, CPU resumes at
//! the first subsequent free cycle, e.g. c106 or c107. With two RMW
//! writes on c102/103, the opcode fetch can start at c105. With writes
//! c103/104 the CPU can fetch the next opcode on c105 if free. Its
//! second microcycle then waits for the next line's release. In Altirra
//! the stalled bus is supplied by the pending read value and held across
//! line entry. See U-1910 for read-side effects and DMA before RDY.
//! Confidence is single-source (Altirra) for the ties. Other emulators use
//! a different CPU-cycle accounting convention. \[1, pp. 77–78, 97,
//! 464]\[3]\[5]\[6]\[8]\[9]
//!
//! VBI is generated on line 248 even with all video enables clear. DLI
//! requires the final-row comparison and IR bit 7. At c7 replace NMIST
//! DLI/VBI with the new source, ignoring NMIEN for status and preserving RNMI.
//! NMIRES clears status to $1F without cancelling the pending
//! pulse. In the c7 status set window, a same-slot NMIRES write leaves
//! the current DLI/VBI status set. At c8 use the NMIEN sample from c7
//! (which saw writes through c6). If only the second sample from c8
//! enables the pending source, deliver the pulse at c9 instead. A
//! disable after the first sample does not retract the pulse in Altirra
//! 4.40 (U-1905). The CPU latches the edge, normally needs two eligible
//! cycles to recognize it at an instruction boundary and then performs
//! its seven-cycle entry. Earliest ordinary c8 assertion, c10 entry,
//! c17 handler opcode, subject to DMA, RDY and interrupt pipeline state.
//! An IRQ already in entry can redirect to NMI, or a suitably timed
//! short NMI can be lost. The CPU profile owns acceptance and IRQ/BRK
//! vector timing. No CPU-side postponement changes NMIST or the beam.
//! \[1, pp. 74–78, 97, 466–468]\[3]\[5]\[6]
//!
//! VCOUNT returns y div 2 through c110, (y+1) div 2 from c111 through
//! c113. On the final line, that gives $83 NTSC or $9C PAL at c111
//! only, then zero from c112. At (247,111) the CPU can read $7C ahead
//! of the (248,0) presentation cut and the (248,7) status event.
//! For example its value at c110/c111/c112 on line 261 is $82/$83/$00.
//! These read boundaries use Altirra 4.40 and manual §4.10. Manual
//! Figure 6 and the appendix give conflicting values, and Atari800
//! increments only on crossing its line cycle limit. \[1, pp. 78, 97,
//! 465]\[5]\[8]
//!
//! In the table, t is the named boundary, and write cases refer to
//! writes completed by the CPU or directly injected for a comparator
//! test. A CPU write pending on a stolen slot is deferred as in §1. Inject a write
//! only when isolating a latch that normal DMA obscures.
//!
//! | Boundary t | t−1 | t | t+1 |
//! |------------|-----|---|-----|
//! | c0, DLIST/bit 5 opcode latch | prev c113 affects c1 | c0 misses opcode latch | c1 misses opcode latch |
//! | c1, VSCROL entry sample | c0 sets start row | c1 too late | c2 too late |
//! | c6, VSCROL early compare | c5 affects DLI | c6 misses DLI | c7 misses DLI |
//! | c109, VSCROL late compare | c108 affects height | c109 misses height | c110 misses height |
//! | c6 or c7, operand bit 5 or slot address sampled | write visible to slot | old state for slot | slot already over |
//! | c0, missile enable 1→0 | prev c113 retains one read | read already decided | no retroactive cancellation |
//! | c0, missile enable 0→1 | prev c113 write visible to normal c0 sample | no c0 read | no c0 read |
//! | c2–5, each player enable/address | preceding write visible to slot | old state for slot | slot already over |
//! | c25, old narrow unscrolled start | c24 still movable | c25 latches old start | c26 preserves old start |
//! | c97, old normal unscrolled virtual stop | c96 still movable | c97 latches old stop | c98 preserves old stop |
//! | c7, NMIST | c6 old status | c7 new status, wins over NMIRES | c8 NMIRES clears status only |
//! | c7, NMIEN 0→1 | c6 asserts at c8 | c7 asserts at c9 | c8 misses event |
//! | c7, NMIEN 1→0 | c6 suppresses pulse | c7 leaves c8 pulse | c8 leaves c8 pulse |
//! | c104, WSYNC strobe deadline | c103 releases this line | c104 releases next line | c105 releases next line |
//! | c105, WSYNC release | c104 still held | c105 CPU eligible if free | retry if DMA took c105 |
//! | c111, VCOUNT (odd line) | old value | increment visible | new value or wrap on final line |
//!
//! For the missile disable case, a c112 clear also suppresses the c0
//! read. The c113 falling edge uses a carry flag for one extra real slot.
//! A rising edge reaches the normal c0 enable sample. For a
//! glyph fetch at t, CHBASE writes at t−3, t−2 and t−1 give new, new and
//! old base respectively. For a CPU write proposed at real DMA or
//! refresh slot t, t−1 affects t if it meets the named latch. At t the
//! write waits. At t+1 it affects only future slots. A virtual slot at t
//! instead samples the CPU's t transfer, including a write, when granted.
//! If WSYNC and a real request end at the same cycle, release RDY first
//! and apply the real request to ownership. If NMI becomes pending at
//! any such boundary the CPU still accepts it only at its legal point.
//! \[1, pp. 74–78, 86–89, 97]\[3]\[4]\[5]\[6]
//!
//! ### 9. Reset and optional inputs
//!
//! ANTIC reset clears DMACTL, NMIEN and playfield clock. Use Altirra's
//! reproducible cold-start values (beam and address counters zero,
//! control registers zero, PENH=$00, PENV=$FF, NMIST=$7F, empty line
//! buffer) for emulation. Warm reset preserves the programmer pointers,
//! scroll, bases, CHACTL, pen and NMIST values, but resets beam phase and
//! the WSYNC scheduler in Altirra. This is a deterministic contract
//! (U-1916), since hardware does not promise an initial beam position.
//! Supplying a light-pen input edge latches `2×c+phase` and y div 2 even
//! in blanking, with no associated NMI. Preserve the result until the
//! next input edge. The 5200 host leaves this input inactive pending
//! routing evidence (U-1917). The older 400/800 RNMI input, when wired,
//! can report bit 5 and pulse NMI independently of NMIEN at VBLANK. Altirra
//! schedules it on (248,7), with no compulsory 5200 connection.
//! Confidence: single-source (Altirra) for model defaults and RNMI
//! timing, hw-measured for computer light-pen position observations.
//! \[1, pp. 60–61, 76–77, 162–164]\[2]\[3]\[9]
//!
//! ### 10. Computer inputs and PAL timing
//!
//! - **Region.** PAL adds 50 lines of blanking to the NTSC field. Both use
//!   114 cycles per line, visible lines 8–247, the presentation cut at
//!   (248,0), and the VBI sequence in §8. The manual's nominal AN vertical
//!   sync interval is 275–277 inclusive for PAL and 251–253 for NTSC.
//!   Supply `275..278` to [`Timing::pal`] or `251..254` to [`Timing::ntsc`].
//!   This is the whole-line AN code, distinct from analog sync. (Consensus
//!   on field geometry, single-source for AN and exact VCOUNT phase.
//!   \[1, pp.61, 74–79, 137, 141]\[3]\[5]\[8]\[9])
//! - **RNMI and pen.** Present the qualified 400/800 System Reset input
//!   through [`Antic::set_rnmi`] before opening (248,7). An asserted input
//!   latches NMIST[5] alongside VBI status and requests an NMI regardless
//!   of NMIEN. Altirra queues a press to that cut and treats it as already
//!   qualified. XL/XE and XEGS route the button to hardware reset and
//!   leave RNMI deasserted. A power-on NMIST[5] value is separate from
//!   an NMI request. For light pen, call [`Antic::light_pen`] at the
//!   routed trigger's assertion edge with its even/odd phase. A held
//!   trigger does not recapture. PENV uses the physical line divided
//!   by two, including in blanking and during the final VCOUNT anomaly.
//!   Model-specific wiring and input qualification belong to #1808
//!   (U-3302 tracks physical RNMI sampling).
//!   (Single-source for reset, hw-measured for pen observations.
//!   \[1, pp.33–34, 76–79, 162–164]\[3]\[5]\[6])
//! - **DMA view.** Resolve every real ANTIC fetch, including list, P/M and
//!   playfield, through the board's ANTIC read view. The 130XE $4000–$7FFF
//!   window has separate CPU and ANTIC enables and a common bank select.
//!   Refresh still owns the slot, with addressed I/O and ROM suppressed.
//!   A virtual fetch sharing refresh sees the board's undriven sample via
//!   [`Antic::finish_slot`]. Altirra uses the current floating data latch
//!   for 400/800, 130XE and XEGS, and $FF for its 800XL profile.
//!   MAME leaves the independent ANTIC enable unfinished on 130XE.
//!   (Consensus with Atari800 for split banking, single-source for
//!   refresh profile values. \[1, pp.32–33, 37–38, 87–88]\[4]\[6]\[8]\[9])
//!
//! **Witnesses.** Count 35,568 PAL slots or 29,868 NTSC slots between
//! successive wraps and between presentation cuts. Check AN sync for
//! the three nominal lines and ordinary blank on either side. At c110,
//! c111 and c112 on PAL line 311 expect VCOUNT $9B, $9C, $00. On
//! NTSC line 261 expect $82, $83, $00. Atari800 omits the final-line
//! one-cycle overshoot and MAME reads the scanline directly. At line
//! 247, c110/c111 gives $7B/$7C in both standards before VBI status is
//! set. With NMIEN=0 and NMIST previously cleared, sample (248,7) with
//! RNMI asserted and deasserted. Expect NMIST[6:5] = 11 with asserted
//! RNMI and one NMI at c8, or 10 without it and no NMI. An odd pen capture
//! at PAL (311,112) gives (PENH,PENV) = ($E1,$9B) with VCOUNT=$00.
//! For DMA, place distinct bytes at the same address in base and
//! extended RAM. Select ANTIC extended and CPU base, then reverse the
//! views. Check a virtual read during refresh uses the expected board
//! value and issues no addressed transaction. (Derived from the
//! behavior above. \[1, pp.33, 37, 61, 76–79, 87–88, 137, 162–163]\[3]\[5]\[6]\[8]\[9])
//!
//! **Interface changes for the computers: none.** Use the existing
//! timing, slot addresses, refresh flag, return byte and optional
//! input methods.
//!
//! ## Known unknowns
//!
//! - U-1905 — short NMI pulse, late masking and c7 status tie.
//! - U-1906 — DMACTL/HSCROL stop deadline and skipped start/stop edges.
//! - U-1907 — line-buffer and attribute effects with DMA cut mid-line.
//! - U-1908 — refresh row address, width and undriven bus on 5200 boards.
//! - U-1909 — live P/M enable/disable and GTIA phantom sampling.
//! - U-1910 — WSYNC held read timing/side effects and RMW collisions.
//! - U-1911 — electrical HALT and CPU write phase versus transaction model.
//! - U-1912 — deferred refresh when a mid-line write changes occupancy.
//! - U-1913 — line 247 hi-res extended blank/sync effects.
//! - U-1914 — residual DMA ring state after a disrupted mode transition.
//! - U-1915 — abnormal DMA in c0, c7 and across an operand fetch.
//! - U-1916 — reset and power-on state by board revision.
//! - U-1917 — light-pen and RNMI input routing on the 5200.
//!
//! ## References
//!
//! 1. Avery Lee, *Altirra Hardware Reference Manual*, 2026-01-02 edition
//!    (printed pages), <https://www.virtualdub.org/altirra.html>.
//! 2. Atari, *CX5200 Field Service Manual*, FD100127 Rev. 4, July 1983,
//!    pp. 1-1–1-6, Fig. 1-4 and §2 schematics,
//!    <https://retrotechwiki.com/Atari_CX5200_Field_Service_Manual>.
//! 3. Avery Lee, Altirra 4.40 source release,
//!    <https://www.virtualdub.org/altirra.html>. `src/Altirra/source/antic.cpp:35–45,
//!    72–225, 228–741, 743–871, 923–1001, 1096–1396, 1400–1653`
//!    (beam, modes, special slots, abnormal clock, playfield decode).
//! 4. Altirra 4.40, `src/Altirra/h/antic.h:396–628` (slot completion,
//!    address and cursor updates, virtual and suppressed reads).
//! 5. Altirra 4.40, `src/Altirra/source/antic.cpp:1691–1873, 2626–2940,
//!    2950–3079, 3082–3189` (registers, phase scheduling, latches).
//! 6. Altirra 4.40, `src/Altirra/source/simulator.cpp:3343–3353, 4720–4725,
//!    5488–5527, 5678–5687`, `src/Altirra/source/cpu.cpp:1453–1479,
//!    1674–1730`, `src/Altirra/source/constants.cpp:64–83`
//!    and `src/Altirra/source/mmu.cpp:430–451`
//!    (arbitration, data bus, NMI/RDY, 5200 refresh bus).
//! 7. Altirra 4.40, `src/Altirra/h/antic_sse2.inl:52–80` (refresh
//!    scheduling on the x86 reference path).
//! 8. Atari800, commit `c85992c782f0ba04133e437e7d676b9f409c9936`,
//!    <https://github.com/atari800/atari800/tree/c85992c782f0ba04133e437e7d676b9f409c9936>.
//!    `src/antic.h:54–66` and `src/antic.c:813–900, 2765–2787, 2886–3027,
//!    3187–3202, 3511–3528, 4039–4077` and `src/memory.c:645–673, 738–801`
//!    (comparison, including split ANTIC and CPU views).
//! 9. MAME, commit `83e7f7b5b91124bb5ce351468b944e8415277726`,
//!    <https://github.com/mamedev/mame/tree/83e7f7b5b91124bb5ce351468b944e8415277726>.
//!    `src/mame/atari/antic.cpp:1900–1963, 1974–2033, 2069–2336`,
//!    `src/mame/atari/antic.h:27` and
//!    `src/mame/atari/antic.cpp:1138–1143` and
//!    `src/mame/atari/atari400.cpp:684–693, 2004–2056, 2233–2307,
//!    2310–2338, 2517–2518`
//!    (comparison, 5200 address decoding and chip wiring).
//! 10. Altirra 4.40, `src/Altirra/source/gtia.cpp:2516–2529` (right
//!     edge of the displayed aperture).
//! 11. Michael Current, *Atari 8-Bit Computers Frequently Asked Questions*,
//!     §1.11 (computer ANTIC variants and part numbers),
//!     <https://www.atarimania.com/machines/atari-400-800-xl-xe/faq/14>.
//! ## Board interface
//!
//! - Inspect [`Antic::beam`] before opening a slot. The presentation cut is
//!   (248,0), independently of the physical field wrap. [`Timing`] supplies
//!   the region and the nominal vertical-sync interval. The ANTIC spec and
//!   ADR define the sync code but leave the exact sync lines to board timing.
//! - At the opening edge call [`Antic::begin_slot`] with the preceding shared
//!   bus sample. Execute its special read, if any, and call
//!   [`Antic::complete_pre_cpu`]. Route its even AN code, P/M delivery and the
//!   slot's NMI to the receiving chips at this edge.
//! - Use [`SlotStart::halt`] before [`SlotStart::rdy`] when arbitrating.
//!   HALT withholds every CPU transfer. Low RDY withholds reads only. The
//!   board retains pending CPU proposals and held-read data.
//! - At the half-slot edge, commit a granted ANTIC write with [`Antic::write`]
//!   or observe its register with [`Antic::read`]. Advance ANTIC's odd colour
//!   clock with [`Antic::odd_an`] before capturing a GTIA collision read.
//!   [`Antic::playfield_address`] supplies any outstanding real fetch.
//!   [`Antic::finish_slot`] takes the resolved bus sample, captures playfield
//!   data and advances the beam. The board owns all actual bus transactions.
//! - Save ANTIC via [`top_state::Stateful`]. The board saves its copies of any
//!   outputs already emitted and any unresolved transfers at a split cut.
//!   Restore resumes at the next method for that cut, with no reread.
//!
//! [`Antic::memory_run_len`] bounds consecutive [`Antic::memory_pins`]
//! and [`Antic::advance_memory_slot`] calls. These combine
//! `begin_slot`, `complete_pre_cpu`, `odd_an` and `finish_slot` for a board
//! that can supply the final bus byte without touching chip registers.
//! C10 through C112 exclude NMI, special DMA and the line wrap. With a clean
//! schedule and no pending font writes, refresh, comparator captures and
//! the C109 row test cannot change the current address. Preview RDY with the
//! C105 WSYNC release included, but commit that release only when advancing
//! the slot. No such slot can dirty the schedule or queue a font write.
//! Both AN clocks precede consumption of
//! the byte, and the slot closes without exposing intermediate latches.
//! `an_pair` shares one reload and aperture lookup across the two calls to
//! `an`. With no repeat pending, a hires shifter holding more than two bits
//! supplies both codes from its high nibble. Other cases use the two scalar
//! shifts. Fine scroll still delays the raw stream by one colour clock.
//!
//! AN values follow ADR-0036 §4. In order, they are backdrop (0), vertical
//! sync (1), low/high resolution horizontal or vertical blank (2/3),
//! low-resolution PF0–PF3 (4–7), and hires pairs (4 + 2 × left + right).
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

mod debug;
pub use debug::MemoryLayout;
mod dma;
pub use dma::SuffixCache;
mod sequencer;
mod video;

use core::ops::Range;
use dma::{GLYPH, NAME, REFRESH};
use top_state::{StateError, Stateful, pod_struct};

/// Number of machine cycles on every scan line.
pub const SLOTS_PER_LINE: u8 = 114;

/// Raster timing. The nominal vertical-sync lines come from the board's
/// timing profile. The range is half-open and clipped to the physical field.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Timing {
    lines: u16,
    sync_lines: Range<u16>,
}

impl Timing {
    /// 262 scan lines.
    #[must_use]
    pub const fn ntsc(sync_lines: Range<u16>) -> Self {
        Self {
            lines: 262,
            sync_lines,
        }
    }

    /// 312 scan lines.
    #[must_use]
    pub const fn pal(sync_lines: Range<u16>) -> Self {
        Self {
            lines: 312,
            sync_lines,
        }
    }
}

/// Physical beam at the current slot.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Beam {
    /// Physical scan line, zero based.
    pub line: u16,
    /// Machine cycle on that line, zero based.
    pub cycle: u8,
}

impl Beam {
    /// The exclusive presentation edge, including when stopped before opening it.
    #[must_use]
    pub const fn frame_cut(self) -> bool {
        self.line == 248 && self.cycle == 0
    }

    const fn visible(self) -> bool {
        self.line >= 8 && self.line < 248
    }
}

/// Pre-CPU bus and pin decisions for one slot.
#[expect(
    clippy::struct_excessive_bools,
    reason = "The pins and refresh strobe can overlap"
)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SlotStart {
    /// Withhold the CPU's proposed transfer, including a write, for this slot.
    pub halt: bool,
    /// RDY pin level. A low level holds CPU reads in otherwise free slots.
    pub rdy: bool,
    /// NMI asserted during this slot. A pulse begins at its opening edge.
    pub nmi: bool,
    /// Refresh owns the slot and the board supplies its undriven-bus sample.
    pub refresh: bool,
    /// Read this effective address before completing the pre-CPU phase.
    /// This includes any early playfield address mask.
    pub special_address: Option<u16>,
}

/// ANTIC's physical bus operation in an open slot.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DmaKind {
    Refresh,
    DisplayList,
    Lms,
    CharacterName,
    CharacterData,
    CharacterNameAndData,
    Playfield,
    PlayerMissile,
}

/// ANTIC's sample to the GTIA player/missile input.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PmTarget {
    /// Packed graphics bits for all four missiles.
    Missiles,
    /// Graphics bits for the selected player (0 through 3).
    Player(u8),
}

/// A real or phantom P/M sample, timed at the slot's opening edge.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PmDelivery {
    /// Register selected by the DMA strobe.
    pub target: PmTarget,
    /// Value on the bus when sampled.
    pub byte: u8,
    /// Physical scan-line parity for GTIA's vertical delay.
    pub odd_line: bool,
}

/// Outputs after the pre-CPU special read.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PreCpu {
    /// AN code at colour clock `2c`.
    pub even_an: u8,
    /// Optional player/missile sample at this slot.
    pub pm: Option<PmDelivery>,
}

const DL: u8 = 0x20;
const PLAYERS: u8 = 0x08;
const MISSILES: u8 = 0x04;
const PM: u8 = PLAYERS | MISSILES;
const DLI: u8 = 0x80;
const VBI: u8 = 0x40;
const RNMI: u8 = 0x20;
const HEIGHTS: [u8; 16] = [1, 1, 8, 10, 8, 16, 8, 16, 8, 4, 4, 2, 1, 2, 1, 1];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Special {
    None = 0,
    Missile = 1,
    Opcode = 2,
    Player0 = 3,
    Player1 = 4,
    Player2 = 5,
    Player3 = 6,
    OperandLow = 7,
    OperandHigh = 8,
}

top_state::pod_enum!(Special: u8 {
    None = 0, Missile = 1, Opcode = 2, Player0 = 3, Player1 = 4, Player2 = 5,
    Player3 = 6, OperandLow = 7, OperandHigh = 8,
});

impl Special {
    const fn player(cycle: u8) -> Self {
        match cycle {
            2 => Self::Player0,
            3 => Self::Player1,
            4 => Self::Player2,
            _ => Self::Player3,
        }
    }

    const fn valid_at(self, cycle: u8) -> bool {
        match self {
            Self::None => true,
            Self::Missile => cycle == 0,
            Self::Opcode => cycle == 1,
            Self::Player0 | Self::Player1 | Self::Player2 | Self::Player3 => {
                cycle == 2 + self as u8 - Self::Player0 as u8
            }
            Self::OperandLow => cycle == 6,
            Self::OperandHigh => cycle == 7,
        }
    }

    fn pm_target(self) -> Option<PmTarget> {
        match self {
            Self::Missile => Some(PmTarget::Missiles),
            Self::Player0 | Self::Player1 | Self::Player2 | Self::Player3 => {
                Some(PmTarget::Player(self as u8 - Self::Player0 as u8))
            }
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Closed = 0,
    Special = 1,
    Transfer = 2,
    Odd = 3,
}

top_state::pod_enum!(Phase: u8 { Closed = 0, Special = 1, Transfer = 2, Odd = 3 });

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Active {
    phase: Phase,
    special: Special,
    previous_bus: u8,
    special_byte: u8,
    playfield: u8,
    nmi: bool,
}

impl Active {
    const CLOSED: Self = Self {
        phase: Phase::Closed,
        special: Special::None,
        previous_bus: 0,
        special_byte: 0,
        playfield: 0,
        nmi: false,
    };
}

pod_struct!(Active {
    1 => phase: Phase,
    2 => special: Special,
    3 => previous_bus: u8,
    4 => special_byte: u8,
    5 => playfield: u8,
    6 => nmi: bool,
});

/// Saved ANTIC registers, DMA clock, buffers, shifter and in-flight phase.
#[expect(
    clippy::struct_excessive_bools,
    reason = "Each field represents an independent saved latch"
)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AnticState {
    cycle: u8,
    line: u16,
    dmactl: u8,
    chactl: u8,
    dlist: u16,
    hscroll: u8,
    vscroll: u8,
    pmbase: u8,
    chbase: u8,
    penh: u8,
    penv: u8,
    nmien: u8,
    nmist: u8,
    font_writes: [Option<u8>; 2],
    wsync_line: Option<u16>,
    wsync_grace: bool,
    nmi_source: u8,
    nmi_qualified: bool,
    rnmi: bool,
    opcode_address: u16,
    opcode_enabled: bool,
    ir: u8,
    waiting: bool,
    row: u8,
    first: bool,
    scrolling: bool,
    scroll_exit: bool,
    early_row_end: bool,
    late_row_end: bool,
    operand: bool,
    operand_low: u8,
    scan: u16,
    phantom_entry: bool,
    phantom_first: u8,
    missile_carry: Option<u16>,
    refresh_row: u8,
    refresh_pending: bool,
    clock: dma::Clock,
    pixels: video::Pixels,
    buffer: [u8; 48],
    write_cursor: u8,
    glyph_cursor: u8,
    bitmap_cursor: u8,
    active: Active,
}

pod_struct!(AnticState {
    1 => cycle: u8 => 0..114,
    2 => line: u16 => 0..312,
    3 => dmactl: u8 => 0..64,
    4 => chactl: u8 => 0..8,
    5 => dlist: u16,
    6 => hscroll: u8 => 0..16,
    7 => vscroll: u8 => 0..16,
    8 => pmbase: u8,
    9 => chbase: u8,
    10 => penh: u8,
    11 => penv: u8,
    12 => nmien: u8,
    13 => nmist: u8,
    14 => font_writes: [Option<u8>; 2],
    15 => wsync_line: Option<u16>,
    16 => wsync_grace: bool,
    17 => nmi_source: u8,
    18 => nmi_qualified: bool,
    19 => rnmi: bool,
    20 => opcode_address: u16,
    21 => opcode_enabled: bool,
    22 => ir: u8,
    23 => waiting: bool,
    24 => row: u8 => 0..16,
    25 => first: bool,
    26 => scrolling: bool,
    27 => scroll_exit: bool,
    28 => early_row_end: bool,
    29 => late_row_end: bool,
    30 => operand: bool,
    31 => operand_low: u8,
    32 => scan: u16,
    33 => phantom_entry: bool,
    34 => phantom_first: u8 => 0..5,
    35 => missile_carry: Option<u16>,
    36 => refresh_row: u8,
    37 => refresh_pending: bool,
    38 => clock: dma::Clock,
    39 => pixels: video::Pixels,
    40 => buffer: [u8; 48],
    41 => write_cursor: u8 => 0..63,
    42 => glyph_cursor: u8 => 0..63,
    43 => bitmap_cursor: u8 => 0..63,
    44 => active: Active,
});

impl AnticState {
    /// Physical beam saved by this continuation.
    #[must_use]
    pub const fn beam(&self) -> Beam {
        Beam {
            line: self.line,
            cycle: self.cycle,
        }
    }

    /// Whether this snapshot matches a board cut before the slot's CPU phase,
    /// or between the odd colour clock and the following slot opening.
    #[must_use]
    pub const fn valid_board_cut(&self, cpu_phase_due: bool) -> bool {
        matches!(
            (self.active.phase, cpu_phase_due),
            (Phase::Transfer, true) | (Phase::Closed, false)
        )
    }

    /// Cold register and pipeline values, also suitable as a decode destination.
    #[must_use]
    pub const fn cold() -> Self {
        Self {
            cycle: 0,
            line: 0,
            dmactl: 0,
            chactl: 0,
            dlist: 0,
            hscroll: 0,
            vscroll: 0,
            pmbase: 0,
            chbase: 0,
            penh: 0,
            penv: 0xff,
            nmien: 0,
            nmist: 0x7f,
            font_writes: [None; 2],
            wsync_line: None,
            wsync_grace: false,
            nmi_source: 0,
            nmi_qualified: false,
            rnmi: false,
            opcode_address: 0,
            opcode_enabled: false,
            ir: 0,
            waiting: true,
            row: 0,
            first: false,
            scrolling: false,
            scroll_exit: false,
            early_row_end: false,
            late_row_end: true,
            operand: false,
            operand_low: 0,
            scan: 0,
            phantom_entry: false,
            phantom_first: 0,
            missile_carry: None,
            refresh_row: 0,
            refresh_pending: false,
            clock: dma::Clock::IDLE,
            pixels: video::Pixels::CLEAR,
            buffer: [0; 48],
            write_cursor: 0,
            glyph_cursor: 0,
            bitmap_cursor: 0,
            active: Active::CLOSED,
        }
    }
}

/// Standalone ANTIC. All addresses and bus values cross the host interface.
pub struct Antic {
    timing: Timing,
    s: AnticState,
    slots: [u8; SLOTS_PER_LINE as usize],
    schedule: Option<(dma::ScheduleKey, u8)>,
    dirty: bool,
    next_capture: u8,
    video: video::Scanline,
}

impl Antic {
    /// Power on at physical beam origin.
    #[must_use]
    pub fn new(timing: Timing) -> Self {
        let s = AnticState::cold();
        let video = video::Scanline::new(&s, timing.sync_lines.contains(&s.line));
        Self {
            timing,
            s,
            slots: [0; SLOTS_PER_LINE as usize],
            schedule: None,
            dirty: true,
            next_capture: u8::MAX,
            video,
        }
    }

    /// Reset the beam and scheduling circuits while retaining programmer latches.
    pub fn warm_reset(&mut self) {
        let old = self.s;
        self.s = AnticState {
            chactl: old.chactl,
            dlist: old.dlist,
            hscroll: old.hscroll,
            vscroll: old.vscroll,
            pmbase: old.pmbase,
            chbase: old.chbase,
            penh: old.penh,
            penv: old.penv,
            nmist: old.nmist,
            scan: old.scan,
            buffer: old.buffer,
            ..AnticState::cold()
        };
        self.dirty = true;
        self.next_capture = self.s.clock.next_capture();
        self.update_video();
    }

    /// Current physical raster position.
    #[must_use]
    pub const fn beam(&self) -> Beam {
        self.s.beam()
    }

    /// Captured name or bitmap bytes in line-buffer order. Entries which the
    /// current line has yet to fetch can still belong to an earlier line.
    #[must_use]
    pub const fn line_buffer(&self) -> &[u8; 48] {
        &self.s.buffer
    }

    /// Machine cycles to the next (248,0) edge, strictly after the current slot.
    #[must_use]
    pub fn slots_to_frame_cut(&self) -> u32 {
        let line = u32::from(self.s.line);
        let lines = if line < 248 {
            248 - line
        } else {
            u32::from(self.timing.lines) + 248 - line
        };
        lines * u32::from(SLOTS_PER_LINE) - u32::from(self.s.cycle)
    }

    /// Read or peek a register. The host owns address decoding above A3.
    #[must_use]
    pub fn read(&self, address: u16) -> u8 {
        match address & 0x0f {
            0x0b => self.vcount_at(self.beam()),
            0x0c => self.s.penh,
            0x0d => self.s.penv,
            0x0f => self.s.nmist,
            _ => 0xff,
        }
    }

    /// VCOUNT at a physical beam position. Boards which resolve the last
    /// read at the odd colour clock can also inspect the remainder of that slot.
    #[must_use]
    pub const fn vcount_at(&self, beam: Beam) -> u8 {
        let next = beam.line.wrapping_add(1);
        let counter_line = match beam.cycle {
            0..=110 => beam.line,
            112.. if next == self.timing.lines => 0,
            _ => next,
        };
        (counter_line >> 1).to_le_bytes()[0]
    }

    /// Commit a register write. In a running slot call this after the pre-CPU
    /// phase and before the odd AN clock. The host arbitrates the transfer.
    pub fn write(&mut self, address: u16, value: u8) {
        let s = &mut self.s;
        match address & 0x0f {
            0 => {
                let new = value & 0x3f;
                if s.cycle == 113 && s.dmactl & PM != 0 && new & PM == 0 {
                    s.missile_carry = Some(s.pm_address(3, self.timing.lines));
                }
                let changed = (s.dmactl ^ new) & 3 != 0;
                s.dmactl = new;
                if changed {
                    self.retime();
                    self.update_video();
                }
            }
            1 => s.chactl = value & 7,
            2 => s.dlist = (s.dlist & 0xff00) | u16::from(value),
            3 => s.dlist = (s.dlist & 0x00ff) | (u16::from(value) << 8),
            4 => {
                let new = value & 15;
                let changed = if s.ir & 0x10 != 0 { s.hscroll ^ new } else { 0 };
                s.hscroll = new;
                if changed & 0x0e != 0 {
                    self.retime();
                }
                if changed & 1 != 0 {
                    self.update_video();
                }
            }
            5 => s.vscroll = value & 15,
            7 => s.pmbase = value & 0xfc,
            9 => s.font_writes[usize::from(s.active.phase != Phase::Closed)] = Some(value & 0xfe),
            0x0a => {
                let release = if s.cycle <= 103 {
                    s.line
                } else {
                    (s.line + 1) % self.timing.lines
                };
                if s.wsync_line != Some(release) {
                    s.wsync_line = Some(release);
                    s.wsync_grace = true;
                }
            }
            0x0e => s.nmien = value & (DLI | VBI),
            0x0f if s.cycle != 7 || s.nmi_source == 0 => s.nmist = 0x1f,
            _ => (),
        }
    }

    /// Latch a light-pen input at the even (`false`) or odd (`true`) colour clock.
    pub fn light_pen(&mut self, odd_clock: bool) {
        self.s.penh = 2 * self.s.cycle + u8::from(odd_clock);
        self.s.penv = (self.s.line / 2).to_le_bytes()[0];
    }

    /// Set the optional RNMI input, sampled at the VBI status edge.
    pub fn set_rnmi(&mut self, asserted: bool) {
        self.s.rnmi = asserted;
    }

    /// NMI pin level to sample after the CPU transfer.
    #[must_use]
    pub const fn nmi(&self) -> bool {
        self.s.active.nmi
    }

    /// Open a slot, latch timing and determine bus ownership.
    ///
    /// # Panics
    /// Panics if the previous slot is still open.
    pub fn begin_slot(&mut self, previous_bus: u8) -> SlotStart {
        self.begin_slot_with_cache(previous_bus, None)
    }

    /// [`Self::begin_slot`] with optional reuse of computed DMA schedules.
    ///
    /// # Panics
    /// Panics if the previous slot is still open.
    pub fn begin_slot_with_cache(
        &mut self,
        previous_bus: u8,
        cache: Option<&mut SuffixCache>,
    ) -> SlotStart {
        assert_eq!(self.s.active.phase, Phase::Closed);
        self.enter_slot();
        if self.dirty {
            self.prepare_suffix(cache);
        }
        let c = self.s.cycle;
        let s = &mut self.s;
        let playfield = self.slots[usize::from(c)];
        let refresh = playfield & REFRESH != 0;
        if refresh {
            s.refresh();
        }
        let special = s.special();
        let special_address = if special == Special::None {
            None
        } else {
            s.special_address(special, self.timing.lines)
                .map(|address| {
                    if c == 0 {
                        address
                    } else {
                        address & s.playfield_mask(playfield, false)
                    }
                })
        };
        let rdy = s.wsync_line.is_none() || s.wsync_grace;
        s.wsync_grace = false;
        // The special-byte latch is already clear. Keep the NMI level sampled
        // at the opening edge while setting the new slot's inputs.
        s.active.phase = Phase::Special;
        s.active.previous_bus = previous_bus;
        s.active.special = special;
        s.active.playfield = playfield;
        SlotStart {
            halt: refresh || special != Special::None || dma::is_real(playfield),
            rdy,
            nmi: s.active.nmi,
            refresh,
            special_address,
        }
    }

    /// Classify the opening strobe, including refresh and phantom P/M slots.
    #[must_use]
    pub const fn opening_dma(&self) -> Option<DmaKind> {
        match self.s.active.special {
            Special::Opcode => Some(DmaKind::DisplayList),
            Special::OperandLow | Special::OperandHigh if self.s.ir & 0x0f == 1 => {
                Some(DmaKind::DisplayList)
            }
            Special::OperandLow | Special::OperandHigh => Some(DmaKind::Lms),
            Special::None if self.s.active.playfield & REFRESH != 0 => Some(DmaKind::Refresh),
            Special::None => None,
            _ => Some(DmaKind::PlayerMissile),
        }
    }

    /// Classify a real transfer on the second half of the same slot.
    #[must_use]
    pub const fn transfer_dma(&self) -> DmaKind {
        match self.s.active.playfield & (NAME | GLYPH) {
            0 => DmaKind::Playfield,
            NAME => DmaKind::CharacterName,
            GLYPH => DmaKind::CharacterData,
            _ => DmaKind::CharacterNameAndData,
        }
    }

    /// Whether a WSYNC write is still holding RDY low.
    #[must_use]
    pub const fn waiting_for_wsync(&self) -> bool {
        self.s.wsync_line.is_some()
    }

    /// Apply the optional special read result and emit even AN and P/M.
    /// Supply any byte when there was no special read.
    ///
    /// # Panics
    /// Panics unless called after opening the slot and before the CPU transfer.
    pub fn complete_pre_cpu(&mut self, special_byte: u8) -> PreCpu {
        assert_eq!(self.s.active.phase, Phase::Special);
        self.s.active.special_byte = special_byte;
        // C0–C7 cover both the real special slots and all phantom players.
        let pm = if self.s.cycle < 8 {
            self.complete_opening(special_byte)
        } else {
            None
        };
        self.s.active.phase = Phase::Transfer;
        PreCpu {
            even_an: self.an(false),
            pm,
        }
    }

    fn complete_opening(&mut self, special_byte: u8) -> Option<PmDelivery> {
        let s = &mut self.s;
        let special = s.active.special;
        let pm = s.pm_delivery(special, special_byte);
        s.complete_special(special, special_byte);
        match s.cycle {
            1 if s.beam().visible() => self.configure_line(),
            7 => {
                s.write_cursor = 0;
                s.glyph_cursor = 0;
                s.bitmap_cursor = 0;
            }
            _ => {}
        }
        pm
    }

    /// Emit the odd AN code before a GTIA collision read samples its result.
    ///
    /// # Panics
    /// Panics unless called once after completing pre-CPU for this slot.
    #[inline]
    pub fn odd_an(&mut self) -> u8 {
        assert_eq!(self.s.active.phase, Phase::Transfer);
        self.s.active.phase = Phase::Odd;
        self.an(true)
    }

    /// The real playfield read to perform at the half-slot edge, if any.
    /// Query after completing pre-CPU and before closing the slot. C7 can
    /// issue this read after its high operand under the same HALT interval.
    #[must_use]
    #[inline]
    pub fn playfield_address(&self) -> Option<u16> {
        let s = &self.s;
        let plan = s.active.playfield;
        if !dma::is_real(plan) || !matches!(s.active.phase, Phase::Transfer | Phase::Odd) {
            return None;
        }
        if s.active.special != Special::None && s.cycle != 7 {
            return None;
        }
        Some(s.fetch_address(plan))
    }

    /// Preview the opening pins and optional phi2 read without changing any
    /// latch. Fall back to the split interface if the board needs a register
    /// access, an intermediate edge, or this returns `None`.
    #[inline]
    #[must_use]
    pub fn memory_slot(&self) -> Option<(SlotStart, Option<u16>)> {
        (self.memory_run_len() != 0).then(|| self.memory_pins())
    }

    /// Number of consecutive slots eligible for the memory interface,
    /// provided the board makes no intervening register or pin changes.
    #[inline]
    #[must_use]
    pub fn memory_run_len(&self) -> u8 {
        let s = &self.s;
        if !(10..SLOTS_PER_LINE - 1).contains(&s.cycle)
            || self.dirty
            || s.active.phase != Phase::Closed
            || s.font_writes != [None; 2]
        {
            return 0;
        }
        SLOTS_PER_LINE - 1 - s.cycle
    }

    /// Preview this slot inside a run bounded by [`Self::memory_run_len`].
    /// The DMA address and RDY can change at each slot.
    ///
    /// # Panics
    /// Requires a slot inside the approved run.
    #[inline]
    #[must_use]
    pub fn memory_pins(&self) -> (SlotStart, Option<u16>) {
        debug_assert_ne!(self.memory_run_len(), 0);
        let s = &self.s;
        let plan = self.slots[usize::from(s.cycle)];
        let refresh = plan & REFRESH != 0;
        let start = SlotStart {
            halt: refresh || dma::is_real(plan),
            rdy: s.wsync_line.is_none() || s.wsync_grace || s.releases_wsync(),
            refresh,
            nmi: false,
            special_address: None,
        };
        (start, dma::is_real(plan).then(|| s.fetch_address(plan)))
    }

    /// Emit both AN codes and consume the resolved bus sample, including
    /// virtual DMA. No register or pin change may intervene after preview.
    ///
    /// # Panics
    /// Requires a successful [`Self::memory_slot`] at the current position.
    #[inline]
    pub fn advance_memory_slot(&mut self, bus_sample: u8) -> [u8; 2] {
        debug_assert_ne!(self.memory_run_len(), 0);
        self.enter_memory_slot();
        let cycle = usize::from(self.s.cycle);
        let plan = self.slots[cycle];
        if plan & REFRESH != 0 {
            self.s.refresh();
        }
        self.s.wsync_grace = false;
        let codes = self.an_pair();
        if plan & (NAME | GLYPH | dma::BITMAP | dma::REPLAY) != 0 {
            self.s
                .consume_playfield(plan, self.slots[cycle + 1], bus_sample);
        }
        self.s.cycle += 1;
        codes
    }

    /// Close an ordinary slot without consuming DMA or rebuilding the line.
    /// Returns false with the slot untouched when full completion is needed.
    #[inline]
    pub fn finish_plain_slot(&mut self) -> bool {
        if self.dirty
            || self.s.active.playfield != 0
            || self.s.cycle == 113
            || self.s.active.phase != Phase::Odd
        {
            return false;
        }
        self.s.cycle += 1;
        self.s.active = Active::CLOSED;
        true
    }

    /// Capture the post-transfer sample and advance to the next slot.
    /// Supply the real playfield read, or the resolved bus byte for virtual
    /// DMA. When the special read is the only transaction this method uses
    /// its latched byte internally.
    ///
    /// # Panics
    /// Panics if the odd AN clock has not been emitted.
    pub fn finish_slot(&mut self, bus_sample: u8) {
        self.finish_slot_with_cache(bus_sample, None);
    }

    /// [`Self::finish_slot`] with optional reuse of computed DMA schedules.
    ///
    /// # Panics
    /// Panics if the odd AN clock has not been emitted.
    pub fn finish_slot_with_cache(&mut self, bus_sample: u8, cache: Option<&mut SuffixCache>) {
        assert_eq!(self.s.active.phase, Phase::Odd);
        if self.dirty {
            self.prepare_suffix(cache);
        }
        let s = &mut self.s;
        let plan = s.active.playfield;
        if plan & (NAME | GLYPH | dma::BITMAP | dma::REPLAY) != 0 {
            let special_drives =
                s.active.special != Special::None && (s.cycle != 7 || !dma::is_real(plan));
            let byte = if special_drives {
                s.active.special_byte
            } else {
                bus_sample
            };
            // Only bitmap replays and reloads need to look ahead.
            let next = if plan & (dma::BITMAP | dma::REPLAY) != 0 {
                self.slots
                    .get(usize::from(s.cycle) + 1)
                    .copied()
                    .unwrap_or(0)
            } else {
                0
            };
            s.consume_playfield(plan, next, byte);
        }
        if s.cycle == 113 {
            s.clock.finish_line(s.mode());
            s.cycle = 0;
            s.line += 1;
            if s.line == self.timing.lines {
                s.line = 0;
            }
        } else {
            s.cycle += 1;
        }
        s.active = Active::CLOSED;
    }
}

impl Stateful for Antic {
    type Scalars = AnticState;
    type Config = Timing;

    const CHUNK: [u8; 4] = *b"ANTC";
    const VERSION: u16 = 1;

    fn config(&self) -> &Timing {
        &self.timing
    }

    fn save_scalars(&self, out: &mut AnticState) {
        *out = self.s;
    }

    fn load_scalars(&mut self, src: &AnticState) {
        self.s = *src;
        self.schedule = None;
        self.dirty = true;
        self.next_capture = self.s.clock.next_capture();
        self.update_video();
        self.prepare_suffix(None);
    }

    fn blocks<F: FnMut(&top_state::MemBlock)>(&self, _f: F) {}

    fn blocks_mut<F: FnMut(&mut top_state::MemBlock)>(&mut self, _f: F) {}

    fn validate(s: &AnticState, config: &Timing) -> Result<(), StateError> {
        if s.line >= config.lines
            || s.wsync_line.is_some_and(|line| line >= config.lines)
            || s.nmien & !(DLI | VBI) != 0
            || s.nmist & 0x1f != 0x1f
            || !matches!(s.nmi_source, 0 | DLI | VBI)
            || !dma::valid_slot(s.active.playfield, s.cycle)
            || !s.active.special.valid_at(s.cycle)
            || (s.active.special != Special::None && !(8..248).contains(&s.line))
            || (s.active.nmi && !matches!(s.cycle, 8 | 9))
            || (s.active.phase == Phase::Closed && s.active != Active::CLOSED)
            || !s.clock.valid()
            || !s.pixels.valid()
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }
}

#[cfg(test)]
extern crate std;

#[cfg(test)]
mod tests;

#[cfg(test)]
mod reference;
