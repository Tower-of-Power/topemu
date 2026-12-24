//! Hudson `HuC6270` and `HuC6270A` Video Display Controller (VDC).
//!
//! # Used in
//!
//! One VDC in the PC Engine and TurboGrafx-16 family, including their CD and
//! `LaserActive` configurations. `SuperGrafx` and PC-FX each use two. The PC-FX
//! uses its own `HuC6261` encoder and address routing. \[1]\[2]\[8]
//!
//! # Overview
//!
//! The VDC generates a scrolling tile background and a sprite layer. Its video
//! bus carries a 9-bit index: D8 selects sprite/background, D7–4 select a
//! palette, and D3–0 select a pattern color. The chip has a word-addressed
//! 16-bit VRAM bus, internal sprite attribute table buffer (SATB), two block
//! transfer engines, and its own level IRQ and CPU wait outputs. The input dot
//! clock and external sync come from the board. The PC Engine clock and
//! raster conventions are in [vce], and address decoding and wiring in [vpc].
//! An independent VDC instance takes register-port strobes, dot timing, and
//! sync inputs from its host. It provides indexed pixels with their layer and
//! blanking state, IRQ level, and the timing of pending CPU transfers. Keep
//! the master oscillator, palette lookup, physical CPU addresses and frame
//! cropping outside that seam. \[1]\[3]\[5]\[8]
//!
//! # Register / port map
//!
//! Two logical ports, each 16 bits wide. These are byte-lane offsets *within*
//! the chip aperture in byte mode. In word mode issue one access to either
//! port, with both data lanes. The board decides address stride and mirroring.
//! \[1] H7-2–H7-5, H7-25 \[3]\[5]\[8]
//!
//! ```text
//! Offset  Read                           Write
//! 0       Status, low lane, acknowledges Register index (value & $1F)
//! 1       $00                            Ignored
//! 2       VRAM read buffer D7–0          Selected register D7–0
//! 3       VRAM read buffer D15–8         Selected register D15–8
//! ```
//!
//! Except for the VRR read path, the internal registers are write-only. Byte
//! writes merge with the other lane of the stored value. Reserved bits have
//! no PCE behavior. Sampling entries give the implementation contract
//! (pinned Mesen2 for PCE divergences, see notes below). \[1] H7-3–H7-12 \[3]
//!
//! ```text
//! Index  Name        Mask   Fields and sampling
//! $00    MAWR        FFFF   CPU write address, live at VRAM service
//! $01    MARR        FFFF   CPU read address, high write requests prefetch
//! $02    VWR / VRR   FFFF   Write high queues word, read high may queue refill
//! $03–04 Reserved    0000   Ignore writes
//! $05    CR          1FFF   D3–0 IRQ enables live, D5–4 sync direction,
//!                           D6 sprites/D7 BG at BYR latch and frame wrap,
//!                           D9–8 DISP mux, D10 refresh, D12–11 CPU step live
//! $06    RCR         03FF   Compare operand at raster-counter clock
//! $07    BXR         03FF   BG X scroll at X latch
//! $08    BYR         01FF   BG Y reload at Y latch
//! $09    MWR         00FF   D1–0 BG bus width, D3–2 sprite bus width,
//!                           D5–4 BAT columns, D6 rows at VSW entry,
//!                           D7 CG pair select (see quirk 5)
//! $0A    HSR         7F1F   D4–0 HSW, D14–8 HDS at HSW entry
//! $0B    HDR         7F7F   D6–0 HDW, D14–8 HDE at HSW entry
//! $0C    VPR         FF1F   D4–0 VSW, D15–8 VDS at VSW entry
//! $0D    VDW / VDR   01FF   Display line count minus one at VSW entry
//! $0E    VCR         00FF   Vertical front porch at VSW entry
//! $0F    DCR         001F   D0 SATB IRQ, D1 VRAM DMA IRQ, D2 source minus,
//!                           D3 destination minus (live), D4 SATB repeat
//!                           sampled at VBlank event
//! $10    SOUR        FFFF   VRAM DMA source word address, live
//! $11    DESR        FFFF   VRAM DMA destination word address, live
//! $12    LENR        FFFF   VRAM DMA length minus one, high write arms
//! $13    DVSSR       FFFF   SATB source word address, high write arms
//! $14–1F Reserved    0000   Ignore writes
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Port widths and CPU latches (official semantics, PCE waits below).**
//!    Index selection alone moves no VRAM data. MAWR and MARR are separate
//!    16-bit counters. CR D12–11 encodings 0, 1, 2, 3 give word steps 1, 32,
//!    64, 128. Arithmetic wraps at 16 bits. A VWR low write only replaces the
//!    low holding byte. A high write combines with it and queues a word at
//!    MAWR. On service, write the word and advance MAWR. The low holding byte
//!    survives commits and can be reused by later high-only writes. Writing
//!    MARR high queues a prefetch, which on service fills VRR and advances
//!    MARR. Data-port reads expose the addressed byte of VRR regardless of
//!    the register index. Only a high read with index $02 selected
//!    requests the next word. Return the old high byte before requesting it.
//!    A low read never requests a word. Status is a separate read path.
//!    In word mode, an index or status access uses the low bits and a data-port
//!    access transfers a whole word with one high-lane side effect. A VRR
//!    word read at index $02 therefore returns one coherent buffer value and
//!    queues one refill. \[1] H7-2–H7-7, H7-25 \[3]\[5]\[8]
//!
//!    * **VRAM (PCE reference).** One PCE VDC has $8000 populated words
//!      ($10000 bytes). Do not mirror $8000–FFFF on the emulated PCE. An
//!      unpopulated read samples the last word fetched from populated VRAM
//!      by any reader, including rendering and DMA. Unpopulated writes are
//!      dropped and still advance the address. Writes do not drive this read
//!      latch in the reference. SATB holds 64 × 4 words on-chip and has no
//!      direct CPU aperture. PC-FX populates all $10000 words per VDC.
//!      Keep populated VRAM geometry a board parameter on the shared VDC.
//!      \[1] H7-1, H7-20 \[3]\[5]\[7]\[8]
//!    * **CPU handshaking (single-source, Mesen2).** Before either lane of a
//!      MAWR, MARR or VWR write, wait for both pending CPU transactions to
//!      drain. Before either VRR read lane, wait if a CPU read is pending.
//!      A status read, index write or write to another register can proceed
//!      with a VRAM transaction pending. CPU read has service priority if both
//!      queues are populated. During a wait, the host keeps clocking video
//!      and other devices and samples IRQs as usual. The PCE board's fixed
//!      I/O cycle is separate from this readiness condition. \[3]\[7]
//!
//! 2. **Horizontal state machine (official units, PCE phase single-source,
//!    Mesen2).** Use PCE line position `h` in master clocks, 0 to 1364, and
//!    `d` master clocks per current dot. Natural horizontal phases recur as
//!    HSW → HDS → HDW → HDE. Each natural phase is 8 dots times one plus
//!    its programmed field. Eight dots are one character time. Take an HSR
//!    and HDR snapshot at HSW entry, including externally forced HSW.
//!    The natural HSW entered from HDE has its length loaded from the old HSW
//!    snapshot before taking the new one. Under PCE external timing, at line
//!    wrap force HSW and set its effective duration to 24 dots at /4 and /2,
//!    or 32 dots at /3 (96, 48, or 96 master clocks respectively). This is
//!    the reference VDC's phase origin. Physical VCE /HSYNC is separate.
//!    A new natural cycle can start within a VCE line if the programmed total
//!    is short. External line wrap terminates remaining horizontal work.
//!    \[1] H7-9–H7-10 \[3]\[4]\[5]
//!
//!    Within one horizontal cycle let `D` be the HDW start timestamp
//!    (HSW entry + effective HSW + `8 * (HDS + 1) * d`), and
//!    `E = D + 8 * (HDW + 1) * d`. Pixel x=0 starts at D. The HSW snapshot
//!    also starts the fetch and latch schedule below. Skip preparation for a
//!    cycle whose `D - 24*d` reaches or crosses line wrap. If the first
//!    scroll/IRQ event would have fallen before HSW entry, do it at HSW entry.
//!    Convert relative intervals using the divider in force when starting
//!    that interval. At equal timestamps, finish preceding pixels and fetch
//!    work, take the horizontal transition, then process its timed event.
//!    \[3]
//!
//!    ```text
//!    Time (normal, unclipped)  Event
//!    D - 34*d                 In VDW: latch BYR and CR layer enables
//!    D - 32*d                 In VDW: latch BXR
//!    D - 26*d                 In VDW: service queued overflow and VBlank
//!    D - 25*d                 Outside VDW: service those same queued events
//!    D - 16*d                 Start BAT/CG window and next-line sprite search
//!    D                        Enter HDW, output programmed width
//!    E - 14*d - 1             Normal RCR/vertical advance in pinned schedule
//!    E                        Enter HDE and start the sprite fetch budget
//!    ```
//!
//!    The `-1` is one master clock, since the reference counts the HDW-entry
//!    master tick in the RCR countdown of `(8*(HDW-1) + 2)*d`. A countdown
//!    that cannot fire (HDW=0 or interrupted HDW) falls back to the pending
//!    advance at line wrap. Examples at h=0, HDS=$02 and HDW=$1F: D/E are
//!    192/1216 at /4, 168/936 at /3, 96/608 at /2. At /4 the regular raster
//!    event is at h=1159. These are clock positions, independent of host
//!    overscan. If wrap truncates HDW before HDE, the reference gives sprite
//!    fetch a substitute start 36 dots into the new line. \[3]\[4]
//!
//! 3. **Vertical phases, RCR, burst and scroll.** The VDC phases are VSW,
//!    VDS, VDW, and VDE (the VCR front porch). Their lengths in vertical
//!    counter advances are VSW+1, VDS+2, VDW+1, and VCR. On VSW entry the
//!    PCE reference snapshots VPR, VDW, VCR and MWR access widths and BAT
//!    geometry. It imposes VSW at line `N-3` after the wrap fallback and
//!    horizontal preparation for that line, where N is the current VCE
//!    frame line count. Natural VSW entry also takes the snapshot. The
//!    reference loads VCR verbatim, so a zero VCR has no natural expiry
//!    from a decremented zero counter and waits for external VSW. The manual
//!    describes individual vertical field latches at their phase entries.
//!    The reference keeps their common VSW snapshot. (Official lengths,
//!    single-source Mesen2 edge cases.) \[1] H7-10–H7-11 \[3]\[4]
//!
//!    At HDW entry arm one raster advance and one vertical advance. At the
//!    RCR event increment the display-relative counter, advance the vertical
//!    FSM, then compare, so VDW entry resets the count to zero before
//!    comparison. If a scheduled HDW advance is pending at external line
//!    wrap, do it there. If HDW never starts but the Y-latch event ran, at
//!    wrap advance the vertical FSM only. With neither event, neither
//!    counter advances. The 10-bit compare field is biased by $40: $40
//!    fires in the preceding line's RCR time for the first display line,
//!    $41 for the second, and so on. Values below $40 do not match in
//!    the reference. During normal one-advance-per-line timing, the
//!    compare range extends across blanking until the next VDW reset
//!    ($40–$145 at 262 lines or $40–$146 at 263 lines, with a stable VDW
//!    origin). The reference uses a 16-bit internal count and does not
//!    wrap it at the 10-bit comparator's width. A write to RCR or its
//!    enable alone does not run a compare. (Official origin, single-source
//!    Mesen2 exact edge and nonstandard counts.) \[1] H7-7 \[3]\[4]\[5]
//!
//!    At VDW entry close the normal VRAM DMA window. At the first
//!    VDW→VDE advance queue `VBlank`. Deliver at the next scheduled HDS IRQ
//!    point and open the DMA window regardless of the `VBlank` IRQ enable.
//!    If no ordinary `VBlank` was reached, queue it at the start of line
//!    N−2. When that line's HDS event is already past at preparation,
//!    delivery waits for the next HDS event. The window stays open until
//!    VDW entry. (Single-source Mesen2.) \[3]
//!
//!    At PCE external frame wrap take CR D7–6 and lock burst for the
//!    frame if both are zero. With burst clear, take the pending layer
//!    enables at each BYR latch. With burst set, skip VRAM display fetch,
//!    hold the layer enables until frame wrap and allow the VRAM-to-VRAM
//!    engine through VDW. Turning layers off inside a non-burst frame
//!    leaves display fetch restrictions in force. Mednafen samples burst
//!    at VDW entry. (Official burst behavior, single-source Mesen2 edge.)
//!    \[1] H7-6 \[3]\[4]\[5]
//!
//!    On the first display line (relative count zero), copy BYR to the
//!    working Y counter. On later Y events increment it once. A BYR
//!    write to either lane sets a reload request. At the next nonzero
//!    relative line's Y event, load the new BYR before the increment
//!    and consume the request. The count-zero load leaves the request
//!    pending. Wrap Y for tile lookup using BAT height. BXR is copied
//!    per line and the low three bits select a fine horizontal offset.
//!    The reference also admits a late write at position `h` for a latch
//!    timestamp `t` when `b < h < b + ceil(d/2)`, where `b = floor(t/d)*d`.
//!    A qualifying BXR or CR write immediately refreshes its current
//!    latch (CR only outside burst). A qualifying BYR write immediately
//!    applies the ordinary Y reload/advance rule. Clear the remembered
//!    latch timestamps at line wrap. (Single-source Mesen2 timing.) \[3]\[4]
//!
//! 4. **Status and IRQ.** Bit 7 and the high byte are zero. Bits 0–5 are
//!    sticky until a status read. Sample the old byte first, clear all six
//!    bits and release this chip's IRQ at the read strobe. An already
//!    latched event survives clearing its enable or entering another
//!    scanline/frame. The enable must be set at the corresponding event
//!    for either the status bit or IRQ to assert. Busy is live and a
//!    status read does not change it. Debug inspection can sample without
//!    acknowledging. (Official status behavior, Mesen2 event edges.)
//!    \[1] H7-4 \[3]\[4]\[5]\[7]
//!
//!    ```text
//!    Bit  Meaning                   Edge                              Enable
//!    0    CR  Sprite-0 collision    First overlapping opaque dot(s)    CR.0
//!    1    OR  Sprite overflow       HDS IRQ point after search         CR.1
//!    2    RR  Raster compare        Counter clock after possible reset CR.2
//!    3    DS  SATB DMA complete     After word 256                     DCR.0
//!    4    DV  VRAM DMA complete     After final destination write      DCR.1
//!    5    VD  Vertical blank        HDS IRQ point for pending VBlank   CR.3
//!    6    BSY CPU VRAM pending      Queued CPU read or write           None
//!    ```
//!
//!    A collision requires two fetched, opaque sprite pixels from
//!    distinct SATB entries, one from entry zero. Sprite zero can collide
//!    behind an opaque background. Each qualifying overlap dot can
//!    assert the latch again after a read clears it. Sprite enable gates
//!    collision testing. Horizontal clipping to the emitted HDW dots limits
//!    collision, independent of the customer-facing crop. Overflow is a
//!    queued result of the previous search. Consume it at the HDS point
//!    even when its IRQ is disabled. See quirk 6 for fetch-budget overflow.
//!    (Official causes, single-source Mesen2 delivery.) \[1] H7-4 \[3]\[7]
//!
//! 5. **Background fetch and CPU slots.** Schedule a fetch group for
//!    each eight dots in `[D-16*d, E)`, clipped by external line end.
//!    This is HDW's character count plus two when the window fits. This
//!    runs in VDW outside burst even when BG pixels are disabled. The
//!    table uses slot numbers 0–7 from the start of each group. Reads are
//!    listed at their completion slots. Two- and four-dot accesses
//!    occupy the slots before their completion as well. A slot `n`
//!    has elapsed at `D-16*d + (n+1)*d` for the first group.
//!    (Official allocation, reference completion phase.) \[1] H7-8 \[3]\[4]
//!
//!    ```text
//!    MWR D1–0    CPU available     BAT finish     CG0 finish    CG1 finish
//!    0           0,2,4,6           1              5             7
//!    1 or 2      2,3               1              5             7
//!    3           none              3              either CG0 or CG1 at 7
//!    ```
//!
//!    In mode 0, slot 3 is reserved. The BAT starts at word zero and
//!    is row-major. MWR D5–4 select 32, 64, 128, 128 columns and D6
//!    selects 32 or 64 rows. For fetch group k, use column
//!    `(floor(BXR/8)+k) mod columns` and row `floor(Y/8) mod rows`.
//!    Bits 15–12 of the BAT word are the palette. Bits 11–0 select a
//!    16-word pattern. For tile row `r = Y mod 8`, read word offsets r
//!    and r+8 in the pattern. Their low and high bytes are planes 0/1
//!    and 2/3 respectively. Bit 7 of each byte is the leftmost pixel.
//!    At output x, use fetched pixel number `x + (BXR mod 8)`. The
//!    manual's MWR D7 is next-line CG pair select in mode 3, with the
//!    unselected pair zero (CG1-only color codes 0,4,8,12). Pinned Mesen2
//!    leaves the D7 latch at zero on ordinary writes and emits codes
//!    0,1,2,3 from CG0. Use its observable behavior for the PCE baseline.
//!    \[1] H7-8–H7-9, H7-14–H7-18 \[3]\[4]
//!
//!    **Outside BG fetch (single-source Mesen2).** In `VBlank`, burst, or
//!    after sprite work, a CPU operation may take an even dot
//!    (`floor(h/d)` even). In active `HBlank`, when sprites are enabled,
//!    reserve the first selected-cell-count × sprite-cost dots from the
//!    end of BG fetch, counting across the line boundary. The reference
//!    measures elapsed time as h−end for h > end and line period−end+h
//!    otherwise. No cell reservations apply with sprites disabled or no
//!    cells selected. In the free-slot path outside VDW, in burst, or with
//!    no sprite work outside BG fetch, a running DMA blocks CPU VRAM
//!    transactions. LENR high marks a VRAM transfer running immediately,
//!    even if it is waiting for its window. CPU slots stay available
//!    after DVSSR high until the SATB transfer starts at the blanking
//!    event. Inside HSW inhibit CPU VRAM access for the first eight dots
//!    since HSW entry. Use the same slot ownership even if a host skips
//!    visual presentation. \[3]\[4]
//!
//!    Pinned CPU service minimum delays in master clocks, in /4, /3, /2
//!    order, are read 24, 24, 15 and write 21, 18, 12. Count them down in
//!    three-master-clock quanta, then retry the slot test every quantum.
//!    This model services at most one CPU operation per quantum. Mesen2
//!    runs DMA and checks CPU VRAM readiness before advancing the horizontal
//!    counters for the quantum. Exact pin-level setup, read/write turnaround
//!    and slot phasing are U-1628. \[3]\[4]
//!
//! 6. **Sprite search, fetch and draw.** Each SATB entry is four words:
//!    Y[9:0], X[9:0], pattern[10:0], and attributes. Visible coordinates
//!    use signed X−32 and Y−64. Attribute D3–0 is palette, D7 selects
//!    sprite over BG, D8 selects 32 versus 16 pixels wide, D11 flips X,
//!    D13–12 select heights 16, 32, 64, 64, and D15 flips Y. Other bits
//!    are ignored. Search never rejects a cell on X, on transparency, or
//!    on BG priority. (Official layout, consensus size encoding.)
//!    \[1] H7-20–H7-24 \[3]\[5]\[7]
//!
//!    * **Search (single-source Mesen2 timing).** Start 16 dots before D in
//!      VDW and on the line preceding display (reference relative count N−1).
//!      Examine SATB order 0 to 63, one entry per four full dots until
//!      `min(line end, E-8*d)`. At search start rotate the previous list
//!      into the fetch stage before replacing it. The row being prepared
//!      is `(relative count + 1) mod N` at the first search step. Bank
//!      candidate cells for which this row falls in the signed sprite Y
//!      span. The list has 16 cells, with one entry per 16-pixel-wide half.
//!      A 32-pixel sprite costs two and can retain just the left screen
//!      half if only one cell remains, even if flipped. Queue OR if a
//!      qualifying cell exceeds that list. Fetch can reduce the number
//!      drawn further. The manual also describes overflow on insufficient
//!      `HBlank` time alone. The reference drops unfetched cells in that
//!      case without queuing OR unless the search also exceeded 16.
//!      \[1] H7-4, H7-19 \[3]\[7]
//!    * **Pattern address (official and consensus).** The cell number
//!      comes from bits 10–1 of the pattern word. Clear cell bit 0 for
//!      32-wide sprites, bit 1 for 32-high sprites, bits 2 and 1 for
//!      64-high sprites. Use the logical in-sprite Y offset after applying
//!      whole-sprite Y flip. Add twice its 16-line cell row and add the
//!      logical cell column (reverse the two columns when horizontally
//!      flipped). Word address is 64 × the resulting cell number plus
//!      the row within the cell. Four planes use offsets 0, 16, 32, 48.
//!      Bit 15 of each plane is leftmost with X flip clear, and bit 0
//!      is leftmost with X flip set. \[1] H7-21–H7-24 \[3]\[5]
//!    * **Fetch (official bus widths, single-source Mesen2 budget).**
//!      The candidate list for the following row gets the time from
//!      HDE entry to the next BG fetch start, including the wrap as
//!      needed. HDE starting inside the BG fetch window prevents sprite
//!      transfer. Each cell reserves four, four, eight, or sixteen dots
//!      for MWR D3–2 = 0, 1, 2, 3 respectively. In mode 0 take four
//!      consecutive plane words at one dot each. Mode 1 takes only
//!      two words at two dots each. Pattern bit 0 selects planes 0/1
//!      or 2/3 and the chosen pair becomes color bits 0/1 with the
//!      high pair zero. Modes 2 and 3 take the four words at two or
//!      four dots each, in plane order. Keep the leading complete cells
//!      that fit (floor of available master clocks divided by d and
//!      cell cost). Mesen2 commits the plane reads in order at the first
//!      next-line search step, before that step's BG read. It does not
//!      expose separate sprite-plane read strobes to concurrent CPU writes.
//!      See U-1627 for that granularity and shortened blanking. \[1] H7-8,
//!      H7-19, H7-24 \[3]\[4]
//!    * **Mix within one VDC (official and consensus).** Lowest SATB index
//!      with an opaque dot wins the sprite plane. A zero color nibble
//!      is transparent. If the winner is behind an opaque BG dot, show
//!      BG without falling through to a later sprite. Keep sprite-0
//!      collision independent of this composition. Visible nonzero
//!      BG uses index palette×16+color, visible sprite uses
//!      $100+palette×16+color. An empty active picture emits $000.
//!      Horizontal/vertical border and burst output $100. Both fallback
//!      indices carry zero pattern color. Preserve whether an output
//!      is active, border, or blanked so an external mixer can apply its
//!      own rules. \[1] H7-18–H7-19, H7-24 \[3]\[5]\[7]
//!
//! 7. **DMA (official commands, pinned Mesen2 schedule).** Use word
//!    addresses. LENR high arms/restarts VRAM DMA at its read phase.
//!    LENR=0 transfers one word, LENR=$FFFF transfers 65536. When
//!    allowed, alternate a VRAM read and a destination write, each after
//!    two dots of eligible time, saving the intermediate word. At the
//!    write, update both 16-bit addresses by +1 or −1 per DCR and
//!    decrement LENR. The decrement that reaches $FFFF marks completion
//!    and samples DCR.1, even for an unpopulated destination. Block DMA
//!    clobbers overlapping copies in transfer order. It may start in an
//!    already open DMA window after arming. On VDW entry outside burst,
//!    the reference pauses it and resumes with the preserved half-word
//!    phase and clock credit at the next `VBlank` event. The manual says
//!    an overlong transfer is canceled there without a completion flag.
//!    \[1] H7-4, H7-11–H7-12 \[3]\[4]\[5]
//!
//!    DVSSR high schedules a one-shot at the next `VBlank` delivery.
//!    A low write changes the address but does not arm. At delivery
//!    DCR.4 also requests a transfer even without a new DVSSR write.
//!    Start SATB offset zero, clear the one-shot and copy 256 words from
//!    the current source plus offset to internal SATB in ascending order.
//!    One word takes four eligible dots, 1024 dots total before pauses.
//!    DCR.0 is tested after the last word. Writes to live source,
//!    destination, length and DCR in flight follow the reference's live
//!    operands. The manual warns against programming these during DMA.
//!    \[1] H7-11–H7-12 \[3]\[4]
//!
//!    The engines share the window opened by `VBlank` and closed at VDW
//!    entry, with forced burst permitting progress after arming. Burst
//!    alone never starts a new SATB transfer. The
//!    pinned scheduler advances SATB first whenever SATB is running,
//!    otherwise VRAM DMA. Both stop accumulating time in the first
//!    eight dots of HSW (reference test is inclusive at the eight-dot
//!    boundary) and while the window disallows transfer outside burst.
//!    For HSW entered naturally measure from its entry. At external
//!    line wrap the reference refreshes this timing origin when HSW
//!    is forced from another phase, and keeps the old origin if it was
//!    already in HSW. Eligible time advances in three-master-clock
//!    quanta. Each full word uses 16, 12, 8 master clocks at /4, /3, /2
//!    before gaps or CPU IRQ observation quantization. MWR widths do
//!    not change these DMA rates in the pinned reference. Status bit 6
//!    does not report DMA itself. \[3]\[4]
//!
//! 8. **Sync modes, reset and state.** The manual's CR D5–4 encodings
//!    0/1/2/3 are external H/V, internal H with external V, invalid,
//!    and internal H/V. CR D9–8 select DISP active, burst timing,
//!    internal HSYNC, or invalid. CR D10 selects DRAM refresh addresses
//!    in wider BG modes. PCE boards use external sync and SRAM. The
//!    PCE reference's decode of D5–4 treats 2 like 3 and the timing core
//!    keeps using external sync. DISP mux and DRAM refresh are outside
//!    the PCE baseline. Reset seeds defined behavior deterministically:
//!    reference active and staged HDW=$1F, VDW=239, BAT 32×32, VRAM step 1,
//!    zero register fields otherwise, no pending CPU/DMA/IRQ state, and
//!    a zero read latch. The initial VDC phase counters await their
//!    first external synchronization. RAM contents follow the board's
//!    initialization policy. Silicon power-on values still need
//!    hardware measurements. Preserve the staged and active
//!    fields, phase deadlines, partial fetches, IRQ latches, open-bus
//!    word, pending CPU transfers and DMA phases for mid-line restoration.
//!    (Official pin functions, single-source Mesen2 PCE initialization.)
//!    \[1] H7-6–H7-7 \[3]\[8]
//!
//! # Known unknowns
//!
//! - U-1625 — sub-dot scroll, horizontal and raster event phases, and sync modes.
//! - U-1626 — vertical field and burst latch phase with nonstandard timing.
//! - U-1627 — sprite search/fetch strobe phase and fetch-budget overflow.
//! - U-1628 — CPU wait and unpopulated VRAM reads on hardware.
//! - U-1629 — DMA priority, interruption and reprogramming edges.
//! - U-1630 — MWR CG select latch and plane placement.
//!
//! # References
//!
//! 1. Hudson Soft, [HuC6270 CMOS Video Display Controller Manual],
//!    §§2.1–2.5, pages H7-2–H7-26.
//! 2. PC-FX development community, [PC-FX Programming Notes], PC-FX map.
//! 3. `SourMesen`, [Mesen2] at `20ba206cef5ba207c21203176d02cb9f43dda9fb`.
//!    `Core/PCE/PceVdc.cpp:13–42,71–285,287–510,512–661,663–825,827–979,
//!    981–1155,1157–1349,1351–1529`,
//!    `Core/PCE/PceVdc.h:60–138`, `Core/PCE/PceConstants.h:7–44`.
//! 4. drhelius, [Geargrafx] at `9e871983493275a77c56829a33d432d940e18f39`.
//!    `src/huc6270.cpp:446–758,777–1027`, `src/huc6270_inline.h:197–417`.
//! 5. Mednafen PCE, [Beetle PCE] at `974fe085a9842be2069afc95beaf469a90e9ae44`.
//!    `mednafen/hw_video/huc6270/vdc.cpp:264–408,415–459,556–585,
//!    651–748,864–1016,1096–1176,1305–1377,1493–1502`.
//! 6. pce-devel, [HuC6270 development notes], VRAM widths and burst mode
//!    (see quirk 5 and U-1630).
//! 7. Charles `MacDonald`, [TurboGrafx-16 Hardware Notes], §§5.0–5.3.
//! 8. Hudson Soft, `HuC6270` manual §§2.1.1 and 2.5 (16-bit interface),
//!    PC-FX Programming Notes, and [PC-FX development discussion]
//!    (VDC VRAM population).
//!
//! **Provenance.** Stage 1 inspected the pinned Mesen2, Geargrafx and Mednafen
//! implementations, plus hardware documents. Stage 2 implements from this
//! specification and its own tests. Whoever read those implementations may
//! also implement this component, copying no code from them.
//!
//! [HuC6270 CMOS Video Display Controller Manual]: https://archive.org/download/PCEDev/HuC6270%20-%20CMOS%20Video%20Display%20Controller%20Manual.pdf
//! [PC-FX Programming Notes]: https://github.com/pcfx-devel/PC-FX_Programming_Notes
//! [PC-FX development discussion]: https://www.pcengine-fx.com/forums/index.php?topic=18435.0
//! [Mesen2]: https://github.com/SourMesen/Mesen2/tree/20ba206cef5ba207c21203176d02cb9f43dda9fb/Core/PCE
//! [Geargrafx]: https://github.com/drhelius/Geargrafx/tree/9e871983493275a77c56829a33d432d940e18f39
//! [Beetle PCE]: https://github.com/libretro/beetle-pce-libretro/tree/974fe085a9842be2069afc95beaf469a90e9ae44
//! [HuC6270 development notes]: https://github.com/pce-devel/huc/wiki/HuC6270
//! [TurboGrafx-16 Hardware Notes]: https://github.com/asterick/TurboSharp/blob/master/Text/pcetech.txt

#![no_std]
#![forbid(unsafe_code)]

pub mod vce;
pub mod vpc;

/// VRAM words populated per VDC on the PC Engine family. \[3]
pub const PCE_VRAM_WORDS: usize = 0x8000;

/// On-chip SATB capacity in 16-bit words. \[1] H7-20
pub const SATB_WORDS: usize = 256;

/// Number of four-word entries in the internal SATB. \[1] H7-20
pub const SATB_ENTRIES: usize = 64;

/// Capacity of the sprite search result in 16-pixel-wide cells. \[1]\[7]
pub const SPRITE_CELLS_PER_LINE: usize = 16;

extern crate alloc;

mod state;
mod vdc;

pub use state::StateError;
pub use vdc::{
    Access, Beam, BusOwner, BusTransfer, Layer, Pixel, Port, RasterTick, Vdc, VramGeometry, Wait,
};

#[cfg(test)]
mod tests;
