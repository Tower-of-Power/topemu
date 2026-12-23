//! # Atari Jaguar Tom — Blitter
//!
//! ## Used in
//!
//! Production Jaguar (Tom version 2), including consoles with the Jaguar CD
//! attached. The CD unit does not replace Tom. This contract covers Jaguar I
//! silicon (official) \[1\].
//!
//! ## Overview
//!
//! Tom's blitter is a 64-bit bus master driven by the system clock (one Tom
//! tick per system tick). Two independent address generators feed a source
//! alignment buffer, bit/data/depth comparators, Boolean and arithmetic
//! units, and a masked colour/depth writer. The inner loop traverses a span
//! in pixel or phrase transfers. The outer loop applies pointer steps
//! between spans. One phrase is eight bytes (official) \[1\].
//!
//! ## Register / port map
//!
//! Byte offsets from `$F02200`. Unmarked widths are 32 bits. `W` means
//! write-only on documented hardware. Y is the high halfword and X the low
//! halfword in every coordinate pair. See quirks 1–3 for readback and
//! write/launch behavior (official, single-source VJ) \[1\]\[2\].
//!
//! ```text
//! Off   Register       Access   Contents
//! 00    A1_BASE        W        Colour window base, phrase aligned
//! 04    A1_FLAGS       W        Flags below. Read returns A1_PIXEL
//! 08    A1_CLIP        W        Unsigned width and height, 15 bits each
//! 0C    A1_PIXEL       W        Integer coordinates, read via 04
//! 10    A1_STEP        W        Integer outer step, signed halves
//! 14    A1_FSTEP       W        Fractional outer step, unsigned halves
//! 18    A1_FPIXEL      R/W      Fractional coordinates, unsigned halves
//! 1C    A1_INC         W        Integer inner increment, signed halves
//! 20    A1_FINC        W        Fractional inner increment, unsigned halves
//! 24    A2_BASE        W        Colour window base, phrase aligned
//! 28    A2_FLAGS       W        Flags below
//! 2C    A2_MASK        W        X and Y wrap masks. Read returns A2_PIXEL
//! 30    A2_PIXEL       W        Integer coordinates, read via 2C
//! 34    A2_STEP        W        Integer outer step, signed halves
//! 38    B_CMD          R/W      Read status, write command
//! 3C    B_COUNT        W        Outer count [31:16], inner seed [15:0]
//! 40    B_SRCD (64)    W        Source colour / intensity fractions
//! 48    B_DSTD (64)    W        Destination colour / background
//! 50    B_DSTZ (64)    W        Destination depth / background depth
//! 58    B_SRCZ1 (64)   W        Current source depth / computed integer
//! 60    B_SRCZ2 (64)   W        Previous source depth / computed fraction
//! 68    B_PATD (64)    W        Pattern / computed intensity integer and colour
//! 70    B_IINC         W        Intensity gradient, fraction [15:0]
//! 74    B_ZINC         W        Signed 16.16 depth gradient
//! 78    B_STOP         W        bit 0 RESUME, bit 1 ABORT, bit 2 STOPEN
//! 7C..88 B_I0..B_I3    W        8.16 intensity aliases, stride 4
//! 8C..98 B_Z0..B_Z3    W        16.16 depth aliases, stride 4
//! ```
//!
//! FLAGS (official) \[1\]. Bits 0–1 select a phrase stride of 1, 2, 4 or
//! 3 respectively. Bit 2 is unused. Bits 3–5 encode `n = log2(bpp)`,
//! valid 0–5. Bits 6–8 give the Z phrase displacement. Width is
//! `M = flags[10:9]`, `E = flags[14:11]`, `W = ((4 + M) << E) / 4`,
//! with `E <= 11` and `W * bpp` a multiple of 64. Bit 15 enables masking
//! on A2 and is unused on A1. Bits 16–17 select X stepping. Bits 18, 19,
//! 20 select Y step enable, X subtraction and Y subtraction. Higher bits
//! are unused. The step formulas and the Y enable bug are below.
//!
//! `B_CMD` write bits (official \[1\], reference deviations in the numbered
//! notes). Each control is independent except for the stated gates.
//!
//! ```text
//! Bit    Name      Effect when set
//! 0      SRCEN     Fetch source colour in the inner loop
//! 1      SRCENZ    Fetch source Z after its associated source colour read
//! 2      SRCENX    Prefetch source colour at the start of every line
//! 3      DSTEN     Fetch old destination colour before writing
//! 4      DSTENZ    Fetch destination Z independently of DSTEN
//! 5      DSTWRZ    Request destination Z write after colour write
//! 6      CLIP_A1   Enable A1 bounds inhibit even when A1 is the source
//! 7      NOGO      Load the command with its launch suppressed (diagnostic)
//! 8      UPDA1F    Apply A1 fractional outer step
//! 9      UPDA1     Apply A1 integer outer step
//! 10     UPDA2     Apply A2 integer outer step
//! 11     DSTA2     A1 is source and A2 destination. Clear reverses the roles
//! 12     GOURD     Advance four intensity accumulators per inner write slot
//! 13     GOURZ     Advance four depth accumulators per inner write slot
//! 14     TOPBEN    Permit carry from bits 7 to 8 in intensity/colour adds
//! 15     TOPNEN    Permit carry from bits 11 to 12 in intensity/colour adds
//! 16     PATDSEL   Select PATD colour output when ADDDSEL is clear
//! 17     ADDDSEL   Select arithmetic colour output
//! 18     ZMODE0    Inhibit on unsigned source Z < destination Z
//! 19     ZMODE1    Inhibit on unsigned source Z = destination Z
//! 20     ZMODE2    Inhibit on unsigned source Z > destination Z
//! 21     LFU0      Include (~S & ~D) in the output
//! 22     LFU1      Include (~S &  D) in the output
//! 23     LFU2      Include ( S & ~D) in the output
//! 24     LFU3      Include ( S &  D) in the output
//! 25     CMPDST    Compare D with PATD. Clear compares S with PATD
//! 26     BCOMPEN   Expand source bits into write enables
//! 27     DCOMPEN   Enable colour-comparison inhibit
//! 28     BKGWREN   Write saved destination colour on pixel compare inhibit
//! 29     BUSHI     Select priority above the Object Processor
//! 30     SRCSHADE  Offset source intensity by IINC before the LFU
//! 31     unused
//! ```
//!
//! ## Behaviour and quirks
//!
//! 1. **MMIO and aliases** (official, single-source VJ) \[1\]\[2\].
//!    At `$F02204` and `$F0222C`, reads see the current integer pointers
//!    although writes still program flags and wrap masks (TOM #10).
//!    Coordinate and control words use big-endian byte lanes. In each
//!    64-bit register the low longword is at the lower MMIO address, with
//!    big-endian bytes within each half. Thus writing `$11223344` at 40
//!    and `$55667788` at 44 sets SRCD to `$5566778811223344`. Bus data
//!    in memory is in big-endian order (leftmost pixel in the high bits).
//!    Number lanes by significance, so 16-bit lane `k` starts at bit
//!    `16*k` and phrase X lanes 0,1,2,3 select registers 3,2,1,0.
//!    For I[k], copy write bits 23:16 into PATD bits `16*k+7:16*k`,
//!    and bits 15:0 into SRCD lane k. Preserve the colour byte. For Z[k],
//!    copy bits 31:16 to SRCZ1 lane k and bits 15:0 to SRCZ2 lane k.
//!    A partial alias write replaces just the addressed bytes. The VJ
//!    read fallback exposes stored bytes for write-only addresses
//!    (including direct pointer storage); silicon readback is U-2842.
//!
//! 2. **Launch and status** (official, single-source VJ) \[1\]\[2\].
//!    A word store to `$F0223A` latches the low command word and can
//!    start the idle engine. A longword store at `$F02238` writes high
//!    word first, then performs that low-word store. The high word and
//!    individual byte stores alone do not launch in VJ. Hardware defines
//!    NOGO to suppress launch, even on a full command write. The pinned
//!    VJ dispatch does not check NOGO. Use the documented NOGO gate.
//!    Read status bits 0/1 as IDLE/STOPPED. IDLE becomes 1 after the final
//!    transfer completes. STOPPED is 1 only at a collision stop. Bits
//!    2–10 are one-hot inner phase bits in this order: idle, extra S,
//!    extra SZ, S, SZ, D, DZ, colour write, Z write. Bits 11–15 are
//!    one-hot outer phases: idle, inner, A1 fractional step, A1 integer
//!    step, A2 step. Bits 31:16 contain the current 16-bit inner count.
//!    VJ completes ordinary blits synchronously and returns `$00000805`
//!    for idle. During the known hang it reports low word `$1200`
//!    and the stalled count. Use live phase/count when scheduling DMA.
//!
//! 3. **Writes while active** (official, single-source VJ) \[1\]\[2\].
//!    Program data registers while idle. There is one engine and no second
//!    command starts or queues while it owns an operation, including
//!    a DMA write into its own `B_CMD`. In the VJ baseline those writes
//!    still update programmed storage, while the running command uses
//!    latched settings and active pointer writeback wins on completion.
//!    Interpolation and fetched depth update the active working registers
//!    across spans. The programmed data registers retain the guest's
//!    writes when the operation completes. The active command supplies
//!    BUSHI at each grant.
//!    Treat live changes to the running transfer as undefined pending
//!    U-2842. `B_STOP` has its own live controls in note 10.
//!
//! 4. **Address calculation** (official, consensus for legal widths and
//!    pitch, single-source VJ for truncation) \[1\]\[3\]\[4\].
//!    Compute independently for each generator with its FLAGS, even
//!    when the destination chooses the transfer mode. Before addressing
//!    A2, if its mask is enabled, replace lookup X/Y by
//!    `X & maskX`, `Y & maskY`. The unmasked pointer is stepped and
//!    written back in VJ. MAME masks the running pointer instead.
//!    Interpret lookup X as unsigned 16-bit and Y modulo 4096. Let
//!    `v = ((Y * (4+M)) << E) / 4 + X` (truncate the division) and
//!    `b = v << n`. The colour phrase byte address is
//!    `((BASE & ~7) + 8*(b/64)*pitch_stride) & $FFFFFF`. The Z phrase
//!    adds `8*ZOFFS` before the wrap. VJ uses `ZOFFS & 3`; the
//!    manual assigns bits 6–8 and describes offsets 1–6, so document
//!    that difference explicitly (U-2843). In pixel mode add
//!    `(b >> 3) & 7` for the byte address and use `b & 7` for the
//!    bit offset from the byte's most significant end. In phrase mode
//!    transact at the aligned address except for font reads (note 7).
//!    Negative X and Y retain their wrapped address inputs, while clipping
//!    interprets the original integer halves as signed. Codes 6–7 for
//!    pixel width and A2 X step code 3 have no programming contract.
//!
//! 5. **Pointer updates** (official, single-source VJ) \[1\]\[3\]\[4\].
//!    Inner X add 0 sets `X = (X + P) & ~(P-1)`, where `P = 64/bpp`
//!    for that generator. Add 1 sets `X = X +/- 1` using bit 19.
//!    Add 2 holds X. For those three modes, both generators use the
//!    A1 Y enable, and each applies its own Y sign to the unit step
//!    (TOM #11). For A1 add 3, form each 32-bit pointer as
//!    `(integer << 16) | fraction` and add the corresponding INC:FINC
//!    pair modulo `2^32`. The documented mode overrides unit Y add.
//!    VJ's Y-subtract gate can also negate this add when A1 YADD and
//!    YSIGN are both set (U-2843). Other integer updates wrap at 16 bits
//!    and leave the fractional halves alone. The source advances after
//!    its colour read, or after the paired Z read when enabled. The
//!    destination advances after the colour write slot, or after its
//!    Z slot when DSTWRZ is set, even if the transfer was inhibited.
//!    At each enabled outer update apply `F' = (F+FSTEP) mod 65536`,
//!    with carry `(F+FSTEP)/65536` into `I' = I+STEP+carry`.
//!    VJ applies the integer step whenever UPDA1 or UPDA1F is set and
//!    uses zero carry when UPDA1F is clear. A2 only adds its integer
//!    STEP under UPDA2. The manual describes updates between spans.
//!    VJ includes a final outer update and publishes `A1_PIXEL`,
//!    `A1_FPIXEL` and `A2_PIXEL` at completion. Preserve that reference
//!    writeback for chained blits (U-2843).
//!
//! 6. **Loop and transfer schedule** (official, single-source VJ)
//!    \[1\]\[2\]\[3\]. Latch the high half of `B_COUNT` as O and
//!    reload the low half as C at each line. At entry, SRCENX issues
//!    one extra colour read and SRCENZ attaches an extra Z read.
//!    Each inner iteration performs, in order, S under SRCEN, SZ
//!    when that source read has SRCENZ, D under DSTEN, DZ under DSTENZ,
//!    the colour write slot, and a Z write slot under DSTWRZ.
//!    In VJ the extra Z read also leads to one normal S/SZ pair even
//!    with SRCEN clear. Each source read advances the source only
//!    once as described above. No read means the corresponding
//!    preloaded register supplies the operand. The VJ phase logic uses
//!    the destination's X add mode (0 = phrase) and pixel size for
//!    the inner counter and data path. At colour write let `q = Xdst`
//!    before its step and `P = 64/bpp_dst`. Subtract `d = 1` in
//!    pixel mode, `P - (q & (P-1))` in phrase mode at 8/16/32bpp,
//!    or `q & 1` below 8bpp. Set `C' = (C-d) & $FFFF`, ending
//!    the line when `C' == 0` or when bit 15 changes from 0 to 1.
//!    The optional Z slot belongs to that same iteration. Decrement O
//!    modulo 65536 after each complete line, ending on zero. Thus
//!    outer zero means 65536 lines but inner zero ends on the first
//!    slot in the VJ baseline, including when `d = 0`. The manual
//!    describes both zero encodings as 65536. See note 16 for a hang
//!    with nonzero C and sub-byte phrase mode.
//!
//! 7. **Source alignment and bit expansion** (official, single-source
//!    VJ) \[1\]\[3\]. Let `r = ((Xdst-Xsrc) << n_dst) & 63` from
//!    the two starting pointers of the line, before the extra read.
//!    Compute the shift once per line. Its upper three bits are
//!    `r & 56` if SRCEN and phrase mode, otherwise zero. Its low
//!    bits are `r & 7` if SRCEN, otherwise zero, except that
//!    BCOMPEN in phrase mode uses `Xdst mod P` for n=3,4,5 and zero
//!    for sub-byte sizes. At every source read move current to previous
//!    and latch the new data as current. Initially current is `B_SRCD`,
//!    previous is zero. For shift `s > 0` the phrase is
//!    `(previous << (64-s)) | (current >> s)`, reduced to 64 bits.
//!    Shift zero selects current. Pixel reads right-justify the
//!    leading 32 bits at 32bpp, 16 bits at 16bpp, or eight bits at
//!    lower sizes. BCOMPEN fetches the leading byte at any pixel size,
//!    at the unaligned source byte address even in phrase mode (the
//!    phrase accumulator retains the entire read). For shifted pixel
//!    data use `((previous & 255) << (8-s)) | ((current & 255) >> s)`,
//!    with `1 <= s <= 7`. For Z, use the same phrase shifter with
//!    `s & 48`. Source-Z fetches move SRCZ1 to SRCZ2 before replacing
//!    SRCZ1. Without fetch those registers retain programmed/computed
//!    values. See TOM #27 below for when this still shifts them.
//!    With BCOMPEN, at each pixel write select bit `C' & 7` of the
//!    aligned low source byte, bit 7 first for a count that starts at 8.
//!    Zero inhibits. For phrase output the aligned high source byte
//!    supplies the mask, bit `j` permitting byte `j` of the phrase,
//!    where byte 0 is least significant. An 8bpp phrase expands eight
//!    bits to eight pixels. Other phrase sizes do not define a
//!    general per-pixel expansion (U-2845). Source fetch/advance rate
//!    follows the command and source X mode, so a held pointer or a
//!    preloaded/extra source operand can be used to consume its bits.
//!
//! 8. **Colour, intensity and Z arithmetic** (official, single-source
//!    VJ for stage order and mux priority) \[1\]\[3\]\[4\].
//!    For each bit let `i = 2*S_bit + D_bit`. LFU emits
//!    `(B_CMD >> (21+i)) & 1`; for example nibble C copies S, A copies
//!    D, and 6 XORs. Choose ADDDSEL before PATDSEL before LFU in VJ.
//!    MAME chooses PATDSEL before ADDDSEL. GOURD changes the pattern
//!    accumulator, so select PATDSEL to output its sampled value.
//!    A plain additive colour operation adds signed S to unsigned D
//!    independently in each 16-bit lane. For CRY use
//!    `I = clamp(Dlo + sign8(Slo),0,255)`,
//!    `C = (D[11:8]+S[11:8]) mod 16` and
//!    `R = (D[15:12]+S[15:12]) mod 16` with both carry gates clear.
//!    With both set the documented result is
//!    `clamp(D + sign16(S),0,65535)`. In intermediate modes use
//!    segments [7:0], [11:8], [15:12], passing carry only through
//!    their enabled boundaries. In the accurate VJ add path TOPBEN
//!    alone selects between the two complete arithmetic formulas above
//!    (clear selects CRY); TOPNEN has no independent effect there.
//!    This divergence leaves mixed carry modes to U-2846. With only
//!    GOURZ and ADDDSEL enabled the reference adds the aligned source
//!    lane to itself modulo 65536. With GOURD the adder output is the
//!    next pattern integer. With SRCSHADE and ADDDSEL together it adds
//!    the IINC integer to already shaded S using the selected carry
//!    mode. These control overlaps are subject to quirk 12. SRCSHADE forms
//!    `(S & $FF00) | clamp((S & 255) + sign8(IINC >> 16),0,255)`
//!    before LFU; pass original aligned S to the data comparator.
//!    Atari requires GOURZ alongside SRCSHADE (quirk 12).
//!    For computed values, take the current integers for this write
//!    before advancing. Pixel mode consumes low lane 0; in phrase
//!    mode lane `3 - (Xdst & 3)` corresponds to the addressed
//!    16-bit pixel. The four lanes advance in parallel once per
//!    write slot, including clipped/inhibited slots. For each,
//!    `t = F + (gradient & $FFFF)`, `F' = t & $FFFF`, and
//!    `I' = I + sign16(gradient >> 16) + (t >> 16)` before
//!    carry gating and saturation of the integer. GOURD uses IINC,
//!    SRCD fractions and PATD integer/colour. With TOPBEN clear
//!    clamp only the intensity byte, using the signed low byte of
//!    the integer gradient. With TOPBEN set use the lane adder above.
//!    GOURZ uses ZINC and SRCZ2/SRCZ1, and clamps the integer to
//!    0..65535. Fraction bits continue wrapping independently, even
//!    on integer saturation. Software supplies a per-group gradient,
//!    normally four times the per-pixel gradient in phrase mode.
//!
//! 9. **Inhibit and merge** (official, single-source VJ for additions)
//!    \[1\]\[3\]\[4\]. Depth is unsigned. At 16bpp, OR the three
//!    enabled Z predicates from `B_CMD`. Pixel comparisons use the low
//!    Z lane; phrase comparisons use four lanes. For colour compare,
//!    let `A = D` for CMPDST or the unshaded `S` otherwise.
//!    For each byte j the nominal match is `A[j] == PATD[j]`.
//!    VJ additionally matches a zero source byte for 8/16bpp source
//!    compare. For 16bpp inhibit when both bytes match, so mixed
//!    zero/key bytes can qualify. For 8bpp one matching byte suffices.
//!    Pixel modes outside those sizes do not enable data compare.
//!    VJ applies single-byte compare terms in other phrase sizes;
//!    they are outside the documented 8/16bpp contract (U-2845).
//!    Clipping uses A1's signed coordinates before stepping, taken at
//!    the supplying source read when A1 is the source. It rejects
//!    `X < 0 || Y < 0 || X >= A1_CLIP.X || Y >= A1_CLIP.Y`.
//!    For a phrase, the selectable lanes begin at `k=q & (P-1)`.
//!    They end at `P`, limited on the final slot by
//!    `C' & (P-1)` (zero encodes P in VJ), and at the right clip
//!    boundary by `A1_CLIP.X & (P-1)` (zero again encodes P).
//!    VJ activates the latter limit when `CLIP_A1` is set and
//!    `((q ^ A1_CLIP.X) & mask) == 0`, with mask `$7FFE` at
//!    32bpp, `$7FFC` at 16bpp and `$7FF8` otherwise. This uses
//!    destination X even with DSTA2 (quirk 13).
//!    In a phrase, replace allowed/uninhibited lanes and merge the
//!    remainder from D and destination Z. In pixel mode a comparator
//!    hit skips colour and Z writes with BKGWREN clear. With BKGWREN
//!    set write D on that colour hit, while VJ still skips the Z
//!    slot's write. The full A1 bounds inhibit skips colour and Z;
//!    VJ can still emit the computed colour if BKGWREN overrides that
//!    inhibit. When DSTEN is clear use preloaded D as background.
//!    The VJ accurate path also rereads destination for phrase
//!    merging with BKGWREN clear, and for sub-byte pixel RMW with
//!    DSTEN and BKGWREN both clear. In a packed pixel write, preserve
//!    adjacent bits using `mask = ((1 << bpp)-1) << (8-bpp-bit_offset)`.
//!    The pixel fetch places the containing byte in the low lane;
//!    source alignment moves its desired bits into that mask.
//!
//! 10. **Collision stop** (official; absent in VJ) \[1\]\[2\].
//!     `stop = STOPEN && XADD_dst == 1 && !BKGWREN &&
//!     (bit_hit || data_hit || z_hit)`, where each hit includes its
//!     enable. A clip inhibit alone does not stop. Hold the operation
//!     with STOPPED=1, IDLE=0 and no writes while stopped. Writing
//!     `B_STOP` bit 2 sets or clears STOPEN; bits 0 and 1 are strobes.
//!     RESUME continues past the inhibited slot, with exactly one
//!     count/pointer advance for it. ABORT discards pending writes and
//!     returns idle without advancing any later slot. The resume edge,
//!     bus release while stopped, and simultaneous ABORT/RESUME are
//!     unmeasured (U-2844). The engine stops at the suppressed colour
//!     slot with its destination pointer and count held and no bus
//!     request. Resume retires the held slot on the next Tom tick.
//!     Abort publishes the current pointers and takes precedence over
//!     resume. Both strobes act only at a collision stop.
//!
//! 11. **Bus and cycle cost** (official, empirical calibration) \[1\]\[5\].
//!     Schedule one transfer per enabled read/write slot in note 6.
//!     DATAPATH width is 64 bits. Pixel mode transfers one addressed
//!     byte/word/longword for 1–8/16/32bpp respectively, with packed
//!     writes merging the containing byte. Phrase mode transfers a
//!     phrase even when fewer lanes are changed. A narrower physical
//!     device takes multiple bus beats. For each line with L pixels
//!     in the ordinary count range, pixel mode requests L slots;
//!     phrase mode at 8–32bpp requests `ceil(((Xdst mod P)+L)/P)`
//!     slots. Use the actual recurrence in note 6 for other counts.
//!     Per slot, fill writes 1, copy reads 1 and writes 1, colour RMW
//!     with source reads 2 and writes 1, and computed Z with DSTEN and
//!     DSTENZ reads 2 and writes 2. Independent SRCENZ or DSTWRZ add
//!     the ports in the command table, and SRCENX adds one colour
//!     read per line plus its optional Z read. Gouraud, bit expansion
//!     and comparisons add no separate bus requests. Charge actual
//!     bus service time per transaction, one Tom tick on read-to-write
//!     turnaround, and one tick per dispatched outer update. The
//!     Suppressed colour and Z slots each retire in one local tick.
//!     Local slots use the Tom clock even when another device holds
//!     the bus. U-2847 tracks implicit destination reads in silicon.
//!     For comparison, a documented-model VJ estimate uses
//!     2 system clocks per write-only DRAM op or 5 per op for
//!     interleaved rows. Its empirical NTSC fit uses 2.20 per write,
//!     9.20 for a source read and 2.30 for a destination read on its
//!     bench patterns; these are average incremental costs, not
//!     universal minimum latencies. Do not add them to bus service.
//!     A running blit requests continuously. Higher-priority grants
//!     pause its progression and leave its work pending. Rev 8's order,
//!     high to low, is daisy-chained master, refresh, DSP DMA, GPU DMA,
//!     blitter high, OP, DSP normal, interrupted CPU, GPU normal,
//!     blitter normal, ordinary CPU. BUSHI selects that high slot.
//!     The pinned functional reference has no bus preemption and no
//!     BUSHI effect. The shared bus contract owns row/page timing and
//!     the exact grant edge. See quirk 15 and U-2847.
//!
//! 12. **Source shade and adder conflicts** (official TOM #9/#17,
//!     single-source VJ) \[1\]\[3\]. Software sets GOURZ for
//!     SRCSHADE and avoids mixing ADDDSEL or SRCSHADE with Z tests or
//!     Z writes in the same pass because colour/depth can corrupt.
//!     The VJ shade stage still runs without GOURZ and does not model
//!     the intermittent hardware conflict. Keep its defined arithmetic
//!     ordering for those inputs pending U-2846.
//!
//! 13. **Clipping hazards** (official TOM #18/#20/#28/#29,
//!     single-source VJ for modeled subset) \[1\]\[3\]. A non-phrase
//!     clip width can clip the end of a phrase even with `CLIP_A1` clear.
//!     DSTA2 can apply the A1 edge mask at the A2 destination. With
//!     A1 as destination, clipping may happen a write too early or
//!     fail when the next position is in range. VJ gates the end mask
//!     on `CLIP_A1` and checks pre-step A1 for the full bounds decision.
//!     Use deterministic VJ clipping pending U-2848.
//!
//! 14. **Unaligned colour/Z** (official TOM #19/#26/#27) \[1\]\[3\].
//!     Some 2bpp source/destination misalignments corrupt the copy.
//!     Use the reference alignment calculation pending U-2845.
//!     Pixel Z testing can mis-inhibit when BKGWREN is clear. VJ
//!     uses the normal pixel Z predicate (U-2846). With DSTWRZ and
//!     SRCEN but without SRCENZ, the source alignment still affects
//!     preloaded Z integers, shifting in bits from the fractional
//!     register. The note 7 Z shift reproduces that alignment case.
//!
//! 15. **Priority above the OP** (official TOM #24) \[1\]. A BUSHI
//!     blit granted between the second and third object header phrases
//!     can corrupt the OP line-buffer address and produce black
//!     horizontal stripes. The arbitration order is defined in note
//!     11. The exact corruption should remain pending U-2847.
//!
//! 16. **Sub-byte phrase hang** (single-source VJ; hardware report
//!     confirms the general failure) \[2\]\[3\]\[6\]. With
//!     `n < 3` and phrase destination, `d=q & 1` is zero on
//!     all iterations after the first alignment. A line ends only
//!     for C=0 or for C=1 and an odd start. Otherwise it keeps
//!     executing with IDLE=0 and its stalled count. Leave it active
//!     while ticking the emulated machine. A host-side synchronous
//!     implementation must bound its own work: VJ executes one
//!     destination pointer period (65536/P slots with Y held or
//!     65536 slots with unit Y stepping, plus one if initially
//!     unaligned), then retains BUSY until reset and refuses a
//!     replacement command. The finite sweep approximates continuing
//!     memory side effects (U-2849).
//!
//! ## Known unknowns
//!
//! - U-2842 — Active register writes and undocumented reads. Trace
//!   byte/word/long writes to each group during DMA and compare the
//!   next bus address, count, status and post-blit readback.
//! - U-2843 — A2 mask writeback, ZOFFS high bit, final steps and DDA sign.
//!   Sweep wrap, Z offsets 0–7, UPDA1F/UPDA1 combinations and Y sign,
//!   reading back both pointers and capturing the addresses.
//! - U-2844 — Collision stop and resume phase. Trigger each comparator
//!   on the first/middle/last pixel with Z writes on/off. Record status,
//!   bus grant, pointers, count and the transfer after both strobes.
//! - U-2845 — Packed/unaligned colour and bit/data compares. Sweep all
//!   offsets at 1/2/4bpp and expand walking bits into every phrase
//!   format with distinguishable source, pattern and destination bytes.
//! - U-2846 — Carry gates, mixed Z/colour adds and Z pixel inhibit.
//!   Sweep signed limits and single-bit carry boundaries with TOPBEN
//!   and TOPNEN independently, with mixed Z controls and both
//!   BKGWREN settings. Compare lane data and write strobes.
//! - U-2847 — DMA cadence and high-priority OP interference. Record
//!   requests, grants and actual writes for each port/mode, including
//!   first/last cycles, disabled DSTEN, and BUSHI during an OP header.
//! - U-2848 — Clip timing and mask. Sweep A1/DSTA2, both sides of each
//!   clip boundary, an unaligned clip width with `CLIP_A1` clear,
//!   DDA jumps and DSTWRZ, recording colour and Z independently.
//! - U-2849 — Counter sign transition and continued hung transfers.
//!   Capture zero, 1, $7FFF, $8000 and $FFFF counters with even/odd
//!   sub-byte phrase starts; trace reset and active count writes.
//!
//! ## References
//!
//! \[1\] Atari, *Jaguar Technical Reference Manual*, revision 8,
//! 28 February 2001, printed pp. 5, 8, 64–82 and 135–140. Hill
//! Software mirror, <https://www.hillsoftware.com/files/atari/jaguar/jag_v8.pdf>.
//! The field definition on p. 74 governs ZMODE. The example on p. 82
//! describes the edge predicate differently from its programmed bits.
//!
//! \[2\] Virtual Jaguar libretro v3.16.0,
//! `128e158ea460cdf0ff76b1341b7ff12f1bc6c78e`,
//! `src/tom/blitter_mmio.c:270–325,403–520,605–667,722–742,819–824`.
//! <https://github.com/libretro/virtualjaguar-libretro/blob/128e158ea460cdf0ff76b1341b7ff12f1bc6c78e/src/tom/blitter_mmio.c>.
//!
//! \[3\] Same revision, accurate VJ path,
//! `src/tom/blitter.c:1466–1473,1560–1796,1895–1985,2017–2225,2236–2389,2440–2478,2569–2607,3208–3558,3572–3808,3949–4138,4170–4214,4364–4410`.
//! <https://github.com/libretro/virtualjaguar-libretro/blob/128e158ea460cdf0ff76b1341b7ff12f1bc6c78e/src/tom/blitter.c>.
//! Comparison is static, with fast blitter, enhancements, memoization
//! and experimental timing excluded from the functional baseline.
//!
//! \[4\] MAME `492ba87b59b1c76884736f05c209c36cf4d59270`,
//! `src/mame/atari/jagblit.ipp:27–83,159–269,340–454,457–523,561–592`.
//! <https://github.com/mamedev/mame/blob/492ba87b59b1c76884736f05c209c36cf4d59270/src/mame/atari/jagblit.ipp>.
//!
//! \[5\] VJ v3.16.0 `src/tom/blitter_mmio.c:78–152` and
//! `src/core/bus_arbiter.c:57–68`, comparing the optional timing models.
//! The empirical fit refers to the NTSC probe report in
//! <https://github.com/libretro/virtualjaguar-libretro/pull/1243>.
//!
//! \[6\] Budfolk, *Atari Jaguar Almanac*, “Tested building blocks”,
//! based on a real German Jaguar using NTSC timing with a Skunkboard
//! and CD unit attached. <https://atari-jaguar.com/learn/blocks.html>.
//!
//! Research provenance: public Atari documentation and pinned emulator
//! source only. The original vendor implementation was not consulted.

mod address;
mod colour;
mod interpolate;
mod play;
pub use play::BurstRefusal;
mod registers;
mod schedule;
mod snapshot;

pub use schedule::{Action, Blitter, Slot, Transfer, Unsupported};
pub use snapshot::Image;

#[cfg(test)]
mod tests;
