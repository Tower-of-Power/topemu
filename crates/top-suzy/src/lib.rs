// SPDX-License-Identifier: MPL-2.0
//! # Suzy — VLSI VC5139-0002 (Rev 2), Atari C302284-001
//!
//! ## Used in
//!
//! Atari Lynx I and Lynx II. The VLSI package is reported on Lynx I and
//! Lynx II board C104129-001 Rev 2. The Atari package is photographed on
//! Lynx II board C104471-001. Board markings and the CPU-visible revision
//! byte are separate identifiers (single-source per board) \[11\].
//!
//! ## Overview
//!
//! Suzy is the sprite blitter, collision processor, math coprocessor and
//! control/cartridge interface. Its time unit is one 16 MHz crystal tick
//! (62.5 ns, divider 1). The 65SC02 in Mikey shares 64 KiB of DRAM with
//! Suzy. Suzy builds a 160 × 102 pen-index bitmap and parallel collision
//! bitmap in RAM. The build buffer may be read by Mikey's display DMA
//! during drawing (official) \[2\]\[3\]\[5\].
//!
//! ## Register / port map
//!
//! The CPU sees this page while MAPCTL ($FFF9) bit 0 is clear. When set,
//! the CPU sees DRAM at the same addresses. Suzy's own accesses always
//! address physical DRAM and wrap at 16 bits (official, consensus)
//! \[1\]\[5\]\[6\]. The table uses $FC-relative offsets. Unsupported
//! reads return $FF in the reference. Writes to holes and R-only fields
//! are ignored. Electrical open-bus behavior remains unmeasured.
//!
//! Reset values below are Gearlynx's. The period map leaves the word
//! array, SPRCTL0/1, SPRCOLL and SPRINIT undefined, with only selected
//! SPRSYS bits guaranteed clear. Software initializes those fields.
//! All word bits are accessible. The low byte is even-addressed. A CPU
//! low-byte write clears the complete high byte. A high-byte write
//! preserves the low byte (official, single-source for reset fill and
//! full alias decode) \[1\]\[5\]\[8\]. See U-2230 and U-2231.
//!
//! ```text
//! Offsets  Access Reset Description
//! 00–01    R/W    0000  TMPADR     Temporary processing address
//! 02–03    R/W    0000  TILTACUM   Tilt accumulator
//! 04–05    R/W    0000  HOFF       World X at left of build window
//! 06–07    R/W    0000  VOFF       World Y at top of build window
//! 08–09    R/W    0000  VIDBAS     Video build buffer base
//! 0A–0B    R/W    0000  COLLBAS    Collision build buffer base
//! 0C–0D    R/W    0000  VIDADR     Video address work word
//! 0E–0F    R/W    0000  COLLADR    Collision address work word
//! 10–11    R/W    0000  SCBNEXT    First/next SCB pointer
//! 12–13    R/W    0000  SPRDLINE   Source line record pointer
//! 14–15    R/W    0000  HPOSSTRT   Reference X, then working X
//! 16–17    R/W    0000  VPOSSTRT   Reference Y, then rebased Y
//! 18–19    R/W    0000  SPRHSIZ    Horizontal size, unsigned 8.8
//! 1A–1B    R/W    0000  SPRVSIZ    Vertical size, unsigned 8.8
//! 1C–1D    R/W    0000  STRETCH    Signed 8.8 size increment
//! 1E–1F    R/W    0000  TILT       Signed 8.8 horizontal increment
//! 20–21    R/W    0000  SPRDOFF    Current source record offset
//! 22–23    R/W    0000  SPRVPOS    Working Y
//! 24–25    R/W    0000  COLLOFF    Signed SCB-to-depository displacement
//! 26–27    R/W    0000  VSIZACUM   Vertical size accumulator
//! 28–29    R/W    0000  HSIZOFF    Horizontal size accumulator initial value
//! 2A–2B    R/W    0000  VSIZOFF    Vertical size accumulator initial value
//! 2C–2D    R/W    0000  SCBADR     Current SCB address
//! 2E–2F    R/W    0000  PROCADR    Source processing pointer
//! 30–3F     —       FF  Hole
//! 40–51    R/W    0000  Mirrors of 00–11
//! 52       R/W      00  MATHD (12) C:D low, clears C
//! 53       R/W      00  MATHC (13) C:D high, conditions C:D sign
//! 54       R/W      00  MATHB (14) A:B low, clears A
//! 55       R/W      00  MATHA (15) A:B high, conditions A:B sign; starts multiply
//! 56       R/W      00  MATHP (16) N:P divisor low, clears N
//! 57       R/W      00  MATHN (17) N:P divisor high
//! 58–5F    R/W    0000  Mirrors of 18–1F
//! 60       R/W      00  MATHH (20) E:F:G:H low, clears G
//! 61       R/W      00  MATHG (21) E:F:G:H byte 1
//! 62       R/W      00  MATHF (22) E:F:G:H byte 2, clears E
//! 63       R/W      00  MATHE (23) E:F:G:H high; starts divide
//! 64–6B    R/W    0000  Mirrors of 24–2B
//! 6C       R/W      00  MATHM (2C) J:K:L:M low, clears L and math warning
//! 6D       R/W      00  MATHL (2D) J:K:L:M byte 1
//! 6E       R/W      00  MATHK (2E) J:K:L:M byte 2, clears J
//! 6F       R/W      00  MATHJ (2F) J:K:L:M high
//! 70–7F     —       FF  Hole
//! 80       W        00  SPRCTL0   Source depth, flips and type
//! 81       W        00  SPRCTL1   Encoding, reload, skip and start quadrant
//! 82       W        00  SPRCOLL   Per-sprite collision control and ID
//! 83       W        00  SPRINIT   Initialization/test control
//! 84–87     —       FF  Hole
//! 88       R        01  SUZYHREV  Hardware revision byte, both models
//! 89        —       FF  SUZYSREV  Reserved software revision address
//! 8A–8F     —       FF  Hole
//! 90       W        00  SUZYBUSEN Bus permission, bit 0
//! 91       W        00  SPRGO     Start/stop bit 0 and EVERON enable bit 2
//! 92       R/W      00  SPRSYS    Distinct read status and write controls
//! 93–AF     —       FF  Hole
//! B0       R      pins  JOYSTICK  D-pad, options and action buttons
//! B1       R      pins  SWITCHES  Cart signals and Pause; 00 at reference idle
//! B2       R/W    cart  RCART0    8-bit data, active-low CART0 strobe
//! B3       R/W    cart  RCART1    8-bit data, active-low CART1 strobe
//! B4–BF     —       FF  Hole
//! C0        —       FF  LEDS      Development hardware
//! C1        —       FF  Reserved
//! C2–C3     —       FF  Parallel port status/data, development hardware
//! C4        —       FF  HOWIE     Development hardware
//! C5–FF     —       FF  Hole (C5 reserved)
//! ```
//!
//! Every read at $FC40–$FC6F uses the corresponding $FC00–$FC2F byte.
//! Writes to the named math addresses use the same physical storage with
//! the effects shown above. A low-page write updates storage alone.
//! Write-only sprite and bus controls read $FF. The period development
//! map also assigns active-low LED outputs at C0, parallel direction/busy
//! status in C2 bits 7/6, and data bytes at C3 and C4. Production uses
//! the unmapped reference values above (official, single-source for
//! decode) \[1\]\[5\]\[8\].
//!
//! | Bit | SPRCTL0 write | SPRCTL1 write | SPRCOLL write |
//! |---:|---|---|---|
//! | 7 | source depth high bit | 1 totally literal, 0 packed stream | reserved |
//! | 6 | source depth low bit | broken shifter sizing selector, use 0 | reserved |
//! | 5 | horizontal flip | reload depth high bit | `DONT_COLLIDE`, 1 disables this sprite's collision |
//! | 4 | vertical flip | reload depth low bit | reserved |
//! | 3 | reserved | 1 retain pen table, 0 reload | collision ID bit 3 |
//! | 2 | type bit 2 | 1 skip SCB after the link fetch | collision ID bit 2 |
//! | 1 | type bit 1 | 1 start up, 0 down | collision ID bit 1 |
//! | 0 | type bit 0 | 1 start left, 0 right | collision ID bit 0 |
//!
//! Source depth encoding 0–3 means 1–4 bpp. SPRINIT assigns bits 7–5 to
//! FC1/FC2/FC3 and 3–0 to AC1/AC2/AC3/AC4. Bit 4 is reserved. The
//! period initialization is $F3 after at least 100 ms of power-up. The
//! reference stores SPRINIT without timing effects and uses adder sizing
//! for either SPRCTL1 bit 6. SPRGO bit 1 and bits 7–3 and SUZYBUSEN bits
//! 7–1 have no defined function (official, single-source for unsupported
//! modes) \[1\]\[2\]\[5\]. See U-2232.
//!
//! | Bit | SPRSYS read | SPRSYS write |
//! |---:|---|---|
//! | 7 | `MATH_IN_PROGRESS` | SIGN, signed multiplication |
//! | 6 | Math warning, accumulator carry-out or divide by zero | ACCUMULATE |
//! | 5 | Last carry | `DONT_COLLIDE` for all sprites |
//! | 4 | VSTRETCH state | VSTRETCH selection |
//! | 3 | LEFTHAND state | LEFTHAND selection |
//! | 2 | UNSAFE access latched | Write 1 to clear UNSAFE |
//! | 1 | STOPONCURRENT requested | STOPONCURRENT selection |
//! | 0 | `SPRITE_IN_PROGRESS` | Ignored |
//!
//! ## Behaviour and quirks
//!
//! 1. **SCB fetch and retention** (consensus) \[1\]\[2\]\[5\]\[6\].
//!    Fields are consecutive, words little-endian. SKIP consumes only the
//!    five-byte prefix, changes the control latches and advances the list.
//!    Active SCBs read the position and data pointer, then the selected
//!    size block and pen table. A link anywhere in $0000–$00FF terminates
//!    before fetching a header. A new run consumes the current SCBNEXT.
//!
//!    | SCB offset | Field |
//!    |---:|---|
//!    | 0, 1, 2 | SPRCTL0, SPRCTL1, SPRCOLL |
//!    | 3–4 | SCBNEXT |
//!    | 5–6 | SPRDLINE |
//!    | 7–8 | HPOSSTRT |
//!    | 9–10 | VPOSSTRT |
//!    | 11–14 | SPRHSIZ and SPRVSIZ if reload depth ≥ 1 |
//!    | 15–16 | STRETCH if depth ≥ 2 |
//!    | 17–18 | TILT if depth = 3 |
//!    | 11, 15, 17 or 19 | First pen-table byte for depth 0, 1, 2 or 3 if reload enabled |
//!
//!    At depth 0 retain both sizes, including previous stretch updates.
//!    Omitted stretch and tilt are zero for active SCBs. The 8-byte
//!    table supplies 16 mappings regardless of depth, high nibble first.
//!    Reuse retains all entries across SCBs and lists. If the first
//!    palette address ends in $FA, only 6 bytes load, leaving indices
//!    C–F from the old table. The reference initializes an identity
//!    table and charges 8 ticks even for the faulty reload. Felix loads
//!    all eight bytes (official for the page bug, single-source for reset
//!    and timing) \[4\]\[5\]\[6\]. See U-2230 and U-2233.
//!
//! 2. **Source records and packets** (official and consensus for legal
//!    streams, single-source for exact truncation) \[2\]\[5\]\[6\].
//!    The byte at SPRDLINE is an unsigned displacement relative to its
//!    own address. Zero ends the sprite. One advances to the next
//!    quadrant and consumes just the offset byte. A value 2–255
//!    bounds the following 1–254 data bytes. Data is read MSB first
//!    and each generated copy starts at the first payload byte.
//!    Totally literal uses consecutive bpp-bit indices, including zero.
//!    Packed uses a one-bit literal selector and a four-bit count minus
//!    one. Selector 1 consumes that many indices; selector 0 consumes
//!    one index and repeats it. An all-zero header ends the row, so a
//!    one-pen run uses a literal packet. Packets have no byte alignment.
//!    A packed empty row can be offset 2 with payload $00. The reference
//!    stops a field if its width is greater than or equal to remaining
//!    bits. A final field ending exactly on the last bit is dropped.
//!    Include a zero pad byte in the offset when a meaningful final
//!    bit would land there. See U-2234.
//!
//! 3. **Geometry and clipping** (consensus for ordinary adder and
//!    clipping behavior, single-source for exact flip and transform
//!    phase) \[2\]\[5\]\[6\]. Subtract HOFF and VOFF from the
//!    starting coordinates in 16 bits and read the results as signed.
//!    The drawable window is X=0–159, Y=0–101. Quadrants follow
//!    down-right, up-right, up-left, down-left, rotating the order to
//!    the SPRCTL1 start corner. Flips reverse physical directions while
//!    keeping record order. When an axis runs opposite the first
//!    quadrant, shift its origin one pixel in that opposite direction.
//!    Offset 1 resets Y and the vertical accumulator for the new quadrant.
//!
//!    Seed the horizontal accumulator per destination row and the vertical
//!    accumulator per quadrant with HSIZOFF/VSIZOFF for logical right/down,
//!    and zero for left/up. Gearlynx uses the pre-flip directions for
//!    these choices. Normal software uses $007F. For each source record
//!    add VSIZ in 16 bits, take the high byte as the number of copies
//!    and retain the fraction. For each decoded source pen add HSIZ,
//!    emit the integer count and retain the low byte. Gearlynx retains
//!    the full horizontal carry beyond 16 bits. $0100 gives unit scale.
//!    A record with zero copies skips the payload and row transforms.
//!    See U-2235 and U-2236.
//!
//!    After each generated row, advance Y in its current direction,
//!    add STRETCH to horizontal size and add TILT to the 16-bit tilt
//!    accumulator. Apply its signed high byte to working X and keep
//!    the low byte. Gearlynx starts tilt at zero for each active SCB
//!    and carries changed X and the tilt fraction across quadrants.
//!    VSTRETCH adds STRETCH times the generated-row count to VSIZ at
//!    end of the source record. A row headed away horizontally skips
//!    data. A vertically rejected direction advances geometry for all
//!    copies without decoding. A prefix moving toward the window decodes
//!    normally. At the outgoing edge Gearlynx counts the first clipped
//!    output, then still decodes the suffix without output-pipeline
//!    counts or buffer transactions. The performance guide describes
//!    stopping the row there. See U-2236 and U-2237 \[5\]\[8\].
//!
//! 4. **Video, collision and depository** (consensus for pen operations,
//!    official for depository polarity, single-source for transaction
//!    order) \[2\]\[4\]\[5\]\[6\]\[7\]\[8\]. For each in-bounds pixel both
//!    buffers use base + 80 × Y + floor(X/2), high nibble at even X.
//!    The other nibble survives. Classify the remapped pen. O replaces
//!    video, T preserves it, X XORs it. W stores the sprite's ID without
//!    recording the old ID. D detects the old ID and writes the new one.
//!    P preserves collision RAM with a modeled read budget. A dash
//!    disables collision for that pen.
//!
//!    | Type | Operation | 0 | E | F | 1–D |
//!    |---:|---|---|---|---|---|
//!    | 0 | Background | O/W | O/P | O/W | O/W |
//!    | 1 | Background Non-Colliding | O/– | O/– | O/– | O/– |
//!    | 2 | Boundary Shadow | T/– | O/P | T/D | O/D |
//!    | 3 | Boundary | T/– | O/D | T/D | O/D |
//!    | 4 | Normal | T/– | O/D | O/D | O/D |
//!    | 5 | Non-Colliding | T/– | O/– | O/– | O/– |
//!    | 6 | XOR Shadow | T/– | X/P | X/D | X/D |
//!    | 7 | Shadow | T/– | O/P | O/D | O/D |
//!
//!    Background can seed a nonzero collision ID and pen E still writes
//!    video. Pen F can be invisible and still collide. The E behavior
//!    on Background and XOR Shadow is a documented silicon error.
//!    Either `DONT_COLLIDE` removes collision-buffer work and the maximum-ID
//!    store. For active types 2, 3, 4, 6 and 7 with collision enabled,
//!    write the maximum prior 4-bit ID (initially 0) as a full byte at
//!    SCBADR + COLLOFF at sprite end. No same-ID filter applies. Gearlynx
//!    updates collision RAM before video at each generated pixel. See
//!    U-2238 for overlapping destinations and bus visibility.
//!
//!    When SPRGO bit 2 is set, after the collision store if any, change
//!    only depository bit 7. Clear it for any in-window generated pixel
//!    and set it when none reached the window. An in-window transparent
//!    pen qualifies. This applies with collision disabled and to types
//!    0, 1 and 5. A skipped SCB changes neither field. Felix sets bit 7
//!    on its visible path and omits the independent read/modify/write.
//!    Gearlynx follows the documented polarity. See U-2239 \[4\]\[5\]\[6\].
//!
//! 5. **Start, suspend and stop** (official, with portions reported
//!    hw-measured on Lynx I/II) \[2\]\[3\]\[5\]\[6\]\[8\]. Write SPRGO
//!    with bit 0 set to start and assert sprite busy even without bus
//!    permission. If the initial link is terminal, Gearlynx completes
//!    immediately. Any SPRGO write clears STOPONCURRENT. Writing bit 0
//!    clear aborts a busy run and signals completion. STOPONCURRENT
//!    holds the next pointer and ends after the current SCB and its
//!    depository, including the skip path. A subsequent start begins a
//!    new run from that pointer. Clearing SUZYBUSEN retains render
//!    state, and setting it grants eligibility.
//!
//!    Mikey SDONEACK ($FD90) clears its persistent done wake latch on
//!    any write. CPUSLEEP ($FD91) can halt the CPU without changing
//!    sprite busy. Gearlynx admits a zero write only with sprite busy,
//!    permission set, done clear and no enabled pending Mikey IRQ.
//!    Completion sets done, clears sprite busy and SPRGO bit 0 and
//!    wakes CPU without asserting a timer IRQ. An enabled pending IRQ
//!    can prevent sleep or wake CPU independently of the CPU I flag.
//!    IRQ wake suspends the list while CPU owns the bus. Clearing the
//!    IRQ and sleeping again resumes it without SDONEACK. Preserve the
//!    partial record, accumulator, buffered data and unspent timing
//!    when ownership changes. Reference launches can acknowledge either
//!    before or after SPRGO if acknowledged before sleep. See U-2240
//!    and U-2241 for simultaneous edges and release timing.
//!
//! 6. **Bus work in master ticks**. This is the provisional Gearlynx
//!    contract with LegacySpriteRendering=false, explicit ConsoleType=1
//!    or 2, RunAhead=0 and SoftPatching=false. Keep two overlapping
//!    budgets (RAM and internal work) and separately charged serial
//!    work. Charge each increase in the greater of the two budgets
//!    at the point it becomes due. Final totals alone cannot reproduce
//!    pause/resume at intermediate events. The table gives reference
//!    charges, not isolated physical strobe durations (single-source
//!    unless stated) \[2\]\[5\]\[6\]\[8\].
//!
//!    | Work | Reference charge |
//!    |---|---|
//!    | SCB prefix | 5 bytes × 2 = 10, including SKIP |
//!    | Active mandatory fields | 6 bytes × 2 = 12 |
//!    | Optional words | 0/8/12/16 for depth 0/1/2/3 |
//!    | Pen table | 8 if loaded including $xxFA, 0 if retained |
//!    | Active SCB other than list's first | 35 startup ticks |
//!    | Line offset byte | 2, or 5 for later totally literal 1-bpp drawable records once a row decoded data in that SCB |
//!    | Terminal or quadrant control offset | Another 54. If offset 0 leads directly to an active SCB, charge 6 (48 overlap). Charge 54 on skip or stop. |
//!    | Drawable source bytes | 10 on first byte of every four-byte group including partial groups. Add 1 at counts 16, 24, … for warm totally literal 4 bpp. |
//!    | Offset with zero vertical copies | 18 after the offset, with zero payload reads and transforms |
//!    | Vertically rejected direction | Offset only, with geometry updates folded across the generated copies |
//!    | Other fully rejected rows | 46 per rejected output row plus enabled transform costs, with zero source/video/collision accesses |
//!    | Transform | 8 per generated row at depth ≥2. Another 18 at depth 3 unless an LCD grant occurred in that row. |
//!    | Video, totally literal 2–4 bpp | 4/2/2/2 per successive destination byte slot, repeating. At warm row end add 2 per occupied slot in groups requiring both read and write. |
//!    | Video, packed or totally literal 1 bpp | 10 for first read-only or write-only use of a group and 8 more for the first complementary use. The initial group-0 use at 1 bpp is covered by setup. |
//!    | XOR | 2 on odd-numbered in-window outputs that XOR, counting from 1. Warm repeated 4-bpp literal expansion instead adds 2 × ceil(generated outputs / 2) to row readiness. |
//!    | Collision | 10 per screen group for clear/write-only or preserve/read-only, 18 for detect/write, 8 to add the complementary operation after an initial preserve or write when applicable |
//!    | Depository | 0 incremental ticks for the collision store and 0 for the EVERON read/modify/write. Apply the memory effects at sprite end. |
//!
//!    For a first, depth-1 active SCB with a fresh palette and an
//!    immediate terminal data offset, setup costs 38 ticks (10 + 12 +
//!    8 + 8) and the offset/control stage costs 56 (2 + 54).
//!    That is 94 Suzy ticks before completion in the absence of bus
//!    contention. CPU MMIO costs are separate \[5\].
//!
//!    Hardware totals support the 4/2/2/2 cadence, roughly 10/18 collision
//!    budgets, setup and approximately 46.5-tick horizontal rejection.
//!    These are process measurements. An ordinary visible row contributes
//!    60 to the bus budget. Packed repeated copies, or a packed row with
//!    warm history at unit horizontal scale, start at 12 bus and 24
//!    internal. The first run packet in a warm unit-scale row adds 60
//!    bus ticks. Warm history means a prior row in this SCB that decoded
//!    data, or warm state carried in by an active link. A repeated copy
//!    also qualifies as warm. A launch or skip discards warm history.
//!    The 70-tick internal base applies to 1-bpp or 3-bpp literal with
//!    a repeated copy or inherited link state, plus later 1-bpp rows
//!    after successful decoding. It also applies to 2-bpp repeated
//!    copies whose scaled count of 4 × payload bytes − 1 source pens
//!    fits the horizontal span to the outgoing edge \[5\]\[8\].
//!
//!    Let S count decoded pens, O count generated outputs through the
//!    first outgoing clipped output, and V count only in-window outputs,
//!    including transparent pens. Ordinary internal work is
//!    ceil(5 × max(S,O)/2), plus the base and packet costs. Warm literal
//!    1 bpp uses 4 × floor(max(S,O)/2) above three pens/outputs and zero
//!    up to three. Eligible repeated/linked literal 2 bpp uses
//!    2 × max(S,O) + floor(S/6). Repeated/linked literal 3 bpp uses
//!    2 × max(S,O) + floor(S/4), discarding the two-tick builder work
//!    at the first outgoing clipped output. A hidden incoming prefix
//!    increments O without V. The outgoing suffix can still increment S
//!    and fetch source bytes. It adds no video or collision transactions.
//!
//!    For warm totally literal 4 bpp, use the larger of source and
//!    output readiness. Source readiness is ceil(5S/2), less 8 when V
//!    is nonzero and the value is at least 8. Output readiness for
//!    expansion (HSIZ > $0100 and O > S) is 72 + 2O. Otherwise it is
//!    60 + floor((bytes fetched + 8)/8) + ceil(5O/2). Collision can raise
//!    readiness to 78 + 2O + 5 per occupied pipeline collision group,
//!    plus 8 for each complete detect/write group outside type 0.
//!    Packed adds 3 to that collision budget if the first group has
//!    activity, and 10 otherwise. Lower-depth collision uses the same
//!    collision readiness at row completion when groups were accumulated.
//!    Lower-depth literal expansion outside type 0 also adds an 11-tick
//!    serial penalty for odd first visible X when the row ends naturally
//!    with collision work. See U-2242–U-2245 \[5\].
//!
//!    The video merger's groups are relative to traversal. Use groups
//!    of eight in-window outputs for packed, eight generated outputs for
//!    literal 1 bpp, and four destination byte slots for literal 2–4 bpp.
//!    Charge a slot on odd X when drawing right and even X when drawing
//!    left. The reference caps video mask accounting at 32 groups and
//!    reconciles literal read/write groups 0–19 at warm row end.
//!    Collision tracks both screen groups (X divided by eight) and
//!    pipeline groups (in-window outputs grouped in eights).
//!    Use the table's full collision charge when it is serial. Accumulate
//!    it in the bus budget instead for totally literal lower depths and
//!    repeated 4-bpp expansion or packed 4-bpp copies. For the latter
//!    packed case halve the bus addition, rounding down. Lower-depth
//!    expansion suppresses the addition when occupied screen groups
//!    outnumber occupied pipeline groups. Preserve pens of type 0 can
//!    add a read to an existing write group. Preserve pens of types 2,
//!    6 and 7 only open a group if neither use has been charged. A warm
//!    packed row with more screen than pipeline groups adds half of
//!    10 for Background or a final pen E in a preserve type, and half
//!    of 18 otherwise \[5\].
//!
//!    Packed command cost is 4 per recognized nonzero header, or
//!    alternately 1/2 for repeated expanded rows. A warm packed
//!    unit-scale row uses internal readiness 72 + 2O + command cost
//!    plus exposed builder stalls. While no run packet has occurred,
//!    also compare with 72 + ceil(5S/2) + half the command cost, less
//!    the positive part of 16 minus half the command cost. Apply that
//!    deduction at finalization when O is a multiple of eight.
//!    Each literal packet of count n contributes a signed builder excess
//!    of 2 + ceil(5n/2) − (4 + 2n). At a literal-run boundary after a
//!    run packet is seen, compare positive excess with free words in
//!    the eight-word FIFO at O modulo 16. Add excess above free words
//!    when there was no visible drain, or excess exceeded 9 for a
//!    literal run starting at O = 0 (8 otherwise). The free count is
//!    eight at phase zero, otherwise eight minus ceil(phase/2).
//!    At row end, output readiness gains phase+1 if O modulo eight
//!    is odd, or max(0, phase−2) if even. A granted LCD burst in a
//!    pure-literal packed row also adds 38 plus half the command cost
//!    to the bus budget, reduced by half the positive FIFO deduction
//!    above when O is a multiple of eight \[5\].
//!
//!    End stages apply once. At warm 1-bpp literal row end, charge
//!    2 internal for odd max(S,O) when natural EOF or at least three
//!    bytes were read. Add 6 for a traversal-relative partial destination
//!    byte, or 4 for a complete natural tail with even max(S,O).
//!    A regularly clipped row with an odd visible width also adds 6
//!    when floor((width−1)/16) is odd. A warm 2–4-bpp literal row with
//!    video activity charges a partial last byte as one extra slot that
//!    needs a read. A warm packed partial tail gains 4 for a final
//!    written group without a read. Regularly clipped warm packed rows
//!    add 6 and another 5 for a partial video group with a non-Background
//!    collision write. Add 4 for a warm natural 4-bpp XOR row with a
//!    complete final byte, O > 16 and final pen other than 0 or E.
//!    Partial means the last output used the first nibble in traversal
//!    order. Use the outgoing edge as the last in-window position on
//!    regular clipping \[5\].
//!
//!    **Felix comparison.** The coroutine yields per byte for SCB and
//!    line offsets (5 ticks), per four-byte source/palette fetch
//!    (5 + 3P), per video byte write or depository store (5), per video
//!    merge/XOR (5 + P), and per four-byte collision merge (5 + 7P).
//!    P is 4 with CPU sequential mode enabled, 5 with it disabled.
//!    At P=4 the five-byte prefix is 25 ticks, a read-four is 17, a video
//!    merge is 9 and collision merge is 33. Its coordinator consumes
//!    each request as a unit, stops dispatch on IRQ and resumes the same
//!    coroutine when allowed. Clipping has no standalone per-pixel cost,
//!    but the coroutine can still fetch data and flush a row. This
//!    corroborates transaction shapes, with different timing and no
//!    equivalent overlapping readiness budgets. Gearlynx uses no MAPCTL
//!    bit-7 multiplier or general page-break surcharge for Suzy. Its
//!    $xxFA exception and effective process budgets above remain the
//!    reference. Mikey CPU page-mode captures constrain CPU accesses.
//!    See U-2242, U-2244 and U-2246 \[5\]\[6\]\[9\].
//!
//!    Legacy comparison. Mednafen charges a fixed access budget during
//!    bulk painting. MAME performs the draw and schedules completion
//!    from a memory access count. Both provide semantic comparison
//!    without independent arbitration timing evidence \[12\]\[13\].
//!
//! 7. **Bus ownership and scheduling boundaries** (official priority
//!    and upper bound, hw-measured LCD/DRAM context, single-source for
//!    inferred grant placement) \[3\]\[5\]\[6\]\[8\]\[9\].
//!    Bus priority is display, refresh, CPU, then Suzy. The period
//!    maximum request-to-grant delay is 40 ticks (up to 30 for a safe
//!    process boundary and 10 for the handshake). No fixed CPU-wake
//!    delay is established. Gearlynx hands off at the sampled sleep/IRQ
//!    transition and does not add a separate fixed release charge.
//!    Mikey schedules ten eight-byte display requests per visible line,
//!    with the last regular burst feeding the next line, plus a separate
//!    line-0 prefetch at Timer 0 borrow. Requests start 12 ticks after
//!    active transfer starts, repeat every 192 ticks and charge 28. Mikey
//!    samples bytes when it services a burst. Gearlynx
//!    carries its stolen-time notification to the next Suzy clock slice,
//!    so the notification's grant phase and the LCD read point are
//!    distinct. Do not shift the displayed data read to match the
//!    later accounting notification. VBlank/disabled-display refresh
//!    charges 4 ticks per 256 with the phase reset on the display line
//!    event. Enabled visible DMA coalesces refresh. Gearlynx injects
//!    standalone refresh into the ordinary clock budget (including
//!    elapsed Suzy credit), without posting it as a 28-tick stolen
//!    burst. Keep the refresh event as a boundary even in that model.
//!
//!    Queue LCD stolen ticks. A grant consumes up to 28 pending ticks.
//!    At the start of row painting with no decoded row history, defer
//!    a normal grant until eligible. A normal grant adds 10 overhead
//!    on a cold non-paint sprite phase, or on the first grant of a
//!    started unit-scale literal 1-bpp row. During painting, it lets
//!    floor(10 × granted/28) ticks overlap internal work, adding the
//!    same amount to the row's bus budget. A cold merger can also
//!    grant at a nonzero multiple of eight in-window outputs, paying
//!    10 overhead with zero overlap.
//!
//!    An expanded row at payload start can instead expose an explicit
//!    grant. Bound internal overlap by the larger of source and output
//!    work already available. Output room is two ticks per pending
//!    output, limited by free eight-word FIFO capacity after pending
//!    outputs occupy ceil(pending/2) words. Include pending repeats in
//!    the packed run, and close this output window on the occupied
//!    16-output turnover. Source room represents buffered bits plus
//!    bytes up to the next four-byte refill, capped by record end,
//!    with the final bit excluded and converted at that row's depth
//!    and decoder rate. Use it when source symbols can proceed (no
//!    waiting literal output, or packed). Cap it at 10 for literal
//!    2 bpp. For literal 4-bpp expansion through the first 24 forecast
//!    output positions, give two ticks per output up to the next
//!    eight-output merger boundary only if buffered pens can reach
//!    that boundary. Defer the grant if neither window has work.
//!    Otherwise overlap at most the granted time. For unprimed literal
//!    4-bpp expansion the handshake cost is the positive part of
//!    10 minus the window. Eight in-window outputs prime it. See
//!    U-2241 and U-2247 for measured limits of this schedule \[5\].
//!
//!    **Batching rule (inferred from the observable reference state).**
//!    Retire zero-cost transitions in order. When a phase creates
//!    timing debt, carry any remainder across cuts and retire the
//!    next transition only with a positive remaining tick budget.
//!    Following the reference, apply a phase's memory effects at its
//!    entry and charge its debt before the following transition.
//!    A batched span must produce the same ordered RAM effects,
//!    accumulated debt and intermediate state at every reachable cut.
//!    Bound a span by the earliest of these events \[5\]\[6\].
//!
//!    - An SCB header, optional-field or palette fetch, skip, SCB link
//!      or stop decision, quadrant transition or source record boundary.
//!    - A source refill or change of packet kind, scaling count, clip
//!      state, transform stage or FIFO readiness that can change the
//!      next RAM request or grant. Runs of identical work can advance
//!      by counts between these boundaries.
//!    - A collision/video read or write that can alias live SCB,
//!      source, video, collision or depository bytes. Preserve stream
//!      order even with no bus competitor if a later read can see an
//!      earlier write. Keep depository replacement before EVERON and
//!      before next-SCB fetch.
//!    - Display prefetch/DMA, its request/grant/release, refresh, and any
//!      timer, serial or external event able to assert/clear effective
//!      IRQ. Deliver IRQ enable/pending and CPU wake before dispatching
//!      further Suzy work at the reference's sleeping-CPU cut.
//!    - CPU or external shared-bus access, bus permission or ownership
//!      changes, CPU sleep/ack/reset, forced stop, sprite completion,
//!      math trigger/completion and any visible status or RAM sample.
//!    - Raster line/VBlank/frame cut, input sample, scheduler deadline,
//!      debugger/watchpoint or savestate observation. Capture the
//!      partially consumed record, transform and pending RAM/timing
//!      state if the operation straddles the cut.
//!
//!    Independent clipped spans and uniform runs can be counted to the
//!    next cut if their byte/packet/scale counters produce identical
//!    budget increases. Keep individual commits where an observer can
//!    read partial RAM. The reference's renderer supplies ordering at
//!    its modeled cuts; the `DSLogic` captures have RAS/CAS and address
//!    probes but lack write enable, data and request/grant/IRQ signals.
//!    Therefore the precise silicon commit edge and all hardware wait
//!    combinations remain U-2238, U-2241, U-2244, U-2246 and U-2247.
//!
//! 8. **Math unit and access hazards** (official and consensus for
//!    command addresses, basic arithmetic and nominal latency,
//!    single-source for unsafe behavior and status differences)
//!    \[1\]\[4\]\[5\]\[6\]\[7\]\[8\].
//!
//!    - Multiply starts on a write to A ($FC55). Multiply A:B by C:D,
//!      both 16-bit, and publish the 32-bit product in E:F:G:H, where
//!      the first letter is most significant. Write a low byte before
//!      its high byte. With SIGN enabled, writes to C and A each
//!      convert their current operand to magnitude in place and latch
//!      its sign. SIGN is sampled on the high-byte write and on the
//!      multiply trigger. Low-byte and direct word-alias writes do
//!      not rerun sign conversion. Thus replacing D alone after
//!      C:D=$FFFF was converted retains the negative latch, even
//!      though replacing D clears C. With D=$05 and A:B=$0003 the
//!      resulting product is $FFFFFFF1. $8000 counts as positive
//!      ($8000 × $0002 gives $00010000). Zero counts as negative and
//!      can leave a stale sign on a later partial write. On a
//!      negative product, set last carry if the magnitude was nonzero.
//!    - ACCUMULATE adds the 32-bit product bit pattern to J:K:L:M
//!      modulo 2³². In that mode the unsigned carry-out replaces
//!      both last carry and math warning. The reference leaves an
//!      old warning unchanged for a multiply without accumulation.
//!      Writing M clears the warning and L. In contrast, Felix clears
//!      warning on multiply and uses an accumulator sign-bit change
//!      for its carry test. The vendor warns that subsequent accesses
//!      can destroy the overflow indication. Capture status before
//!      touching the register array.
//!    - Divide starts on a write to E ($FC63). The unsigned 32-bit
//!      E:F:G:H dividend and unsigned 16-bit N:P divisor yield the
//!      quotient in A:B:C:D and remainder in L:M, with J and K
//!      cleared. G:H is the low half of the dividend. Valid division
//!      clears warning and sets last carry if the remainder is
//!      nonzero. There is no quotient overflow for a nonzero divisor
//!      at these widths. A zero divisor writes $FFFFFFFF and remainder
//!      zero and sets warning and carry. SIGN and ACCUMULATE do not
//!      affect division. The period manual warns of bad remainder
//!      cases, and the same-author test flags $0000FFFF / $00FF as
//!      broken on hardware while expecting $00000101 and remainder
//!      zero. Gearlynx and Felix compute the ordinary remainder. No
//!      named silicon trace establishes the bad value or a timing
//!      variation for that operand pair.
//!    - Busy starts on the command and nominally clears after 44
//!      ticks for unsigned multiply without accumulation, 54 if
//!      SIGN or ACCUMULATE is set, and 176 + 14 × leading-zero count
//!      of unsigned N:P for divide (176–386 for nonzero, 400 for zero).
//!      Gearlynx and Felix expose result bytes at trigger, while
//!      Holani commits at completion. Gearlynx decrements the math
//!      countdown in the Suzy clock slice, with no update when a
//!      sleeping CPU wakes in Mikey's part of that slice. Do not
//!      infer silicon publication from early emulator reads.
//!    - Gearlynx sets UNSAFE on a math trigger and on any CPU access
//!      at $FC00–$FC83 while math or sprites are busy. It still
//!      performs the normal access, and a new command replaces the
//!      pending countdown. Completion clears busy and leaves UNSAFE
//!      set until written clear. The period manual warns that unsafe
//!      SCB/math accesses, math concurrent with sprites, and consecutive
//!      Suzy CPU accesses can corrupt chip state. Those electrical
//!      effects and exact early results remain U-2248. Work-register
//!      exposure on IRQ wake also needs U-2231 and U-2241.
//!
//! 9. **Input and cartridge ports** (official pin assignment, single-source
//!    for unused switch inputs and guard behavior) \[1\]\[3\]\[4\]\[5\].
//!    In conventional physical orientation B0 ($FCB0) bits 7–4 are
//!    up/down/left/right, followed by Option 1, Option 2, inside (B)
//!    and outside (A). All are active high. The period drawing calls
//!    that orientation LEFTHAND=1 and reverses the four direction bits
//!    for LEFTHAND=0. Gearlynx's unrotated host mapping instead maps
//!    those four high bits in that order at LEFTHAND=0 and swaps
//!    7↔6 and 5↔4 at LEFTHAND=1. Use that mapping from logical host
//!    control names for oracle comparisons. Option/action bits do
//!    not swap. The reference applies the directional mapping when
//!    the host edge is received, so toggling the bit with a key held
//!    does not retroactively rewrite the sampled register. LEFTHAND
//!    does not rotate the video bitmap. Mikey's DISPCTL FLIP is an
//!    independent display-side control. SWITCHES bit 0 is active-high
//!    Pause, bits 1/2 are CART0/CART1 I/O-inactive indicators in the
//!    period map, and bits 3–7 are zero. Gearlynx leaves the cart
//!    indicators zero in ordinary input, while Holani initializes
//!    them to one. See U-2249.
//!
//!    RCART0/1 select byte banks through the corresponding cartridge
//!    strobe. The external address combines an eight-bit shift
//!    register with the board-selected low bits of a shared 11-bit
//!    counter. Mikey's strobe holds the counter reset while asserted
//!    and shifts a bit on the rising edge. Each real port read or
//!    write while strobe is low advances the counter once, including
//!    an absent bank or an ignored ROM write. An absent bank reads
//!    $FF. On cartridges using AUDIN as a bank selector, asserted
//!    AUDIN chooses the alternate bank, with the reference falling
//!    back to the standard bank if absent. EEPROM/mapper details
//!    belong to the cartridge spec. The reference adds 3 ticks to
//!    the CPU's 5-tick Suzy read and another 7 for RCART reads
//!    (8/15 total), with no surcharge for writes. Period guidance
//!    leaves a 12-tick guard after a cartridge write bus cycle
//!    before touching Suzy again. Gearlynx does not model corruption
//!    on a guard violation. See U-2249.
//!
//! 10. **Fixtures and evidence** \[8\]\[9\]\[10\]. Use the
//!     external media identified by SHA-1 in the corpus manifest.
//!     The in-tree Lynx mailbox fixture verifies launch and fixture
//!     transport (RAM $0080–$0084 becomes 54 4F 50 01 42) and has
//!     no Suzy assertions. The five sprite suites have published
//!     Lynx I min-of-three centers, in test order, with an absolute
//!     tolerance of 16 µs and exact video/collision CRC checks.
//!     The hardware report identifies workloads, with no raw capture
//!     tied to the exact release hashes. See the project inventory
//!     and the upstream tests for expected CRC words and setup.
//!
//!     | Release ROM | Inputs and expected observations |
//!     |---|---|
//!     | sprites1 | Literal 1–4 bpp, narrow source and expanded pens. Centers 2529, 2586, 2760, 3081, 2587, 2538, 590, 1300 µs. |
//!     | sprites2 | Odd/even starts, both clip directions, super-clipping and flipped vertical edges. Centers 803, 764, 784, 473, 473, 319, 32, 48 µs. |
//!     | sprites3 | Eight sprite types using remapped 0/E/F/1, seeded video and collision RAM. Centers 1603, 1391, 1797, 1906, 1906, 1391, 2121, 1796 µs. |
//!     | sprites4 | Mixed packets, collision and XOR pens, linked SCBs and DMA overlap. Centers 930, 1391, 1507, 1602, 2450, 55, 92, 834 µs. |
//!     | sprites5 | Two-axis zoom, signed stretch and tilt, alone and combined. Centers 88, 75, 73, 75, 83, 82, 82, 84 µs. |
//!     | sdoneack | Launch before/after ACK, repeat sleep while done is pending, wake mid-sprite, block sleep on pending IRQ even with I set, then enable a previously disabled bus. Record the busy flags and timer wake diagnostics. The guide reports both models for the handshake; no raw capture identifies the release. |
//!     | memio | Write each word half and each alias, verifying upper-byte zeroing and readback across the two windows. Release assertions are same-author evidence. |
//!     | math | Signed/unsigned, accumulation, stale C:D sign, $8000, nonzero/zero division and Timer 6 timing windows. The pinned release expects unsigned multiply polling delta 5–7 and the $12345678/$1234 divide delta 16 in timer counts, including polling overhead. No ROM-identified hardware trace. |
//!     | tutorial-math | Interactive early/late result display and divisor-dependent busy loop. Record result bytes and busy reads; no published hash-matched hardware trace. |
//!     | refresh-rate, page-mode | Use 158/41/104 for nominal LCD cadence and compare CPU sequential cycles enabled/disabled. The Lynx II captures in reference 9 back those timing axes. |
//!
//!     Required new synthetic probes (test source would belong under
//!     testroms/lynx and external binaries under the corpus manifest).
//!     None of these probes has a matching published silicon capture.
//!
//!     - Use skipped and active SCBs at all four reload depths, a
//!       $00FF terminal link and palette bases $xxF9/$xxFA/$xxFB.
//!       Check retained size, working pointers and pen C–F output.
//!     - Encode mixed packets and literal rows at each depth with
//!       explicit bit-0 endings and padding. Draw four quadrants with
//!       each start and flip, a nonzero 8.8 seed and both signs of tilt
//!       and stretch. Verify positions, pen outputs and row advances.
//!     - Seed both buffers and the depository with distinct sentinels.
//!       Test every operation with 0/E/F/1, both `DONT_COLLIDE` controls,
//!       transparent or clipped EVERON, overlap and STOPONCURRENT.
//!       Verify RAM nibble masks, full depository byte and next pointer.
//!     - Compare one versus many rows and separate versus linked SCBs.
//!       Phase-sweep DMA, refresh and IRQ across the first source refill,
//!       word merge, collision merge, depository, pending stop and
//!       frame cut. Compare ordered RAM observations and wake/release
//!       ticks alongside the physical request/grant and read/write strobes.
//!     - Phase-sweep math reads and partial writes across the busy
//!       edge with divisors $8000, $00FF, $0001 and $0000. Exercise
//!       all multiply sign/accumulate modes and explicitly clear
//!       UNSAFE. Check work-register aliases and carry/warning traces.
//!     - Use a pin fixture and a synthetic writable cartridge. Hold a
//!       direction through LEFTHAND changes, sample idle switches,
//!       alternate RCART banks across the strobe and counter wrap,
//!       and distinguish guarded from consecutive accesses.
//!
//! ## Known unknowns
//!
//! - U-2230 — Power-up register array, pen table and sign latches.
//! - U-2231 — Aliases, unmapped reads and interrupted work registers.
//! - U-2232 — SPRINIT, alternate sizing and legacy display depth.
//! - U-2233 — Palette page break and fetch timing.
//! - U-2234 — Final-byte truncation and malformed packet edges.
//! - U-2235 — Flip, quadrant origin and coordinate width.
//! - U-2236 — Accumulator carry and transform updates across clipping.
//! - U-2237 — Clipped prefix, suffix and skipped-row timing.
//! - U-2238 — Collision/video alias ordering and nibble commit.
//! - U-2239 — Depository and EVERON eligibility and write cost.
//! - U-2240 — Sleep, permission, stop and completion latch edge cases.
//! - U-2241 — IRQ wake, bus release and restart phase.
//! - U-2242 — Per-SCB startup, link and setup costs.
//! - U-2243 — Source FIFO, packed readiness and literal tails.
//! - U-2244 — DRAM page-mode and turnaround per Suzy transaction.
//! - U-2245 — Collision group budgets and XOR/merger overlap.
//! - U-2246 — Refresh arbitration and observable RAM commit phase.
//! - U-2247 — Display DMA overlap and bus grant placement.
//! - U-2248 — Math warning, result publication and timing hazards.
//! - U-2249 — Input pins, left-handed remapping and cartridge guard.
//!
//! ## References
//!
//! 1. Epyx/Atari, [Handy Specification, appendix 3, Hardware Addresses,
//!    §§1–3](https://www.monlynx.de/lynx/hardware.html). Suzy register
//!    table and Mikey sleep/ack ports.
//! 2. Epyx/Atari, [Handy Specification, §2, Hardware Overview](https://www.monlynx.de/lynx/lynx2.html)
//!    and [§6, Sprite/Collision](https://www.monlynx.de/lynx/lynx6.html).
//!    See specific functionality, SCB data formats, engine description,
//!    initialization and common errors.
//! 3. Epyx/Atari, [Handy Specification, §4, CPU/ROM, Suzy Bus
//!    Request–Bus Grant Latency](https://www.monlynx.de/lynx/lynx4.html),
//!    [appendix 1, System Bus Interplay](https://www.monlynx.de/lynx/lynx11.html)
//!    and [appendix 2, Interrupts and CPU Sleep](https://www.monlynx.de/lynx/irq.html).
//! 4. Epyx/Atari, [Handy Specification, §3, Software Related Hardware
//!    Perniciousness](https://www.monlynx.de/lynx/lynx3.html) and
//!    [§12, Other Hardware Features](https://www.monlynx.de/lynx/lynx9.html).
//!    See palette page breaks, math timing and bugs, Everon, and unsafe access.
//! 5. drhelius, [Gearlynx at 29d44b8045c45575d1b587188a3d3d2b8dc56ea9](https://github.com/drhelius/Gearlynx/tree/29d44b8045c45575d1b587188a3d3d2b8dc56ea9).
//!    `src/suzy.cpp:280–283,314–455`; `src/suzy_inline.h:30–36,85–209,
//!    212–796,888–1462,1464–2464,3090–3414`; `src/suzy_defines.h:23–93,
//!    107–185`; `src/bit_ops.h:43–54`; `src/bus.h:51–56`;
//!    `src/gearlynx_core_inline.h:31–55`; `src/mikey.cpp:825–897`;
//!    `src/mikey_inline.h:457–475,1641–1655,2033–2046`;
//!    `src/mikey.h:285–286`; `src/lcd_screen_inline.h:28–108,147–189`;
//!    `src/lcd_screen.h:98–101`; `src/input_inline.h:28–138`;
//!    `src/types.h:89–100`; `src/media_inline.h:298–352,382–536`.
//!    Only the incremental sprite path is used here.
//! 6. laoo, [Felix at f5a9cda3d056ac5484fc0a3600dae4d574c62dc9](https://github.com/laoo/Felix/tree/f5a9cda3d056ac5484fc0a3600dae4d574c62dc9).
//!    libFelix/Core.cpp:223–228,282–360,775–781;
//!    libFelix/SuzyProcess.hpp:216–469; libFelix/SuzyMath.cpp:13–175;
//!    libFelix/Mikey.cpp:350–366,447–454. Coroutine requests and
//!    CPU arbitration provide the independent timing comparison.
//! 7. `LLeny`, [Holani at 7871f5cc6a26cf458f1adaaf54c4ccbd3ab3e338](https://github.com/LLeny/holani/tree/7871f5cc6a26cf458f1adaaf54c4ccbd3ab3e338).
//!    src/suzy/registers.rs:131–181; src/suzy/math.rs:25–159;
//!    src/suzy/renderer.rs:385–426,919–1237. Research-only comparison.
//! 8. drhelius, [lynx-tests release 1.4.9, b583dc43d532d3c41563a6fa35420614fbcead89](https://github.com/drhelius/lynx-tests/tree/b583dc43d532d3c41563a6fa35420614fbcead89).
//!    lynx-sprite-performance.md:53–106,112–156,353–365,421–499,
//!    587–668,740–763,812–824; memio/tests.s:228–410;
//!    sdoneack/tests.s:320–565; math/tests.s:214–377,389–747;
//!    sprites1/tests.s:1–73; sprites2/tests.s:1–104; sprites3/tests.s:1–45;
//!    sprites4/tests.s:1–76; sprites5/tests.s:1–57. Suite qualification
//!    uses [a920f01164d37edff94939993fbc0551e5b7000b](https://github.com/drhelius/lynx-tests/tree/a920f01164d37edff94939993fbc0551e5b7000b).
//!    Agreement with Gearlynx alone is single-source. The sprite guide
//!    and its named Lynx I/II measurements provide hardware evidence
//!    for the reported cases only.
//! 9. drhelius, [Gearlynx DSLogic traces, same pin as reference 5](https://github.com/drhelius/Gearlynx/tree/29d44b8045c45575d1b587188a3d3d2b8dc56ea9/tests/logic-analyzer).
//!    lynx2-mikey-page_mode.dsl, lynx2-mikey-laoo_slope60_test-60hz.dsl
//!    and lynx2-mikey-refresh_rate-158_041_104.dsl, `DSLogic` header
//!    and channels (100 MHz). See lynx-page-mode.md:17–79 and
//!    lynx-video-timing.md:41–83 at the release pin in reference 8.
//! 10. `TopEmu` at [1ee266cd](https://github.com/Tower-of-Power/topemu/tree/1ee266cdb4b768c8620c2de25b61ed8640642bed),
//!     testroms/lynx/README.md and corpus/testroms/lynx.sha1. Also
//!     [AtariLynx programming tutorial, 04b6c588370d8bd41a01a1f5379d7c8ea8e8b6e3](https://github.com/AtariLynx/programming-tutorial/tree/04b6c588370d8bd41a01a1f5379d7c8ea8e8b6e3/math),
//!     math tutorial fixture.
//! 11. Bastian Schick’s [Monlynx documentation mirror](https://www.monlynx.de/lynx/)
//!     hosts the period material in references 1–4. Board evidence is
//!     [Lynx model 2 hardware revisions, C104129-001 Rev. 2](https://atarilynxdeveloper.wordpress.com/2013/09/01/lynx-model-2-hardware-revisions/)
//!     and [Evan-Amos, Lynx II motherboard photograph, C104471-001](https://commons.wikimedia.org/wiki/File:Atari-Lynx-II-Motherboard_gpu.jpg).
//! 12. Mednafen [1.32.1 official source release](https://mednafen.github.io/releases/files/mednafen-1.32.1.tar.xz),
//!     src/lynx/susie.cpp:245–273,280–477. Legacy comparison.
//! 13. MAME [043dda967f580d5d926124c2f866b9e5ce46f663](https://github.com/mamedev/mame/blob/043dda967f580d5d926124c2f866b9e5ce46f663/src/mame/atari/lynx_m.cpp),
//!     `src/mame/atari/lynx_m.cpp:615–713,1794–1802`. Legacy comparison.
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

mod suzy;
pub use suzy::{
    CHUNK, CartAccess, RamAccess, SpriteBusEvent, SpriteTrace, SpriteWork, Suzy, SuzyDebugView,
    VERSION,
};
