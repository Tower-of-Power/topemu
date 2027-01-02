// SPDX-License-Identifier: MPL-2.0
//! MARIA graphics controller (C024674, C025349 and C025718).
//!
//! # Used in
//!
//! Retail Atari 7800 `ProSystem` in 7800 mode. C024674 and C025349 are earlier
//! and later NTSC parts. C025718 is the PAL part. The board controls MARIA
//! enable and selects TIA video in 2600 mode (single-source pin and board
//! survey \[9], period documentation \[1]). This spec covers the stock 7800
//! profile.
//!
//! # Overview
//!
//! MARIA takes the shared 16-bit address and 8-bit data bus from SALLY to
//! fetch display lists and graphics. It builds one scanline in Line RAM while
//! reading the previous one, and emits luminance, chroma, blank and sync.
//! HALT requests bus ownership, WSYNC stops SALLY via its ready path, and a
//! display list interrupt (DLI) asserts NMI (official \[1], pin survey \[9],
//! scope capture \[6], schematic analysis \[11]).
//!
//! Time below is in MARIA clocks (one 320-mode dot), unless marked otherwise.
//! One dot is two oscillator master ticks. NTSC uses about 7.15909 MHz dots
//! and PAL about 7.09379 MHz. A fast SALLY cycle is 4 dots (8 master ticks).
//! A slow CPU access to a TIA or RIOT address takes 6 dots (12 master ticks)
//! per the board decode. A scanline is **454 MARIA clocks = 908 master ticks**
//! in either region. Keep phase on the master timeline across scanlines.
//! This is 113.5 fast SALLY periods as a duration. (Official \[1], A7800
//! profile \[3], PAL and NTSC timing reports \[7]\[8].)
//!
//! Evidence labels apply to the statement or table they accompany. A7800
//! sets the compatibility profile where emulator results differ. MAME and
//! A7800 share lineage, as do `ProSystem` and js7800. Schematic analysis in
//! \[11] uses a corrected gate model of 1984 drawings and is cited as
//! single-source unless a separate hardware run establishes the same result.
//! TopEmu raster and timestamp rules complete the profile where the references
//! have different output interfaces.
//!
//! # Register / port map
//!
//! Decode CPU addresses `$0020..$003F`, also at `$0120`, `$0220` and
//! `$0320` bases (official \[1], A7800 \[3], schematic analysis \[11]).
//! W means write in this profile. A read other than MSTAT returns `$00`
//! (single-source A7800 \[3], also MAME \[4]). The original guide lists
//! background and palette as R/W, its updated transcription lists W, and the
//! schematic model has colour RAM read paths. Treat actual readback and
//! undriven bits as U-1804, including any effects of CPU dummy reads. A
//! retail-console report found unstable CPU readback from palette addresses
//! (single-source hardware observation \[6]).
//!
//! ```text
//! Address      Register        Access   Data / write effect
//! $20          BACKGRND        W        hue [7:4], luminance [3:0]
//! $21–$23      P0C1–P0C3       W        palette 0 colours 1–3
//! $24          WSYNC           W        any value strobes CPU wait
//! $25–$27      P1C1–P1C3       W        palette 1 colours 1–3
//! $28          MSTAT           R        VBLANK [7], [6:0] = 0 in profile
//! $29–$2B      P2C1–P2C3       W        palette 2 colours 1–3
//! $2C          DPPH            W        high byte of next frame's DLL base
//! $2D–$2F      P3C1–P3C3       W        palette 3 colours 1–3
//! $30          DPPL            W        low byte of next frame's DLL base
//! $31–$33      P4C1–P4C3       W        palette 4 colours 1–3
//! $34          CHARBASE        W        pattern address high byte before OFFSET
//! $35–$37      P5C1–P5C3       W        palette 5 colours 1–3
//! $38          unused          —        former OFFSET address, ignored here
//! $39–$3B      P6C1–P6C3       W        palette 6 colours 1–3
//! $3C          CTRL            W        CK DM1 DM0 CW BC KM RM1 RM0
//! $3D–$3F      P7C1–P7C3       W        palette 7 colours 1–3
//! ```
//!
//! Register layout and colour encoding are official \[1]\[2]. The A7800
//! profile ignores writes to MSTAT and `$38`. js7800 writes its live zone
//! counter at `$38`, but the original guide marks the former slot as vacant
//! and the traced decode has no term there (\[1]\[3]\[5]\[11], U-1805).
//!
//! # Behaviour and quirks
//!
//! 1. **Write timing and CTRL.** Timestamp each write at its bus write, with
//!    that value available to a sample at the same tick (TopEmu ordering).
//!    BACKGRND changes colour zero for all eight palettes. A palette write
//!    changes only the addressed colour. Both can change the remaining dots
//!    of the current line, including dots for graphics fetched on the previous
//!    line. DPPH and DPPL update independent bytes of the frame-start latch.
//!    They leave the current zone and cursor alone. CHARBASE supplies the high
//!    byte for subsequent indirect fetches. WSYNC takes effect even with DMA
//!    disabled. MSTAT follows the beam independently of the DMA-enable latch.
//!    (Official \[1]\[2], consensus for palette lookup and pointer latching
//!    \[3]\[5], exact write phase and colour RAM contention U-1804.)
//!
//!    | CTRL field | Effect in this profile |
//!    |---|---|
//!    | 7 CK | 1 suppresses chroma. Keep the low four luminance bits of the colour selected for the dot. |
//!    | 6:5 DM | `00` and `01` are distinct factory test encodings. Preserve the prior DMA-enable latch for either. `10` enables normal DMA and `11` disables DMA. The other CTRL fields still take effect for every write. |
//!    | 4 CW | Indirect width, 0 fetches one graphics byte per character and 1 fetches two. |
//!    | 3 BC | 0 forces the horizontal border to black, 1 takes the live BACKGRND value. |
//!    | 2 KM | 0 enables transparent writes to Line RAM, 1 enables Kangaroo mode. |
//!    | 1:0 RM | Selects the live Line RAM output wiring in §5. |
//!
//!    CK, BC and RM apply at raster output. KM and CW apply to the DMA work
//!    that uses them. DM selects whether the next DMA pass runs. The running
//!    DLL and offset stay put while DMA is disabled. A mid-field enable
//!    resumes that state (reset values if no DLL has yet been loaded) and the
//!    next eligible line 16 reloads it. A7800 and MAME store BC but omit its
//!    output, and ignore both test encodings for DMA. js7800 and `ProSystem`
//!    only run normal DMA when the written field equals `10`. The schematic
//!    suggests `00` enters the DLL fetch and `01` starts DL processing without
//!    the normal raster trigger, with an extra address latch in the direct
//!    path. Treat that test behaviour as a lead (U-1806). Use the corrected
//!    CW and BC polarities from \[2]\[11]. The original CTRL table prints
//!    both reversed. (Official with corrections \[1]\[2], single-source
//!    A7800 \[3] for DMA latching, independent comparison \[4]\[5], board
//!    evidence for a live border \[12].)
//!
//! 2. **Field and line boundaries.** Zero-based raster numbers. At dot 0 on
//!    line 16 clear MSTAT bit 7 and at dot 0 on line 258 (NTSC) or 308 (PAL)
//!    set it. Read `$80` for blank, `$00` otherwise. This comparator is also
//!    the profile's vertical blank gate for digital raster output. For the
//!    A7800 profile use these half-open intervals.
//!
//!    | Region | Lines per field | MSTAT clear / DL DMA eligible | A7800 display rectangle |
//!    |---|---:|---|---|
//!    | NTSC | 263 | `[16, 258)` | `[16, 259)` |
//!    | PAL | 313 | `[16, 308)` | `[16, 309)` |
//!
//!    The reference's rectangle includes one extra row. Its DMA and MSTAT
//!    comparisons both use `field_lines - 5` as the exclusive end. The
//!    original guide prints 262 NTSC lines, with display 16 through 258.
//!    The updated guide gives 263/313 and active ranges through 258/308
//!    inclusive. `ProSystem` uses 262/312 with smaller crops. js7800 uses
//!    263/313 and has its own output crop. The guide's typical safe-TV
//!    apertures are 192 NTSC and 240 PAL lines. These are presentation
//!    choices. The MSTAT phase and last-row gate need captures, especially
//!    on PAL (U-1807). (Period document \[1], updated document \[2],
//!    single-source A7800 \[3] for the transition, comparison \[4]\[5],
//!    hardware timing reports \[6]\[7]\[8].)
//!
//! 3. **Display List List (DLL) and zone life cycle.** At dot 28 on line 16
//!    with normal DMA enabled, copy DPPH:DPPL to the running DLL address and
//!    fetch its first entry. Each entry is three bytes.
//!
//!    ```text
//!    +0  DLI [7], H16 [6], H8 [5], reserved [4], initial OFFSET [3:0]
//!    +1  display list pointer high
//!    +2  display list pointer low
//!    ```
//!
//!    Latch all three bytes into zone state. The live four-bit OFFSET is a
//!    countdown and an address-page displacement. Zone height H is the
//!    initial OFFSET plus one. Its rows use OFFSET H-1, H-2, ..., 0.
//!    Each DL pass starts at the latched pointer. At shutdown, decrement a
//!    nonzero OFFSET.
//!    At zero, advance the DLL address by three, fetch the incoming entry,
//!    and replace all zone fields. The DLL has no terminator. Wrap pointer
//!    arithmetic at 16 bits, including page carry for both lists. DLL/DL
//!    transfers have short access windows, so the guide calls for RAM or
//!    memory with equivalent response. Reserved bit 4 has no effect in the
//!    profile. (Official \[1]\[2], consensus for layouts \[3]\[5],
//!    schematic analysis \[11].)
//!
//!    The pinned A7800's line 16 both loads the entry and executes a
//!    lead-in DL pass. It leaves OFFSET unchanged on that line, even at
//!    zero. Line 17 builds again with the same OFFSET, then the ordinary
//!    decrement/advance rule applies. This creates a duplicate first row
//!    if the first list has graphics and the CPU does not change it between
//!    the two passes. The original guide and schematic model describe a
//!    first DLL fetch at VBLANK end separately from the line pass. `ProSystem`
//!    decrements at the end of its first DL pass. (Single-source A7800
//!    \[3], comparison \[1]\[4]\[5]\[11], U-1808.)
//!
//! 4. **Display List (DL) and data addresses.** All offsets below are bytes
//!    from the start of the header. Each completed header gives one object.
//!
//!    | Byte | Four-byte header | Five-byte header |
//!    |---|---|---|
//!    | 0 | graphics pointer low | graphics or map pointer low |
//!    | 1 | palette [7:5], width code [4:0] nonzero | WM [7], long flag [6]=1, IND [5], zeros [4:0] |
//!    | 2 | graphics pointer high | graphics or map pointer high |
//!    | 3 | horizontal cell position | palette [7:5], width code [4:0] |
//!    | 4 | | horizontal cell position |
//!
//!    Decode byte 1 as follows. A nonzero low five-bit field means short.
//!    With that field zero, bit 6 set means long. With that field zero and
//!    bit 6 clear, it ends the DL regardless of bits 5 and 7 (mask `$5F`).
//!    Use a two-byte terminator with byte 1 zero in software. Width is
//!    `32 - (width_code & 31)`, so short is 1–31 and long is 1–32.
//!    WM is a latch written only by a long header. Short headers inherit it,
//!    including across lines and zones. IND is local to the long header.
//!    Short headers always fetch direct. (Official \[1]\[2], consensus
//!    \[3]\[5], end marker aliases U-1817.)
//!
//!    For direct byte i, fetch from the header pointer plus i plus
//!    `OFFSET * 256`, modulo 65,536. In indirect mode fetch map byte i from
//!    the header pointer plus i, modulo 65,536. The map byte gives a low
//!    address byte, with no scaling or alignment. The first graphics address
//!    is `(CHARBASE * 256 + map_byte + OFFSET * 256) mod 65536`.
//!    For CW=1 fetch the next consecutive byte too. Offset does not modify
//!    the map, DLL or DL address. Width counts bytes in direct mode and map
//!    entries in indirect mode. Use the board's MARIA DMA bus view for each
//!    memory access. A7800 returns zero for raw DMA addresses `$0000..$001F`
//!    by special case. Apply that profile rule to that exact range. Low I/O
//!    and cartridge routing belong at the board interface. (Official
//!    \[1]\[2], consensus for ordinary fetch addresses \[3]\[5],
//!    single-source A7800 for low addresses \[3], scope and diagnostic
//!    observations \[6], U-1813/U-1817.) The profile uses the same slot
//!    costs for all DMA addresses. js7800 can stretch the line for each
//!    slow DMA fetch.
//!
//! 5. **Line RAM, priority and all graphics modes.** Each buffer holds 160
//!    five-bit cells. For each fetched byte, build the cells below from
//!    palette number bits P2..P0 and graphics byte bits D7..D0. Each string
//!    in the table lists bits from most to least significant.
//!
//!    | WM | Cells in left-to-right order |
//!    |---|---|
//!    | 0 | `P2 P1 P0 D7 D6`, `P2 P1 P0 D5 D4`, `P2 P1 P0 D3 D2`, `P2 P1 P0 D1 D0` |
//!    | 1 | `P2 D3 D2 D7 D6`, `P2 D1 D0 D5 D4` |
//!
//!    HPOS is an unsigned 8-bit cell cursor and advances once per generated
//!    cell, including transparent ones. Write positions 0–159. Positions
//!    160–255 are outside Line RAM, with the next increment wrapping to 0.
//!    With KM clear, write only if either of the cell's low two bits is set.
//!    With KM set, store the cell even when both bits are zero, preserving its
//!    upper bits. Later writes cover earlier writes. Clear cells contain zero.
//!    (Official \[1]\[2] for encoding and priority, consensus for encoding
//!    \[3]\[5], single-source A7800 \[3] for the overlap rule across all
//!    modes, comparison \[4]\[5], U-1814 for divergent transparency logic.)
//!
//!    At display time take the stored bits C4..C0. Form each output palette
//!    index independently from the following table. Index low two bits 00
//!    select BACKGRND regardless of its high bits. A nonzero low pair is a
//!    colour number 1–3 under palette index bits 4:2.
//!
//!    | RM | WM=0 | WM=1 | Left dot | Right dot |
//!    |---|---|---|---|---|
//!    | `00` | 160A | 160B | `C4 C3 C2 C1 C0` | `C4 C3 C2 C1 C0` |
//!    | `01` | 160A alias | 160B alias | `C4 C3 C2 C1 C0` | `C4 C3 C2 C1 C0` |
//!    | `10` | 320D | 320B | `C4 0 0 C1 C3` | `C4 0 0 C0 C2` |
//!    | `11` | 320A | 320C | `C4 C3 C2 C1 0` | `C4 C3 C2 C0 0` |
//!
//!    In 160B the byte contributes two 4-bit colour selectors to banks of
//!    four palettes. Their selectors 0, 4, 8 and 12 map to BACKGRND when
//!    stored. In 320A and 320C each dot selects colour 2 or BACKGRND, with
//!    320C choosing palette bits from both header and graphics. In 320B and
//!    320D only palette 0 or 4 is used. In 320D header bits P1/P0 occupy
//!    C3/C2 and supply the low colour bit of each alternating dot, even for a
//!    cell written in Kangaroo mode with two zero data bits. Transparency is a
//!    pair-wide write decision. An off half of a written cell resolves at
//!    output and cannot reveal the earlier cell. RM=`01` aliases `00` in
//!    A7800, MAME and js7800, and in the published gate simulation. The
//!    original and updated guides leave it undocumented. `ProSystem` skips
//!    rendering for it (\[1]\[2]\[3]\[4]\[5]\[11], U-1814).
//!
//! 6. **DMA clock accounting.** At dot 28 (56 master ticks after scheduler
//!    line origin), request SALLY's bus if DMA is enabled in the eligible
//!    window. The first seven fast CPU cycles of the nominal line remain
//!    available unless WSYNC or another bus constraint holds SALLY. A
//!    published scope trace puts HALT close to dot 28 and shows SALLY still
//!    driving through the next PHI2 phase. The profile counts CPU wait from
//!    the dot-28 event. A granted CPU access can delay the handoff by up to
//!    three dots when fast or five when slow in the SALLY clock profile.
//!    Keep SALLY bus phase and master clock advancing during a wait, with
//!    no instruction work on halted CPU cycles. (Official start
//!    \[1]\[2], measured HALT \[6], single-source A7800 wait model \[3].)
//!    The physical handoff during writes is U-1802.
//!
//!    | Part of the pass | MARIA clocks charged |
//!    |---|---:|
//!    | Base start/stop, including list-end detection | 16 |
//!    | Valid short header | 8 (2 per byte) |
//!    | Valid long header | 10 (2 per byte) |
//!    | Direct graphics byte | 3 |
//!    | Indirect character map byte | 3 for a non-hole character |
//!    | Each subsequent character graphics byte | 3 (total 6 or 9 per valid character) |
//!    | First hole per object | 3 for either direct or indirect in A7800 |
//!    | Other holes in that object | 0 in A7800 |
//!    | Shutdown on a pass with starting OFFSET=0 | +8 |
//!    | Same shutdown with next DLL entry's DLI set | +17 more |
//!
//!    Use the 16-clock base as the initial charged budget. Each admitted
//!    header and data unit adds its cost. A data unit is one direct byte or
//!    one complete indirect character, including a second byte for CW=1.
//!    Inspect the DL tag, process valid headers and fetch the corresponding
//!    data in list order as specified above. The terminating tag carries
//!    no additional charge. Use +8 and, when indicated, +17 after the walk,
//!    even when the walk reached the budget limit. Line 16 has the same
//!    accounting, including those two conditional charges, and lacks a
//!    separate first-DLL charge in A7800. Its first-entry DLI is independent
//!    of the next-header bit used in that cost check. The profile is a
//!    charged-cycle model. A7800 performs DMA reads inside one callback at
//!    dot 28 and re-reads some fields while interpreting them. The 2- and
//!    3-clock amounts are slot costs. For the charged profile, issue the
//!    ordered logical DMA transaction at dot 28 if the bus is free.
//!    Otherwise finish the already granted CPU access first, then issue
//!    the pass before granting the next CPU access (S-A78-SALLY, #569).
//!    The wait deadline still uses dot 28 as its origin. Read each required
//!    byte once, in increasing address order within a header or DLL entry,
//!    followed by the object's data reads, with the map byte before its
//!    graphics bytes.
//!    Read bytes 0 and 1 of the terminating header as part of base overhead.
//!    The order follows the gate trace. The individual hardware read strobes and
//!    exact division of startup and shutdown remain U-1809.
//!
//!    These totals follow A7800 \[3]. The 8/10/3/6/9 normal unit costs are
//!    corroborated by the independent `ProSystem` lineage for header/direct
//!    costs and js7800 for indirect costs (consensus \[3]\[5], corrected
//!    guide \[2]). The original guide gives 12 for a long header and
//!    variable startup and shutdown costs. The updated guide reports 8
//!    extra clocks per DMA-enabled frame without locating the scanline,
//!    and zero DMA clocks for the DLI itself. js7800 charges the 8 at the
//!    first pass and omits +17. MAME adds 6 at zone end instead of 8,
//!    keeping +17. `ProSystem` starts at 31, adds 7 on the first pass, and
//!    charges 9 or 12 per character. The 1984 gate model estimates a
//!    9-clock sequencer base with 5 more clocks of HALT and a 6-clock
//!    next-DLL fetch. (\[1]\[2]\[3]\[4]\[5]\[11], U-1808–U-1812.)
//!
//! 7. **Holey DMA.** H16 and H8 are latched from DLL byte 0 (§3). A pattern
//!    address is a hole if A15 is set and either H16 with A12 set or H8 with
//!    A11 set. H16 selects odd 4 KiB blocks
//!    and H8 selects odd 2 KiB blocks in `$8000..$FFFF`. Evaluate using
//!    the graphics address after OFFSET addition. These flags leave
//!    header, DLL and character-map reads alone (official \[1]\[2],
//!    consensus for masks \[3]\[5]).
//!
//!    On a direct hole, advance the source byte index without accessing
//!    the pattern bus, changing HPOS or writing cells, even with KM set.
//!    On an indirect hole, still read the map byte to compute the address,
//!    then skip the entire character. The 3-clock charge for the first
//!    indirect hole includes its map read. A later hole is charged zero
//!    even though its map byte must still be read. For CW=1 A7800 checks
//!    only the first pattern address. If it is valid the second byte is fetched even if it
//!    crosses into a hole. Charge the first hole using the cost table, with
//!    the object-wide flag cleared on each new header. A later valid
//!    direct byte or indirect character pays normal cost and draws at the
//!    next unwritten position. This flag survives intervening valid bytes.
//!    MAME charges zero for holes in either mode. js7800 suppresses pattern
//!    reads per byte, and charges 6/9 for the first indirect hole versus 3
//!    for a direct hole. `ProSystem` reads and advances HPOS through holes.
//!    The updated guide reports fixed hole costs of 3 direct, 6 indirect
//!    single and 9 indirect double, describing an object that lands in a
//!    hole rather than mixed valid/hole sequences. The first-hole charge of
//!    3 for all three cases and the possible later resumption are the A7800
//!    profile (\[2]\[3]\[4]\[5], U-1810).
//!
//! 8. **Overrun and CPU time.** Use 430 charged clocks as the A7800
//!    admission threshold. Start a header or data unit only while the
//!    charged total is below 430. A started unit finishes in full in the
//!    accounting, so a header can update WM with no room for any graphics,
//!    and a started CW=1 character contributes both bytes. Drop all later
//!    units and headers for this pass. Keep cells already written, including
//!    those of the final admitted unit. Advance or decrement the zone as
//!    usual. There is no carry of the unfinished DL into the next line. If
//!    the final charge including shutdown is at least 430, hold the CPU
//!    until the next scanline boundary, like WSYNC. Otherwise the wait is
//!    `ceil(charge / 4)` fast CPU cycles, with release deadline
//!    `28 + 4 * ceil(charge / 4)` dots after this line's origin. A timed
//!    wait begun near the threshold may extend to the first 2 or 6 dots of
//!    the next line, without changing its length or carrying any DL work
//!    forward. If WSYNC already owns the wait, A7800 only uses its line
//!    trigger. At or above threshold the line-trigger wait interval is 426
//!    dots (852 master ticks) from the dot-28 request. SALLY resumes on
//!    the first eligible CPU boundary at or after the configured release
//!    (S-A78-SALLY, #569). The number of retired CPU cycles depends on phase
//!    and any slow CPU bus accesses.
//!
//!    For example, an ordinary line with one short header and three direct
//!    bytes costs `16 + 8 + 9 = 33` dots, or 9 fast CPU cycles, and releases
//!    at dot 64. On a zero-offset line with an incoming DLI the same list
//!    costs 58, or 15 cycles, and releases at dot 88. With a charged total
//!    of 429 just before a valid double-wide character, finish that
//!    character (438), then stop the list and hold until line wrap.
//!    The physical window from dot 28 to wrap is 426 dots. MAME tests
//!    against 426, js7800 accounts spill into the next CPU line, and the
//!    gate model cuts an unfinished pass at the buffer-swap signal.
//!    (Single-source A7800 \[3] and comparison \[4]\[5]\[11], U-1811.)
//!
//! 9. **DLI, WSYNC and delivery order.** During normal zone rollover read
//!    the incoming DLL entry on the last DMA pass of the outgoing zone.
//!    Its DLI bit requests one NMI on that DMA's completion, before the
//!    incoming zone's regular DMA work. A set DLI in the first entry
//!    requests one NMI on the line-16 initial pass. Keep the event pending
//!    while the CPU is held. When available, SALLY finishes the interrupted
//!    instruction and services NMI at its appropriate instruction boundary
//!    via `$FFFA/$FFFB`. It takes the usual seven CPU bus cycles for NMI
//!    entry, separate from the profile's DMA charge. Use the DMA release
//!    tick for the request in TopEmu's timed interface, including the
//!    line boundary for an overrun. Latch NMI before CPU resumes and
//!    independently of a WSYNC that could keep it held longer. The
//!    pinned A7800 issues its pulse at the end of the atomic dot-28
//!    callback after scheduling the spin. The period guide reports an edge
//!    one MARIA clock after shutdown, while the updated guide puts it at
//!    shutdown with variable CPU instruction latency. Keep the difference
//!    visible (official \[1], updated guide \[2], single-source A7800
//!    \[3] for accounting, schematic analysis \[11], U-1812).
//!
//!    Any CPU write to WSYNC sets a wait through the end of the line
//!    containing its write-strobe tick. Release at the next dot 0, then
//!    allow the next dot-28 DMA request as usual. A write that actually
//!    lands on or after dot 0 of the next line waits for that line's end.
//!    The raster, RIOT clock, DMA and pending NMI keep running while WSYNC
//!    holds the CPU. The profile uses A7800's next-line release. The
//!    schematic model clears WAIT at buffer swap near the end of picture,
//!    with RDY stopping SALLY at its next read. The precise RDY sampling,
//!    consecutive writes and NMI interaction still need real-board traces.
//!    (Single-source A7800 \[3], comparison and timing \[2]\[4]\[5]\[11],
//!    U-1815.)
//!
//! 10. **Raster output and live colour.** Swap the construction and display
//!     buffers once per line, then clear the construction buffer to cell
//!     zero. Apply the swap before any active dot on the new line. A7800
//!     swaps at dot 28 even with DMA off and clears its construction buffer
//!     for active lines. On line 16 the display buffer supplies background,
//!     so stale data from before VBLANK cannot reappear. A disabled line
//!     produces an empty buffer for its successor. The current line can
//!     still display the preceding DMA's cells, even if CTRL disabled DMA
//!     before its start. Once that buffer drains, the active window shows
//!     BACKGRND. (Official \[1]\[2], consensus for double buffering and
//!     live colour \[3]\[5], exact blank-boundary swap phase U-1816.)
//!
//!     The canonical `Aperture::FullRaster` retains all 454 dots on each
//!     line and all lines in the field. At scheduler line origin T (master
//!     ticks), dot x starts at `T + 2*x` and lasts two ticks. The x
//!     intervals are half-open. With MSTAT clear use this schedule.
//!
//!     | Dots | Region | Digital output |
//!     |---|---|---|
//!     | `[0, 27)` | Right border | border flag, black or live BACKGRND per BC |
//!     | `[27, 109)` | HBLANK | blank code |
//!     | `[109, 134)` | Left border | border flag, black or live BACKGRND per BC |
//!     | `[134, 454)` | Active window | 320 dot positions, interpreted via RM and colour registers |
//!
//!     The origin splits the physical picture at the end of its active
//!     window, so the right border follows the preceding active pixels in
//!     timestamp order. During VBLANK all dots carry the blank code. The
//!     border flag is distinct from the blank code and remains set when
//!     BC forces black. Colour kill applies to background, border and active
//!     colours. Sample RM, CK, BC, BACKGRND and the selected palette entry
//!     at the emitted dot. Two halves of a 160-mode cell have the same
//!     index under a steady RM, and a write at the intervening dot can
//!     change the latter half's output. A7800 takes both samples at its
//!     two-dot callback. The dot-grid rule preserves live writes at the
//!     granularity of the canonical output. Analog transients from colour
//!     RAM access are U-1804.
//!
//!     A7800 and js7800 start active dots at 134 in this line origin.
//!     The 1984 gate model uses another origin with HBLANK wrapping at raw
//!     dots `440..454` and `0..68`, and active at 93..413. Rotate by
//!     41 dots to align the active start with A7800. This gives the
//!     27-dot right border, 82-dot HBLANK and 25-dot left border above.
//!     A published real-console closed-caption experiment corroborates
//!     writes reaching the right border. The exact dot split derives from
//!     the gate model and remains unverified on retail NTSC and PAL boards
//!     (single-source \[3]\[5]\[11]\[12], U-1807). Cropping, composite
//!     filtering and RGB conversion are presentation operations.
//!
//! 11. **Reset and display calibration.** The reference reset clears both
//!     buffers, colours, controls, DPP, CHARBASE, live DLL state, WM and
//!     pending waits/interrupts. It starts VBLANK with DMA off. The period
//!     guide says to initialize WM explicitly with a long header. Actual
//!     power-on latch contents are U-1816 (single-source A7800 \[3],
//!     comparison \[1]\[4]\[11]). Keep the 8-bit hue/luminance code in
//!     the raster. Stock A7800's NTSC and PAL presentation palettes use
//!     Trebor's CRT V2 Warm calibration (26.7° hue steps). Its variants
//!     offer Cool (25.7°) and Hot (27.7°) for both regions. The CPS test
//!     cartridge capture shows the NTSC calibration changes as the board
//!     warms. Treat the derived RGB tables as presentation inputs from
//!     measured/calibrated consoles and their decoding assumptions. They
//!     vary with board adjustment, temperature and capture chain. No RGB
//!     phase procedure feeds back to chip timing or colour indices.
//!     (A7800 palette provenance \[3], NTSC measurement and calibration
//!     \[10], PAL calibration and cross-unit spread U-1818.)
//!
//!     `TopEmu` synthesises the NTSC end points with that Warm phase step,
//!     for eight levels L of each hue H. Y=0.05+L/8.24. For H=1..15,
//!     θ=−37°+26.7°(H−1), I=0.30 cos θ and Q=0.30 sin θ. Row zero has
//!     I=Q=0. Each channel is `floor(255 × clamp(Y+d, 0, 1)^0.9)`, where
//!     the R, G, B offsets d are those of NTSC in `top-tia` §11.
//!
//!     The PAL end points use the same recipe one hue step earlier:
//!     θ=−37°+26.7°(H−2) for H=1..15. So the PAL hue H is the NTSC hue H−1
//!     for H=2..15, PAL hue 1 is a yellow-green of its own, and only row
//!     zero is grey. The luminance codes mean the same in both regions. The
//!     chip specification gives the structure: a four-bit luminance ladder,
//!     and a subcarrier delayed by one of 15 equal steps, with hue 0 as the
//!     only code without chroma. It covers NTSC alone \[13]. The PAL order is
//!     an approximation for presentation, not a measurement of a console. It
//!     comes from the colour codes of the same scene in the NTSC and PAL
//!     releases of 36 games (medium, method and exceptions in U-1818). The
//!     PAL chart of \[10] shows the same order.
//!
//!     The presentation removes the raised black and interpolates the 16
//!     levels. The 2600 mode uses the TIA palette of `top-tia` §11.
//!
//! # Known unknowns
//!
//! - U-1804 — Colour RAM readback, open bus and live access interference.
//! - U-1805 — Former OFFSET address on retail and prototype chips.
//! - U-1806 — CTRL DMA test modes and mid-field enable/disable edges.
//! - U-1807 — Horizontal border and blanking edges, MSTAT phase and final active line.
//! - U-1808 — First DLL fetch, first DL pass and the extra frame-start clocks.
//! - U-1809 — DMA bus strobes and startup, terminator and shutdown division.
//! - U-1810 — Holey DMA costs and continuation across mixed addresses.
//! - U-1811 — Exact DMA abort and bus release under overrun.
//! - U-1812 — DLI pulse phase, first-entry DLI and the +17 compatibility charge.
//! - U-1813 — Address carries and the second byte of an indirect pair.
//! - U-1814 — RM=`01` on retail silicon and paired transparency for every mode.
//! - U-1815 — WSYNC release/RDY sampling and NMI during waits.
//! - U-1816 — Power-on state, vertical-blank buffer clearing and swap phase.
//! - U-1817 — Low-address DMA and incomplete/noncanonical list terminators.
//! - U-1818 — Palette calibration across PAL and NTSC units.
//!
//! # References
//!
//! 1. Atari, [*7800 Software Guide*, period scan](https://www.atarihq.com/danb/files/7800%20Software%20Guide.pdf).
//!    Graphics and Display (PDF pp. 2–3), display lists and modes (pp. 4–10),
//!    registers and mode table (pp. 11–17), appendices 1–4 (pp. 18–22).
//! 2. Atari guide [updated by the 7800 development community, revision 1355](https://7800.8bitdev.org/index.php?title=7800_Software_Guide&oldid=1355).
//!    Display, Display List and Display List List, Registers, Modes, appendices 1–4.
//! 3. [A7800 v5.2](https://github.com/7800-devtools/a7800/tree/4dbf85ea90fb79dbf76cb1e8184f2ac8cd205dd2).
//!    `src/mame/video/maria.cpp:58–59,98–127,135–172,175–328,330–445,461–532`
//!    for reset, low addresses, cells, DMA, output, IRQ and registers.
//!    `src/mame/drivers/a7800.cpp:117–118,459–486,503–520,548–640,641–799,801–1118,1202–1221,1248–1260,1423–1494`
//!    for clocks, timers, map, palettes, standard profiles and development overlay.
//! 4. [MAME a7800](https://github.com/mamedev/mame/tree/492ba87b59b1c76884736f05c209c36cf4d59270).
//!    `src/mame/atari/maria.cpp:129–158,166–361,364–425,441–501`,
//!    `src/mame/atari/a7800.cpp:285–317,1441–1454`.
//! 5. [ProSystem libretro](https://github.com/libretro/prosystem-libretro/tree/8a88014287c7a01cd568067e5a557d0a2b2a051f)
//!    `core/Maria.c:51–283,294–340`, `core/ProSystem.c:78–124`,
//!    `core/Region.c:34–43`. [js7800](https://github.com/raz0red/js7800/tree/2c1b91468a63dc56b6a2350c5dd3e585ed10dffe)
//!    `src/js/prosystem/Maria.js:45–52,121–218,224–298,304–403,412–533,589–644`,
//!    `src/js/prosystem/ProSystem.js:234–249,304–404`,
//!    `src/js/prosystem/Region.js:67–88`.
//! 6. `TailChao`, [SALLY/MARIA bus handoff scope capture](https://forums.atariage.com/topic/285921-bupsystem/#findComment-4201687)
//!    and [MARIA diagnostic on Rikki & Vikki](https://forums.atariage.com/topic/285921-bupsystem/#findComment-4201828),
//!    AtariAge, 2019-01-20. The diagnostic discussion also appears on page 1 of the `BupSystem` thread.
//! 7. `RevEng` and contributors, [7800 hardware facts](https://forums.atariage.com/topic/224025-7800-hardware-facts/?comment=5300975&do=findComment),
//!    AtariAge, NTSC field and clock observations.
//! 8. [PAL 454-clock, 313-line timing report](https://forums.atariage.com/topic/214384-has-anyone-worked-on-an-fpga-atari-7800/?comment=2805666&do=findComment),
//!    AtariAge, FPGA discussion.
//! 9. Jindroush, [MARIA part numbers and pinout](https://www.atarimax.com/jindroush.atari.org/7800cmar.html),
//!    2002-12-10, and [board parts](https://www.atarimax.com/jindroush.atari.org/7800chip.html).
//! 10. Trebor, [CPS diagnostic cartridge colour capture](https://www.youtube.com/watch?v=hxl9tKzpP7U)
//!     and [palette calibration documentation](https://7800.8bitdev.org/index.php/Atari_7800_Color_Documentation).
//! 11. Eagle, [*MARIA chip summary*](https://www.7800tools.com/maria_chip_summary_en.html),
//!     sections Line and frame timing, CPU registers, CTRL, DMA and DLI,
//!     and [schematic/trace discussion](https://forums.atariage.com/topic/393692-7800-software-guide-online-updates/page/2/#findComment-5914689).
//! 12. thucom, [right-border colour writes and closed-caption experiment](https://forums.atariage.com/topic/393692-7800-software-guide-online-updates/page/2/#findComment-5917256),
//!     AtariAge, 2026-11-08. Simulator columns and real-console reception
//!     have different evidence grades.
//! 13. General Computer Corporation, [*GCC1702B MARIA Chip Specification*](https://archive.org/details/GCC1702B_Maria_Chip_Specification_1984_U),
//!     1984, sections 3.5 and 3.6 and the colour delay circuit (NTSC part).
//!
//! Research provenance: Stage 1 inspected the four pinned emulator sources
//! above, the period manual, public schematic analysis and hardware reports.
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

mod chip;
mod dma;
mod raster;

pub use chip::{Beam, LINE_DOTS, Maria, Region, Zone};
pub use dma::{Cutoff, DMA_DOT, DmaAccess, DmaBus, DmaMemory, DmaPass, DmaStep, FetchKind};
pub use raster::{
    ACTIVE_DOT, ColourCode, LINE_CELLS, LineRam, PackedLineRam, RasterSpan, byte_cells,
    palette_index,
};
