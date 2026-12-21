// SPDX-License-Identifier: MPL-2.0
//! Game Boy PPU and display DMA — DMG-CPU, CPU MGB, CPU CGB and AGB compatibility hardware.
//!
//! # Used in
//!
//! DMG-0/A/B/C Game Boy, MGB Game Boy Pocket, CGB-0/A/B/C/D/E Game Boy Color,
//! and Game Boy software on the AGB host. Physical model, CGB software mode,
//! CPU speed and boot handover are independent inputs. CGB in DMG compatibility
//! still uses the colour-family PPU and buses. SGB is a later composition.
//! `SameBoy`'s pinned model list covers DMG-B/C, MGB, all six CGB revisions and
//! AGB-A. Use DMG-B behaviour for DMG-0/A pending measurements, and AGB-A as
//! the initial AGB profile. See §12 and U-2016 (single-source (`SameBoy`) \[1]\[8]).
//!
//! # Overview
//!
//! A dot is one PPU clock at 4,194,304 Hz. The `TopEmu` GB domain runs at
//! 2^24 Hz. A dot costs 4 ticks, a normal CPU M-cycle costs 16 ticks, and
//! a double-speed M-cycle costs 8 ticks. A steady raster is 456 dots by
//! 154 lines (70,224 dots or 280,896 ticks, about 59.7275 Hz). The panel
//! receives 160 by 144 pixels. The board timestamps I/O and memory strobes.
//! See §10 for arbitration and §11 for frame output (consensus \[1]\[2]\[5]\[8]\[11]).
//!
//! # Register / port map
//!
//! ```text
//! Address     Name       Write / fields                      Read
//! 8000–9FFF   VRAM       Tile data and 32x32 maps            Selected bank, gated
//! FE00–FE9F   OAM        40 entries of Y, X, tile, flags     OAM byte, gated
//! FF40        LCDC       7 LCD, 6 window map, 5 window,      Stored byte
//!                        4 BG/window data, 3 BG map,
//!                        2 OBJ height, 1 OBJ, 0 BG/priority
//! FF41        STAT       6 coincidence, 5 OAM, 4 VBlank,     7=1, enables, 2 match,
//!                        3 HBlank interrupt enables          1:0 reported mode
//! FF42/43     SCY/SCX    BG scroll Y/X, modulo 256           Stored bytes
//! FF44        LY         Ignored                             Raster Y, see §5
//! FF45        LYC        Coincidence compare target          Stored byte
//! FF46        DMA        Start/restart from page value<<8   Last written page
//! FF47        BGP        Four 2-bit BG/window shades        Stored byte
//! FF48/49     OBP0/1     Four 2-bit OBJ shades (0 unused)    Stored bytes
//! FF4A/4B     WY/WX      Window Y and X+7                    Stored bytes
//! FF4C        KEY0       Boot-only CGB software mode         FF
//! FF4F        VBK        Bit 0 CPU VRAM bank                 FE | bank on colour family
//! FF50        BANK       Bit 0 closes boot handover          Board-owned
//! FF51/52     HDMA1/2    Source high / low & F0             FF
//! FF53/54     HDMA3/4    Destination high / low & F0        FF
//! FF55        HDMA5      7 HBlank select, 6:0 blocks-1      7 inactive, 6:0 remaining-1
//! FF68/6A     BCPS/OCPS  7 increment, 5:0 byte index        7, 6=1, 5:0 index
//! FF69/6B     BCPD/OCPD  Indexed BG/OBJ palette byte         Indexed byte, gated
//! FF6C        OPRI       Bit 0 selects OBJ priority order    FE | latch on colour family
//! ```
//!
//! VBK writes and HDMA registers are gated by CGB software mode. Palette and OPRI
//! exceptions during boot and compatibility are in §7. OAM's unusable
//! neighbour `$FEA0–$FEFF` participates in DMG corruption (§8), with ordinary
//! unusable-area decode owned by the board. Register layout is consensus
//! \[1]\[2]\[5]. Boot and edge details follow \[1] where cited.
//!
//! # Behaviour and quirks
//!
//! ## 1. Raster and OAM search
//!
//! ```text
//! Raster         Phase                           Nominal duration
//! 0–143          2 — OAM search                  80 dots
//!                3 — pixel transfer              172 dots + stalls (§2–4)
//!                0 — HBlank                      456 - 80 - transfer length
//! 144–153        1 — VBlank                      456 dots per line
//! ```
//!
//! A scan visits all 40 OAM entries in ascending address order at one entry
//! per two dots. Select the first ten whose interval `[Y-16, Y-16+height)`
//! contains the physical line. Height is LCDC.2 at each selection. X=0 and
//! off-right entries still occupy slots. Retain the selected Y, X and OAM
//! index for transfer. Fetch tile and flags during mode 3. The first
//! line after LCD enable omits the search (§6). These counts and the Y-only
//! limit are consensus \[1]\[2]\[5]. The reference samples each Y/X pair
//! at the start of its two dots on colour-family silicon and at the end on
//! DMG family (single-source (`SameBoy`) \[1]).
//!
//! ## 2. FIFO timing and the exact transfer-length rule
//!
//! Count dots from mode 3 entry. The transfer ends at the tail of the
//! iteration that advances the logical output cursor past pixel 159.
//! A working timing state is the signed cursor, both queues, the BG/window
//! fetch phase, the window latches and the pending OBJ list. Register writes
//! are inputs at their strobes (§4). Pixel timing uses this recurrence
//! (single-source (`SameBoy`) \[1], ordinary penalties corroborated by \[2]\[3]).
//!
//! - Spend five lead-in dots before FIFO work. Clear both queues and prefill
//!   the BG queue with eight dummy entries. The logical cursor starts at -16.
//!   The BG fetch has six consecutive one-dot phases, address and data for
//!   map entry, low plane and high plane. A CGB map read also samples bank 1
//!   attributes. Push eight entries on the high read if the queue is empty,
//!   or wait in the push phase until space for the full group. The opportunity
//!   to consume a pixel precedes the ordinary BG fetch step on that dot.
//!   The initial BG map column is SCX >> 3 during alignment. Afterwards
//!   use floor((SCX + cursor + 8 - adjustment) / 8) modulo 32, with
//!   adjustment 1 on colour-family ordinary fetch steps and 0 during
//!   OBJ service or on DMG. Window fetches use the internal tile column,
//!   incremented once per high-plane phase, modulo 32.
//! - In an ordinary iteration, compare WX (§3), service eligible objects,
//!   then pop a BG pixel if available and pop the corresponding OBJ entry if
//!   present. The first alignment pop for which `cursor mod 8 = SCX mod 8`
//!   jumps the cursor to -8 before its increment. Earlier pops advance it by
//!   one. A missed compare at -9 wraps to -16. Cursor values below zero
//!   consume entries without LCD output. Cursor 0–159 emits one pixel per
//!   successful pop. An empty BG queue advances the fetcher without moving
//!   the cursor. A pending fetch at raw OBJ X=0 also inhibits the initial pop.
//! - The exact reference duration to `HBlank` on an ordinary normal-speed
//!   line is `5 + (N - 1) + S + W`. N counts ordinary FIFO iterations up to
//!   and including the last pixel, including empty-queue iterations. S counts
//!   dots spent in object service without a pop. W counts separately timed
//!   window edges (§3). The final ordinary iteration ends at the `HBlank` edge
//!   without an additional scheduled dot. Double-speed STAT and bus release
//!   follow the extra edge dot in §5 and §8. The no-window/no-OBJ invariant is
//!   N = 168 + (SCX & 7), S = W = 0, hence 172 + (SCX & 7).
//! - OBJ eligibility compares raw X to `cursor + 8` (negative results
//!   clamp to 0). Drop entries whose comparator position has passed. Service
//!   eligible entries in increasing X and then OAM index. Wait one dot per
//!   BG phase until the high-plane read or push phase **and** a nonempty BG
//!   queue. Then service six dots in groups of 1, 2, 2, 1. Advance BG at the
//!   start of the first and second groups. Sample OBJ tile/flags at the start
//!   of the second, low plane at the start of the third and high plane at
//!   the start of the fourth. Overlay the eight OBJ entries at the current
//!   pop position. Leave BG suspended through those last two groups.
//! - On a stable line the usual first OBJ in a BG or window tile costs
//!   `6 + max(0, 5 - p)` dots, where p is the leftmost OBJ pixel's phase
//!   0–7 in the tile under that pixel (BG phase includes SCX, window phase
//!   restarts at the trigger). Later objects in the same serviced tile
//!   ordinarily cost six dots each. Same-X objects share the ready BG phase
//!   and still require individual six-dot fetches. Transparency and overlay
//!   priority never waive a fetch. A first raw X=0 object normally takes
//!   11 dots before scroll discard, with another six per same-X object
//!   once the BG phase is ready. Raw X=167 can fetch before the last visible
//!   pixel. Raw X>=168 cannot. Window/startup interactions use the recurrence.
//! - On DMG-family silicon, LCDC.1 clear gates fetch eligibility and cancels
//!   a fetch in progress at its next abort check (after each alignment dot
//!   and after the first three service groups). Charge elapsed stall time,
//!   discard the partial OBJ row, resume the ordinary pop/fetch sequence
//!   and retire the entry when its X has passed. Once the final sample
//!   group starts, overlay completes. On CGB-family silicon, service runs
//!   even with LCDC.1 clear, including compatibility mode. Both families
//!   test LCDC.1 at output. Turning the LCD off discards the transfer.
//! - For a stable on-screen window start the empty BG queue costs six
//!   more dots. Each re-trigger can create another refill cost. Charge
//!   those stalls at the actual queue and cursor state, since the restart
//!   can overlap alignment or an OBJ wait. Under extreme write sequences
//!   with a transfer still unfinished at the line boundary, the reference
//!   aborts the line and resumes with the previous selection on the next
//!   visible line, or enters `VBlank`. Treat the unresolved output and IRQ
//!   details of this path as U-2010 (\[1] display lines 1563–1583, 1716–1755).
//!
//! ## 3. Window trigger and row latch
//!
//! Start with Y match clear and the window row counter at -1. A line
//! boundary checks WY equality while LCDC.5 is enabled. A WY or LCDC write
//! can also schedule a compare on the next eligible phase, including in
//! mode 3. In the reference, use a repeating eight-half-dot phase.
//! The compare occurs at phase 2 on double speed, phase 0 on CGB normal
//! speed and phase 6 on DMG normal speed (counting from the reference
//! line phase, from an exact match wait a full eight half-dots). On CGB
//! normal speed a mode-3 delayed WY compare suppresses the horizontal
//! match once. The frame Y latch remains set after equality and clears on
//! frame wrap or LCD off. Use the physical line on CGB normal speed and
//! the comparator line when valid on DMG or double speed (single-source
//! (`SameBoy`) \[1]). The reference keeps Y match across window-disable
//! writes. Pan Docs reports a CGB reset in that case (U-2010 \[2]).
//!
//! The ordinary WX check is `cursor + 7 == WX`, including clipped pixels
//! before x=0. DMG can also match `cursor + 6` when WX has been stable
//! over the write-edge dot. A trigger increments the internal row (first
//! row 0), sets tile column 0, clears only the BG FIFO and starts a fresh
//! map-address phase. The row supplies both map Y and pattern Y. Clearing
//! LCDC.5 retains queued pixels and returns to BG at the next map-address
//! phase. Re-enable with a forthcoming WX match can trigger again and
//! increment the row on the same scanline. A truly skipped window does
//! not advance the row. The reference resets the row near the end of line
//! 143 and on LCD enable (\[1]\[6], hw-measured for window re-entry on
//! Currie's tested units \[6], reference edge choices single-source (`SameBoy`)).
//!
//! WX=0 can match during the initial alignment at cursor -15 through -7,
//! and also at -16 when fine scroll is nonzero. The left edge is then
//! clipped by fine scroll. Charge one extra isolated dot W on DMG with
//! nonzero fine scroll before the restart. During a restart still in
//! alignment, the comparator accepts phase 6 for SCX fine value 7. These
//! conditions determine the net timing rather than adding the usual six
//! to an unmodified SCX penalty. Pan Docs describes a one-dot shortening
//! under fine scroll (\[1]\[2], U-2010).
//!
//! On DMG, WX=166 advances the window row at the right-edge compare and
//! can arm the next scanline with window active and column 1 at `HBlank`
//! (a separate row increment in the reference). A stable 166 can thus
//! display a full-width, line-offset window. CGB permits the x=159
//! trigger with a possible early mode-0 IRQ source. WX>=167 cannot start
//! a new window. Changing WX after a start can inject a zero-index BG
//! pixel on a tile boundary (DMG, or CGB with WX=0 in the reference).
//! In the DMG late-match path the reference can also back up the panel
//! write position by one while the logical cursor keeps advancing. The
//! last panel cell then repeats the previous pixel at `HBlank`.
//! A disabled DMG window can also inject a zero at a matching empty-FIFO
//! push. Track that extra FIFO entry in N. The precise comparator and
//! pixel-insertion exceptions are single-source (`SameBoy`) \[1]\[2], U-2010.
//!
//! ## 4. Live writes and pixel priority
//!
//! Fetch-time values travel with the queued pixels. Apply palette lookup
//! and visibility at the pop. Use the board's in-M-cycle write phase
//! from the SM83 proposal contract. Baseline phase below is the ordinary
//! write edge used for an unlisted register. Offsets are CPU T-cycles
//! (single-source (`SameBoy`) \[1], SCY sampling and selector mixing hw-measured
//! on tested profiles \[6], unresolved same-edge cases U-2011/U-2007).
//!
//! ```text
//! Input    Consumer                                Write-edge distinctions
//! SCX      fine compare at startup, live coarse    DMG and CGB double: 2 T early
//!          at map address, modulo 32 columns       CGB normal: baseline
//! SCY      map Y and both pattern Y reads          DMG: 1 T early
//!          CGB-D/E and AGB take Y at map phase     CGB family: baseline
//! BGP/     palette at pop in DMG software mode     DMG: 2 T early, old OR new for 1 T
//! OBP0/1                                            CGB normal: 1 T early through C,
//!                                                   2 T early from D, no OR
//!                                                   CGB double: baseline
//! LCDC.7   raster run/reset (§6)                   CGB double changes at baseline
//! LCDC.6   window map at map-address stage         0=9800, 1=9C00
//! LCDC.5   window trigger, WY scheduling, map      clearing waits for next map fetch
//! LCDC.4   BG/window pattern address per plane     0=9000 + signed tile*16,
//!                                                   1=8000 + unsigned tile*16
//! LCDC.3   BG map at map-address stage             0=9800, 1=9C00
//! LCDC.2   height at OAM selection and per plane   0=8, 1=16, tall OBJ ignores tile bit 0
//! LCDC.1   OBJ fetch gate/abort and pop (§2)        early DMG abort can precede steady write
//! LCDC.0   BG visibility or master priority        read at pop, CGB double at baseline
//! WX       live horizontal match                   CGB normal 1 T late,
//!                                                   DMG inhibits late match for 1 T
//! WY       Y compare at next eligible phase        baseline write, persistent match latch
//! CRAM     permitted data write, palette at pop    gated by its own access edge (§7, §8)
//! ```
//!
//! DMG LCDC writes expose the OR of old and new bit 0 transiently, with
//! an early falling OBJ gate during a fetch or at x=0 (MGB excludes the
//! x=0 rule). The steady value follows one T later. Double-speed CGB
//! applies bits 6–1 two T early and keeps bits 7 and 0 until the steady
//! write. A CGB normal-speed 1-to-0 change of bit 4 can substitute the
//! tile index for unsigned indices below 128, or resample the old
//! data area for the other indices. CGB-D uses a changed address
//! (clear address bit 12, use the low plane on a high-plane conflict).
//! Double speed exposes a two-T conflict window for either direction.
//! A coincident CGB WX match can hold the old map entry or repeat the
//! opposite bitplane. See \[1]\[6] and U-2011 for the unresolved hardware
//! direction, previous-data latch and revision details.
//!
//! Select opaque OBJ pixels before mixing with BG. In coordinate priority,
//! smaller raw X wins, then lower OAM index. In index priority the lower
//! OAM index wins regardless of X. A higher-priority OBJ hidden by BG does
//! not reveal a lower-priority OBJ. BG map bank 0 provides the tile index.
//! In CGB mode bank 1 provides palette bits 2:0, VRAM bank bit 3, X/Y
//! flip bits 5/6 and BG priority bit 7. Bit 4 is unused. OBJ flags are
//! palette 2:0 and VRAM bank 3 in CGB mode, OBP select 4 in DMG software
//! mode, X/Y flip 5/6 and behind-BG 7. Apply a vertical flip to the whole
//! 8x16 pair. Pixel index 0 is transparent only for OBJ.
//!
//! ```text
//! Top OBJ opaque and enabled?   BG pixel index   Software mode / flags     Output
//! No                            any              any                       BG
//! Yes                           0                any                       OBJ
//! Yes                           nonzero          DMG, OBJ behind BG set    BG
//! Yes                           nonzero          DMG, OBJ behind BG clear  OBJ
//! Yes                           nonzero          CGB, LCDC.0 = 0           OBJ
//! Yes                           nonzero          CGB, LCDC.0 = 1 and       BG
//!                                                (BG priority or OBJ behind BG)
//! Yes                           nonzero          other CGB case            OBJ
//! ```
//!
//! LCDC.0 clear in DMG software mode forces BG/window index 0 at output.
//! CGB native mode still displays BG/window with bit 0 clear. These rules
//! are consensus \[1]\[2]\[5]. Coordinates and native attributes are
//! independent of the order selected by OPRI (§7).
//!
//! ## 5. STAT, LY and coincidence
//!
//! The interrupt signal is the OR of `HBlank` & bit 3, `VBlank` & bit 4,
//! OAM & bit 5, and coincidence & bit 6. Only a low-to-high transition
//! sets IF.1. A second source while the line stays high is blocked, even
//! if the CPU cleared IF.1. IF.0 is a separate `VBlank` event. Sample effective
//! source levels, which can lead the STAT mode bits. There is no mode-3
//! source. A DMG STAT write stages all enables for one T before the real
//! mask (the HBlank-to-OAM edge can suppress the temporary OAM enable if
//! `HBlank` alone was already enabled). CGB has no DMG-style all-enabled
//! pulse. CGB normal speed retains the old bit 6 for the first T and
//! double speed retains old bit 3. IRQ edge rules are consensus \[1]\[2].
//! Transient write ordering follows \[1] (single-source (`SameBoy`), U-2012).
//!
//! Use the following offsets from the reference physical line boundary.
//! They locate the exposed status and comparator separately from the
//! nominal phase spans in §1 (single-source (`SameBoy`) \[1]).
//!
//! ```text
//! Line/offset           LY readback and status / comparator events
//! visible +3            expose LY; source 2 arms before STAT reports 2
//!                       on nonzero lines; comparator briefly unavailable
//! visible +4            report 2; compare current line; end entry source pulse
//! visible +84           report 3 (80 dots after report 2)
//! transfer end         normal speed reports 0; double speed reports 0 one dot later
//! transfer end +1      normal mode-0 STAT update, also the double-speed update
//! 144–152 +0            comparator temporarily unavailable
//! 144–152 +2            expose LY; line 144 can request OAM STAT if wire was low
//! 144–152 +4            compare current line
//! 144 +5                report 1, request IF.0, allow bit 5 entry request,
//!                       evaluate mode-1 STAT source
//! 153 +0                preserve prior LY temporarily, unavailable comparator
//! 153 +2                expose LY=153
//! 153 +4                CGB-D and later: compare 153
//! 153 +6                DMG through CGB-C normal: expose LY=0, compare 153
//!                       CGB-0 through C double speed: compare 153, LY still 153
//! 153 +8                all: expose LY=0; through C at normal speed temporarily
//!                       invalidate compare; later/double-speed retain compare 153
//! 153 +12               compare 0; mode 1 continues to the end of the line
//! ```
//!
//! While unavailable, hold the coincidence IRQ latch. Through CGB-C at
//! normal speed the status flag clears in that interval. Later and
//! double-speed profiles retain it. Re-evaluate on LYC write when the
//! comparator is live. CGB defers the update on line-transition intervals,
//! can sample 153 on an LYC strobe immediately after LY first exposes 153,
//! and can briefly compare to 153 on a write within twelve dots after the
//! line-153 comparator switches to 0. See U-2012 for subphase validation.
//! LCD off freezes the reference STAT comparison/update while LY reads 0.
//! Enabling starts a live comparison against 0. The reference can mask a
//! reported mode 2 to mode 0 during OAM DMA, independently of the physical
//! scan and source latches (single-source (`SameBoy`) \[1]).
//!
//! ## 6. LCD enable, disable and the first frame
//!
//! LCDC.7 falling stops the raster at its strobe, discards pending fetches
//! and the partial output, resets LY and reported mode to 0, releases PPU
//! OAM, VRAM and CRAM blocks and resets window eligibility. RAM contents,
//! writable STAT enables and LYC survive. DMA can still own a bus. No
//! raster IRQ occurs while off. The compare latch is refreshed at enable.
//! The blank output starts at the off edge and the session schedules
//! synthetic cuts every 70,224 dots from that edge. Synthetic cuts do not
//! generate IF.0. The first real cut is the next line-144 `VBlank` entry.
//! The frame cuts follow `TopEmu` D4 \[8]. The reset rules follow \[1]\[2].
//!
//! Start at line 0, with no mode 2 IRQ or selected sprites. Relative to
//! the first startup dot (DMG has one additional startup dot), STAT reads
//! mode 0 from dot 0, OAM writes close at dot 76, and mode 3 begins at
//! dot 78 with both OAM directions closed. VRAM closes with mode 3 on
//! DMG and CGB double speed, and at dot 83 on CGB normal speed. Colour
//! palette data closes at dot 80. The FIFO starts at dot 83 and the
//! ordinary transfer rule applies. The reference debits eight dots
//! from the first line's `HBlank` (448 scheduled dots for line 0, plus
//! the DMG startup dot) and then uses ordinary line lengths. For a
//! blank sprite/window list and SCX=0 the normal-speed STAT mode-0
//! transition is at startup dot 250. Starting with line 1, normal
//! phases resume. Mooneye observes the direct 0-to-3 transition on DMG
//! and MGB, and identifies two families of different CGB startup traces
//! (hw-measured \[7]). Reference dot phases are single-source (`SameBoy`)
//! \[1], U-2012. The first restarted raster is suppressed at the output
//! (§11) while its timing, memory locks and IRQs still run.
//!
//! ## 7. Palette RAM and boot handover
//!
//! Two 64-byte CRAM arrays each hold eight palettes of four little-endian
//! RGB555 words. Bits 4:0 are R, 9:5 G, and 14:10 B. Bit 15 can be stored
//! and read, and is ignored by rendering. BCPS/OCPS are separate six-bit
//! cursors with individual increment enables. Every data-port write
//! increments its cursor modulo 64 when enabled, even a write rejected
//! by the mode-3 data lock. Reads never increment. Index ports are
//! available during mode 3. Locked data reads give FF and writes leave
//! CRAM unchanged (consensus \[1]\[2]).
//!
//! KEY0 selects the boot software mode. The normal DMG switch is bit 2.
//! In `SameBoy` either bit 2 or bit 3 selects the compatibility rendering
//! path. BANK bit 0 makes the selection sticky until reset. Boot may
//! populate both CRAM arrays even after it selects compatibility and
//! before BANK. After compatibility handover BCPD/OCPD read FF and
//! ignore writes without increment. The index ports remain readable
//! and writable on colour-family hardware in the reference. VBK is
//! write-locked and normal boot handover leaves bank 0 selected. `SameBoy`
//! still reports the stored bank on reads in compatibility mode.
//! In compatibility mode BGP and OBP0/1 map pixel indices to CRAM
//! entries, using BG palette 0 and OBJ palette 0 or 1.
//!
//! OPRI bit 0 clear selects index order, set selects coordinate order.
//! On DMG, coordinate order is inherent. In CGB boot, an OPRI write
//! changes both readback and effective order. After ordinary native
//! handover it can change readback while effective order stays latched.
//! After ordinary compatibility handover writes are discarded. The
//! reference still exposes the stored bit in compatibility. KEY0 bit 3
//! keeps the OPRI effect writable in the reference. Pan Docs differs
//! about compatibility readback and documents a possible special PGB
//! mode for bit 3 (single-source (`SameBoy`) \[1]\[2], U-2015).
//!
//! ## 8. PPU access windows and the DMG OAM bug
//!
//! ```text
//! Phase                 CPU VRAM      CPU OAM       CGB CPU CRAM data
//! 0 / 1 / LCD off       open          open          open
//! 2                     open          closed        open
//! 3                     closed        closed        closed
//! ```
//!
//! These are the interior phases. At an edge use separate read and write
//! gates (consensus for interiors \[1]\[2]\[5], reference edges \[1]).
//! At visible line start OAM writes close at +0 CGB normal, +2 CGB
//! double and +4 DMG. OAM reads close at +3 except pre-D CGB double
//! (+4). In the final four search dots DMG closes VRAM reads early and
//! reopens OAM writes until mode 3. Mode 3 closes both VRAM and OAM
//! directions, CRAM data closes three dots later on ordinary lines.
//! At its end normal speed releases VRAM and OAM writes, plus OAM
//! reads through CGB-C. CGB-D and later OAM reads and all double-speed
//! VRAM/OAM gates release one dot later. CRAM stays closed to end+3,
//! opens there at double speed, and opens at end+5 at normal speed.
//! Memory reads denied by these PPU gates return FF. Denied writes
//! have no ordinary memory effect. OAM corruption and CRAM index
//! increment are separate side effects. Initial-line timings are in §6.
//! During the first released VRAM dot at normal speed the PPU can still
//! alias a CPU read. DMG clears address bit 12 if the last pattern address
//! had it clear. On CGB, a CPU address with bit 12 set selects the last
//! map address (or reads 00 through CGB-C if the last pattern address had
//! bit 12 clear). With CPU bit 12 clear, it reads the last pattern address
//! when that bit was clear there too, or the CPU VRAM latch otherwise.
//! CGB-E/AGB also refresh the latch with the CPU-requested byte in the
//! latter case (single-source (`SameBoy`) \[1], U-2012).
//!
//! The board forwards each SM83 §10–11 bus event `(kind, address, idu)`
//! at its strobe. Only physical DMG-family silicon qualifies. Fetch is
//! read, Internal with a driven IDU pre-operation address is write-type,
//! and Internal without an address is inert. Match FE00–FEFF for either
//! bus access or driven IDU operand (increment, decrement or pass).
//! During mode 2 the DMG row latch starts at 0. After visiting either
//! entry with index i it selects row `1 + floor(i/2)`. The final pair
//! briefly selects the boundary past row 19, then the latch is invalid.
//! A CPU write invokes the write pattern. A CPU read invokes the read
//! pattern, without an extra IDU event for the combined rows of SM83
//! §10. Keep the event's IDU data for eventual qualification of the
//! combined pattern. CPU readback is FF under the OAM gate independently
//! of the corruption (single-source (`SameBoy`) \[1]\[9], U-2013/U-2003).
//!
//! OAM has twenty 8-byte rows of four little-endian words. Let R[k]
//! mean word k of the PPU-selected row, P the preceding row, Q two
//! rows back, and T four rows back. Use old operands from the same
//! strobe. The usual write pattern for a row after the first replaces
//! R[0] with bitwise majority(R[0], P[0], P[2]) and copies P[1:3]
//! to R[1:3] inclusive. The CPU data byte and low address bits have
//! no influence on interior-row corruption.
//!
//! The reference read pattern copies P into R after the following
//! changes. For the interior offsets below, values describe the new
//! P[0]. A row copied backward receives all four words of updated P
//! (single-source (`SameBoy`) \[1]).
//!
//! ```text
//! Row r                P[0] after read                                      Also copy P to
//! r odd                P[0] OR (R[0] AND P[2])                             none
//! r = 2 mod 4          b AND (a OR c OR d) OR (a AND c AND d)              Q
//!                      a=Q[0], b=P[0], c=R[0], d=P[2]
//! r = 0 mod 4, MGB     (c AND (a OR b OR d OR e)) OR (b AND d AND e)       Q,T
//!                      a=R[0], b=P[2], c=P[0], d=Q[0], e=T[0]
//! r = 4, DMG           (c AND (a OR b OR d OR e)) OR (a AND b AND d AND e) Q,T
//! r = 8, DMG           (p AND (t OR q OR (~u AND v) OR s OR r0))           Q,T
//!                      OR (s AND q AND t), p=P[0], t=T[0], q=Q[0],
//!                      u=P[1], v=Q[1], s=P[2], r0=R[0]
//! r = 12, DMG          same as MGB row rule                                Q,T
//! r = 16, DMG          c OR (a AND b AND d AND e)                           Q,T
//! ```
//!
//! Mirror R to row 0 after read at r=16, and on MGB also at r=8.
//! Interior corruption leaves row 0 alone as a directly selected row.
//! At scan edges `SameBoy` has separate address-dependent effects for
//! the initial row latch and the terminal scan latch (U-2013). At the
//! initial edge an allowed CPU write lands first, then row 0 takes tail
//! words from the addressed row and its first word is the majority of
//! its old first word, addressed-row first word and addressed word.
//! If the first edge blocks a read, use the same three operands in
//! the read formula with addressed-row first word as the OR input,
//! write the result to both first words and copy the tail into row 0.
//! At the terminal edge an unlocked write first copies the last row
//! into the addressed row except the addressed word, whose two bytes
//! each use majority with old destination, last-row byte at offset 4,
//! and corresponding last-row byte. Then write the CPU byte. A blocked
//! read can feed the last row back into the CPU-addressed row, with the
//! selected last-row word mixed first (§ reference \[1], memory lines
//! 540–619, 1373–1418). Keep scan-end OAM effects separate from ordinary
//! mode-3 lockout.
//!
//! Pan Docs' combined read+IDU write pattern would first use the
//! r=2-mod-4 formula above on P[0] for rows 4–18 regardless of row
//! class, copy modified P to Q and R, then apply its normal read
//! pattern. The Pan Docs normal read uses `P[0] OR (R[0] AND P[2])`
//! for R[0] and copies P's tail. First four and last rows skip the
//! combined prepass. A write plus IDU remains a single write. This
//! comparison documents the alternate pattern without introducing
//! extra events to the SM83/SameBoy contract (\[2]\[9], U-2013).
//!
//! ## 9. DMA engines
//!
//! **OAM DMA.** FF46 selects a page and schedules 160 byte transfers to
//! FE00–FE9F, one per CPU M-cycle (640 dots normal, 320 double, plus
//! startup). Source can be cartridge, VRAM (selected VBK) or WRAM.
//! `SameBoy` mirrors E000–FFFF down by 2000 on DMG and fills FF on CGB
//! family. The M-cycle containing the FF46 write is M0. A fresh DMA
//! keeps OAM readable at M1 subject to PPU gating and denies it at M2,
//! when the new copy begins. M2 through M161 carry bytes 0–159.
//! For restart, old DMA continues through M0 and M1, including its
//! occupied source bus and blocked OAM, until M2 takes over with new
//! source and destination index 0. If the old transfer ends during
//! the delay, track its completion independently. Mooneye verifies
//! the CPU-visible timing on named families (hw-measured \[7]). The
//! reference preserves restart OAM denial but replaces the transfer
//! cursor immediately. Exact bus drive and writes in the two restart
//! cycles are U-2014. See §10 for reference warm-up phases and conflicts.
//!
//! When the DMA owns OAM, the reference mode-2 search loses fresh Y/X
//! values and uses prior OAM bus latches. Most revisions are reported
//! to see off-screen objects (\[2]). During mode 3 tile and flags can
//! come from the aligned word selected by DMA at the read phase.
//! Keep address parity within that word. First and last M-cycle bus
//! phases are U-2014. The reference pauses OAM copy time during HALT
//! and STOP and suppresses mode-2 selections during a paused transfer
//! through CGB-D, with CGB-E/AGB using the available word. Unit-specific
//! DMG cases and the STOP handoff belong to U-2014/U-2000 (\[1]\[2]).
//!
//! **VRAM DMA.** HDMA1/2 program a 16-bit source aligned down to 16.
//! HDMA3/4 program a 16-bit counter aligned down to 16, with effective
//! destination `8000 OR (counter AND 1FF0)` at block start. During
//! the block the low four address bits count bytes. Mask for memory
//! addressing while preserving the upper counter bits. End the transfer
//! on full 16-bit wrap even if blocks remain. The meaningful sources
//! are 0000–7FF0 and A000–DFF0 at block start. For invalid sources the
//! reference uses the CPU data-bus latch (a high write of E* is
//! treated like F*). Every transferred byte advances both counters,
//! including one using the latch or losing its write to contention.
//! Sample source banking per read and VBK when a burst begins. Preserve
//! the counters on completion, and preserve the high destination bits.
//! See \[1]\[2] (consensus for masking and ordinary copy, single-source
//! (`SameBoy`) for invalid sources and wrap status, U-2017).
//!
//! Writing FF55 while idle latches 1–128 blocks from bits 6:0 plus
//! one. GDMA holds the SM83 from the next grant and runs continuously.
//! HDMA holds it only for one block per eligible visible `HBlank`,
//! including the current `HBlank` if armed in it. The reference grants
//! the `HBlank` request three dots after transfer end. An FF55 write on
//! the last reported-mode-0 dot before mode 2 does not grant immediately. `VBlank` by itself offers no block.
//! An arm while LCD is off runs one block and waits with any remainder.
//! Switching the LCD off during armed HDMA outside mode 0 also grants
//! a block in the reference. HALT skips the `HBlank` request. A wake in
//! mode 0 can take that block when the CPU entered sleep outside mode
//! 0, and later `HBlanks` otherwise qualify as usual. On both speeds
//! the data cadence is one byte per two dots (32 dots/block, 8 normal
//! or 16 double-speed M-cycles for payload). The reference adds two
//! lead-in dots per burst and two tail dots at normal speed, yielding
//! 36 dots for one normal-speed block and 34 in double speed. GDMA
//! pays that overhead once for the continuous burst. The board keeps
//! the same pending SM83 proposal through the hold (§10).
//!
//! FF55 bit 7 reads 0 while armed or transferring and 1 while idle.
//! The low bits are the remaining block count minus one, with FF
//! after normal completion. Write bit 7 clear while HDMA is armed
//! to cancel the remaining work rather than start GDMA. In the
//! reference the write's low bits become inactive readback, whereas
//! Pan Docs keeps the old remaining count. A bit-7-set write reloads
//! the reference count and can arm an immediate block in mode 0.
//! Use the reference readback on abort and wrap (U-2017). GDMA can
//! overlap mode 3. Resolve the simultaneous VRAM access at byte
//! phase per §10 (\[1]\[2], single-source (`SameBoy`) for overlap).
//!
//! ## 10. Board arbitration shared with R-SYS #761 and detector #838
//!
//! These are pure queries over state sampled at the bus strobe. Compute
//! the CPU proposal's scheduled grant first. Arbitration results supply
//! both the actual bus action and the observation for a guest-fault
//! detector. A detector uses the same decision even for a discarded
//! write with a secondary effect. Separate primary CPU access from DMA
//! data or PPU corruption as indicated by the result.
//!
//! ```text
//! bus_of(model, addr) -> Cartridge | Wram | Main | Vram | Oam | Internal
//! owner(strobe, bus) -> Cpu | Ppu | OamDma | VramDma | Contended
//! cpu_held(strobe) -> bool
//! cpu_access(strobe, kind, addr) -> Grant | Hold | ReadFF | Drop
//!                                 | ReadAt(addr) | WriteAt(addr)
//!                                 | DmaConflict(addr, oam_effect)
//! ppu_access(strobe, bus, addr) -> Grant | Constant(byte) | ReadAt(addr)
//! oam_corruption(strobe, kind, address, idu) -> None | Write(row) | Read(row)
//! same_source_bus(strobe, addr) -> bool
//! ```
//!
//! `strobe` includes physical model, speed, gates from §6–8, both DMA
//! phases and addresses, currently driven/source data, bus latches and
//! PPU fetch addresses. Cartridge is 0000–7FFF/A000–BFFF, WRAM is
//! C000–FDFF with board echo decode, VRAM is 8000–9FFF, OAM is
//! FE00–FEFF for arbitration, and FF00–FFFF is internal. DMG combines
//! cartridge and WRAM into Main. Boot mapping and DMA invalid source
//! decode are resolved by the owning reader.
//!
//! ```text
//! Condition                         Cartridge / WRAM      VRAM                 OAM
//! Idle, PPU outside search/transfer CPU                    CPU                  CPU
//! PPU search                        CPU                    CPU (edge gate)      PPU
//! PPU transfer                      CPU                    PPU                  PPU
//! OAM DMA byte, Cart/Main source    OAM DMA source bus     PPU or CPU by gate   OAM DMA
//! OAM DMA byte, WRAM source (CGB)   OAM DMA on WRAM        PPU or CPU by gate   OAM DMA
//! OAM DMA byte, VRAM source         CPU                    OAM DMA / PPU        OAM DMA
//! GDMA / granted HDMA burst         VRAM DMA source bus    VRAM DMA / PPU       PPU/OAM DMA
//! ```
//!
//! A table entry naming two clients means `Contended` if both drive at
//! that strobe. Otherwise the listed active DMA or PPU owns its bus,
//! or the CPU may use a free bus. GDMA/HDMA holds the CPU globally
//! for the burst including setup and tail, so there is no CPU bus
//! sample even on an otherwise free bus. OAM DMA alone never holds
//! the CPU. Apply PPU gates to the effective memory operation as well
//! as the separately decoded OAM gate. These rules are based on
//! \[1]\[2]\[9]. The board-facing results above are `TopEmu` contracts.
//!
//! Ordinary DMG software must run from HRAM during OAM DMA. In the
//! shared-Main case normal cart and WRAM accesses lose their intended
//! target. Keep the actual decode for hardware witnesses: internal
//! registers such as FF46 remain reachable, and the separate VRAM
//! bus has its own source conflict and PPU gate. On CGB the cartridge
//! remains accessible on a WRAM-source transfer and WRAM remains
//! reachable on a cartridge-source transfer. `SameBoy` applies a
//! WRAM bank/offset alias to the latter rather than denying WRAM.
//! Colour compatibility uses the same split buses (\[1]\[2], U-2014).
//!
//! For pure CPU resolution use these reference rules (single-source
//! (`SameBoy`) \[1], provisional hardware details U-2014).
//!
//! ```text
//! Condition                                         Read                         Write
//! HDMA/GDMA owns grant                              Hold                         Hold
//! OAM owned by OAM DMA or blocked by PPU             FF                           Drop (+§8 if qualified)
//! VRAM blocked by PPU                               FF                           Drop
//! No source conflict, access window open            normal bus byte              normal write
//! CGB OAM source >= E000, conflicting cart access   FF                           Drop
//! CGB non-WRAM source < C000 or >= E000,
//!   conflicting WRAM/echo access                    read WRAM alias below        write same alias
//! Other OAM-source conflict                         read last DMA source addr    see overwrite rule below
//! ```
//!
//! In `same_source_bus` require a live byte phase outside the first
//! two warm-up phases (no re-route for OAM/Internal or during a
//! VRAM DMA hold). A request at the next DMA source, or at its DMG
//! echo alias when source >=E000, uses ordinary decode. Otherwise
//! match physical bus. On CGB, WRAM/echo conflicts for every
//! non-VRAM source, and source >=E000 also conflicts with cartridge.
//! The WRAM alias is `C000 | ((next_source-1) & 1000) | (addr & 0FFF)`
//! with normal board bank decode. Same-source reads use the last
//! driven source address with normal mapped readback. This is a
//! re-addressed access, so a constant FF for all blocked addresses
//! would lose observable data. DMG and CGB fresh warm-up OAM read
//! denial and previous DMA restart denial are specified in §9. The
//! reference denies OAM writes during its warm-up, and skips data-bus
//! redirection until after the first byte slot starts (U-2014).
//!
//! Same-source writes use the last source address. For colour-family
//! source addresses below A000 the written OAM byte becomes zero.
//! At A000 and above the collision ANDs the byte with CPU data on
//! DMG and CGB-B, replaces it on CGB-0/A and AGB, and leaves it
//! unchanged on CGB-C/D/E. No normal mapped write occurs for those
//! OAM-byte updates, except that CGB-E/AGB also route a below-A000
//! write to the aliased bus destination. DMG source below A000 routes
//! the write through mapped decode without the direct OAM update.
//! DMA invalid-page fill and WRAM alias returns take precedence as
//! above. R-SYS owns undriven bus handling and cartridge exceptions.
//! gb-ctr describes internal precharge and external pull-ups separately
//! (\[11]). See U-2014 and \[1] memory lines 780–818 and 1829–1872.
//!
//! When DMA reads VRAM while the PPU also reads VRAM, the reference
//! combines their low 13 address bits with OR on DMG. CGB can sample
//! the DMA address alone on one phase, or an AND of PPU and DMA
//! addresses on another and reuse that collision address for the
//! rest of the DMA slot. Preserve the PPU bank for its result and
//! VBK for the competing DMA's OAM byte. During a VRAM-DMA burst
//! a concurrent PPU VRAM read yields 00 and its address can affect
//! the DMA write. With no PPU collision the DMA uses its destination
//! and also writes the other bank if the write gate is closed. With
//! a collision, CGB-E and double speed use the AND of the low 13
//! address bits (with the same other-bank rule). Other normal-speed
//! profiles suppress that write. If OAM DMA runs concurrently its
//! byte positions advance, with the VRAM-DMA byte sometimes driving
//! OAM instead. `SameBoy` samples that competing byte in double speed
//! or at the normal-speed half-slot, and can complete its usual OAM
//! byte on the final VRAM-DMA byte. U-2017 tracks exact silicon edges
//! (single-source (`SameBoy`) \[1], display lines 824–859 and memory
//! lines 1887–1985).
//!
//! ## 11. Canonical display and witnesses
//!
//! Each drawn pixel is a 2-bit shade after BGP/OBP on DMG-family
//! hardware, or a 15-bit RGB555 value after CRAM lookup on CGB/AGB,
//! including compatibility. Where the colour PPU itself cannot fetch
//! a palette, the reference outputs RGB555 zero. The session carries
//! `LcdBlanked` as a separate canonical state, including LCD off and
//! the first restarted frame. A pixel with shade 0 or RGB555 7FFF is
//! still a drawn pixel. On rapid CGB re-enable `SameBoy` can present a
//! retained previous frame during suppression. Keep the D4 blank
//! frame for `TopEmu`'s canonical stream. User palette themes for DMG,
//! LCD tint, AGB host border and colour correction are presentation.
//! Hardware BGP/OBP/CRAM lookups remain in the PPU (\[1]\[2]\[8]).
//!
//! Corpus SHA-1 witnesses for later verification (\[10]). These names
//! locate probes and do not claim a run result for these exact files.
//!
//! ```text
//! dmg-acid2                       e04b6f1b754fca299bea97fc54d00763a6f6b3ef
//! cgb-acid2                       c2514e74e80e10b5a6294ff49ece4ac58ca2ef0d
//! Mealybug m3_window_timing_wx_0   0d6543e180f64150a11dfd523e49a36e7e231983
//! Mealybug m3_lcdc_obj_en_change   7013b0e1c8e8b8eb331fa102d384397e46bc95bb
//! Mooneye intr_2_mode0_timing_sprites 0da02cbb535dae9454c12be138ddbe0af25e308d
//! Mooneye stat_irq_blocking       a7b6f861f8f803ca92aeb581a8629c1a2d49a213
//! Mooneye lcdon_timing-GS         1c1657a2d55e7f8aa45c33a96710695f7133a99e
//! Mooneye oam_dma_start           096e9405975efe21b36a9c30ae04bea452ec225f
//! Mooneye oam_dma_restart         f6cb48ee0477cf9c16a5d78fdf62530d89ecb86f
//! Mooneye oam_dma_timing          729c6739f22c40340eaab7a9957b248bde61c2b0
//! SameSuite gbc_dma_cont          58ef6a671ef8c8e9f3d36090f8db6c7a5af0dd4c
//! SameSuite gdma_addr_mask        c2ab78df31e55fc48fd47f4c2875cd8cb6e62bc4
//! SameSuite hdma_lcd_off          2fbcc18831c6a3830ecd43dfc215903cc99a4418
//! SameSuite hdma_mode0            fee862203eca3a1dcd305520a1f610449ae4cd6a
//! SameSuite blocking_bgpi_increase 867cedfb7210a58b347f1ef32ec4d153040cb6ec
//! ```
//!
//! ## 12. Revision options and differences among references
//!
//! - **DMG-0/A/B/C and MGB.** DMG-B is the fallback for 0/A. Preserve
//!   DMG-C identity. The reference gives MGB different OAM read
//!   corruption signatures and exempts it from the early LCDC.1
//!   gate at x=0. DMG-B measurement alone cannot select the behaviour
//!   of every DMG or the MGB bus-driver revision. U-2013/U-2016.
//! - **CGB-0/A/B/C/D/E.** Through C, SCY is sampled separately per
//!   plane and the LY/STAT offset group is early. From D, Y is
//!   latched and read gates/LY compare have the later schedule.
//!   D has its own LCDC.4 data collision. B uses the AND write
//!   collision rule for OAM DMA. E changes halted OAM DMA scan
//!   behaviour and can redirect colliding VRAM DMA. Keep speed
//!   separate from revision and retain all six model identities.
//! - **AGB.** Use late colour-family raster/SCY and memory gates with
//!   the AGB write-collision branch. The panel and frame-retention
//!   timing of the AGB host are separate from logical GB frame cuts.
//!   The reference has AGB-A evidence and uses a different repeat
//!   countdown from CGB (\[1] display lines 2183–2208). U-2016.
//!
//! The rows describe source inspection at the pinned revisions.
//! `SameBoy` decides reference behaviour where they disagree. Evidence
//! for shared behaviour is consensus when independent sources agree.
//!
//! | Topic | `SameBoy` \[1] | Gambatte \[3] | mGBA \[4] | ares \[5] |
//! |---|---|---|---|---|
//! | Mode-3 OBJ time | Live FIFO phase, six-dot service and DMG mid-fetch abort | Phase-dependent first OBJ plus per-OBJ service, with tile batching | Mode-3 scheduler adds six dots per selected OBJ to its base | Visible path schedules 160 output dots plus 12 |
//! | Window sampling | Live horizontal compare and retrigger, increments window row per trigger | Its dot path checks current WX and tile batching stops at the window boundary | Scanline drawing schedule derives mode-3 end before pixel updates | Latches WX and window enable at mode-3 entry |
//! | First line | 78 startup dots to report mode 3, shortened line | Schedules enable/disable and output phase separately | Uses a mode-2 callback after the startup interval | Schedules 72 dots in mode 0 and 172 in mode 3 on enable |
//! | OAM DMA conflicts | Address redirection and revision-specific data effects | Source-bus conflict table with DMA-position sampling | Conflicting non-OAM reads return FF and conflicting writes are rejected | OAM gated off after DMA startup |
//! | VRAM DMA source | Invalid source uses the bus latch | Source outside accepted regions uses FF | VRAM source start is rejected | Invalid addresses use fallback FF in HDMA |
//!
//! # Known unknowns
//!
//! - U-2010 — Window comparator, restart collisions and overlong transfer termination.
//! - U-2011 — Register strobe alignment and live LCDC/scroll data hazards.
//! - U-2012 — Startup, STAT and late `VBlank` edge timing across revisions.
//! - U-2013 — DMG OAM read and combined corruption at row and CPU strobe boundaries.
//! - U-2014 — OAM DMA startup, restart bus drive, HALT and arbitration by model.
//! - U-2015 — KEY0/OPRI handover and CRAM compatibility access.
//! - U-2016 — Unmeasured DMG, MGB, CGB and AGB profile differences.
//! - U-2017 — VRAM DMA pause, cancellation, wrap and DMA/PPU contention phases.
//!
//! # References
//!
//! 1. Lior Halphon et al., [SameBoy](https://github.com/LIJI32/SameBoy/tree/ea667ad79aa28409f034b1fd6da7304e1844750d).
//!    `Core/model.h:11–39` (profiles), `Core/display.c:195–248,508–649,653–790,819–1125,1471–1513,1533–1584,1660–1845,1846–2139,2151–2243`
//!    (output, gates, FIFO, LY/STAT), `Core/memory.c:9–268,294–337,540–619,629–635,654–724,780–818,1373–1418,1448–1493,1510–1581,1629–1743,1829–1985`
//!    (memory, inputs and DMA), `Core/sm83_cpu.c:31–68,130–305,364–375,1048–1055,1640–1660,1700–1708` (strobe ordering, wake and hold).
//! 2. gbdev contributors, [Pan Docs](https://github.com/gbdev/pandocs/tree/728441ad545534989550d3f6c39782af43800b3b).
//!    `src/Rendering.md:20–77`, `src/pixel_fifo.md:25–125,127–260`, `src/Window.md:18–48`,
//!    `src/Scrolling.md:6–28`, `src/STAT.md:9–61`, `src/Interrupt_Sources.md:6–62`,
//!    `src/LCDC.md:3–114`, `src/Accessing_VRAM_and_OAM.md:1–55`, `src/OAM.md:3–91`,
//!    `src/OAM_Corruption_Bug.md:18–111`, `src/Tile_Maps.md:1–90`,
//!    `src/Palettes.md:10–94`, `src/CGB_Registers.md:33–52,138–187`,
//!    `src/OAM_DMA_Transfer.md:4–57`, `src/VDMA.md:6–87`.
//! 3. Sindre Aamås and libretro contributors, [Gambatte](https://github.com/libretro/gambatte-libretro/tree/c29be25df4e65241cb91830f138e2ef93a4cbdbd).
//!    `libgambatte/src/video/ppu.cpp:163–257,265–310,698–768`,
//!    `libgambatte/src/gambatte-memory.cpp:367–432,554–575,726–765,1020–1062,1139–1170,1255–1264`.
//! 4. Jeffrey Pfau et al., [mGBA](https://github.com/mgba-emu/mgba/tree/568c431e0dbd32c1a1ef24230a423d6414178195).
//!    `src/gb/video.c:549–582,620–675,694–751`,
//!    `src/gb/memory.c:120–140,246–268,344–364,550–647`.
//! 5. ares contributors, [ares](https://github.com/ares-emulator/ares/tree/f14ca4059b788e1f8e57ccafa98d70b0bdfcb558).
//!    `ares/gb/ppu/ppu.cpp:90–197`, `ares/gb/ppu/dmg.cpp:7–80`,
//!    `ares/gb/ppu/cgb.cpp:7–160`, `ares/gb/ppu/timing.cpp:1–17`,
//!    `ares/gb/cpu/timing.cpp:57–82`, `ares/gb/cpu/memory.cpp:63–76`.
//! 6. Matt Currie, [Mealybug PPU measurements](https://github.com/mattcurrie/mealybug-tearoom-tests/blob/70e88fb90b59d19dfbb9c3ac36c64105202bb1f4/the-comprehensive-game-boy-ppu-documentation.md),
//!    `the-comprehensive-game-boy-ppu-documentation.md:11–54`.
//! 7. Joonas Javanainen, [Mooneye Test Suite](https://github.com/Gekkio/mooneye-test-suite/tree/31510e12eea6286d36eea060a6adde755e1067aa),
//!    `acceptance/oam_dma_start.s:21–37`, `acceptance/oam_dma_restart.s:21–25,38–69`,
//!    `acceptance/ppu/lcdon_timing-GS.s:21–34` (includes named hardware results).
//! 8. `TopEmu` [M-GB plan](https://plans.paulo.dev/p/m-gb-game-boy-e-game-boy-color-356977c6),
//!    decisions D1–D6, and issues #742, #755, #761 and #838.
//! 9. `TopEmu` `crates/top-sm83/src/lib.rs:515–616`, SM83 bus events and cycle contract.
//! 10. `TopEmu` media inventory `corpus/testroms/gb.sha1:150,156,4654,4719,4899–4912,5062–5068`
//!     at `c6937599426ce93e17dc3c64116220601f5ec503`.
//! 11. Joonas Javanainen, [Game Boy Complete Technical Reference](https://github.com/Gekkio/gb-ctr/tree/8a7a0128e6cf3ca59cdfdf802d08cf9c53c01d21),
//!     `chapter/console/clocks.typ:6–26` and `chapter/console/memory-buses.typ:3–15`.
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

pub mod fifo;
pub mod oam;
pub mod regs;

#[cfg(test)]
mod tests;

use top_bus::av::{FrameSink, Span};
use top_state::{MemBlock, Pod, StateError, Stateful};
use top_time::GbTimebase;

pub use fifo::{
    BgFetchPhase, BgFifo, BgPixel, Mode3Inputs, Mode3State, Mode3Step, ObjFifo, ObjPixel,
    ObjServicePhase,
};
pub use oam::{
    MAX_LINE_OBJS, OAM_BYTES, OAM_ENTRY_COUNT, OAM_ROWS, OamCorruptionKind, OamLineBuffer,
    OamScanEdge, SelectedObj,
};
pub use regs::{
    CgbSeam, GB_PIXEL_BLANK, LCDC_BG_ENABLE, LCDC_BG_MAP, LCDC_ENABLE, LCDC_OBJ_ENABLE,
    LCDC_OBJ_TALL, LCDC_TILE_UNSIGNED, LCDC_WIN_ENABLE, LCDC_WIN_MAP, PpuBus, PpuModel,
    STAT_ENABLE_MASK, STAT_HBLANK_INT, STAT_LYC_INT, STAT_OAM_INT, STAT_VBLANK_INT, SlicePpuBus,
    TransientGlitches, cgb_rgb555_pixel, dmg_shade_pixel,
};

/// Active STAT interrupt source bits stored in `GbPpu::stat_sources`.
const STAT_SRC_HBLANK: u8 = 1 << 0;
const STAT_SRC_VBLANK: u8 = 1 << 1;
const STAT_SRC_OAM: u8 = 1 << 2;
const STAT_SRC_VBLANK_OAM_PULSE: u8 = 1 << 3;
const STAT_SRC_VALID_MASK: u8 = 0x0f;

/// Internal PPU latch flags stored in `GbPpu::flags`.
const FLAG_SUPPRESSED_FIRST_FRAME: u8 = 1 << 0;
const FLAG_FIRST_LINE_AFTER_ENABLE: u8 = 1 << 1;
const FLAG_PENDING_VBLANK_IRQ: u8 = 1 << 2;
const FLAG_PENDING_STAT_EVAL: u8 = 1 << 3;
const FLAG_BLANK_SPAN_PENDING: u8 = 1 << 4;
const FLAG_WY_TRIGGERED: u8 = 1 << 5;
const FLAG_WY_COMPARE_PENDING: u8 = 1 << 6;
const FLAG_VRAM_RELEASE_ALIAS: u8 = 1 << 7;

/// Sentinel value for `GbPpu::comparator_ly` while the `LY == LYC` comparator is unavailable.
const COMPARATOR_UNAVAILABLE: u8 = 0xff;

/// Complete serializable Game Boy PPU state serialized under chunk `GBPP` v2 (ADR-0025 §6).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct GbPpu {
    #[id(1)]
    pub model: PpuModel,
    #[id(2)]
    pub lcdc: u8,
    #[id(3)]
    pub stat_enable: u8,
    #[id(4)]
    pub scy: u8,
    #[id(5)]
    pub scx: u8,
    /// Physical scanline (`0..154`) of the next dot to execute.
    #[id(6)]
    pub line: u8,
    /// Physical dot (`0..456`, or `0..448` on first startup line) of the next dot.
    #[id(7)]
    pub dot: u16,
    #[id(8)]
    pub lyc: u8,
    #[id(9)]
    pub bgp: u8,
    #[id(10)]
    pub obp0: u8,
    #[id(11)]
    pub obp1: u8,
    #[id(12)]
    pub wy: u8,
    #[id(13)]
    pub wx: u8,
    /// Absolute `DomainId::Gb` tick when `(line, dot)` runs, or `u64::MAX` when LCD is off.
    #[id(14)]
    pub next_dot_at: u64,
    /// CPU-visible `$FF44` (`LY`) including `+2`/`+3` and line-153 wrap delays (R-PPU §5).
    #[id(15)]
    pub exposed_ly: u8,
    /// Live comparator line (`0..=153`), or `0xff` while comparator is unavailable (R-PPU §5).
    #[id(16)]
    pub comparator_ly: u8,
    /// Reported `STAT` mode bits `1:0` before OAM-DMA mode-2 masking (R-PPU §5).
    #[id(17)]
    pub reported_mode: u8,
    /// Readable `STAT.2` coincidence flag (clears while unavailable on DMG; frozen when LCD off).
    #[id(18)]
    pub lyc_eq: bool,
    /// Coincidence level feeding the `STAT` OR-gate (holds across unavailable intervals).
    #[id(19)]
    pub lyc_irq_level: bool,
    /// Combined `STAT` OR-gate interrupt wire for rising-edge `IF.1` detection.
    #[id(20)]
    pub stat_wire: bool,
    /// Effective `STAT` mode source levels (`HBlank`, `VBlank`, `OAM`, line-144 OAM pulse).
    #[id(21)]
    pub stat_sources: u8,
    /// Internal PPU latches (suppression, startup line, pending IRQs, WY latch, VRAM alias).
    #[id(22)]
    pub flags: u8,
    /// Internal window row counter (`-1` before first window trigger on a frame, `0..=144`).
    #[id(23)]
    pub win_line: i16,
    /// Line dot where Mode 3 finished on the current visible line (`0` while pending).
    #[id(24)]
    pub mode3_end_dot: u16,
    /// Exact duration in dots of the most recently completed Mode 3 transfer.
    #[id(25)]
    pub last_mode3_len: u16,
    /// CGB/AGB seam fields ready for `#795` CGB1.
    #[id(26)]
    pub cgb: CgbSeam,
    /// 1-dot transient write latches for DMG live mid-mode-3 writes and STAT bug.
    #[id(27)]
    pub glitches: TransientGlitches,
    /// Mode-2 selected objects (up to 10) for the current visible scanline.
    #[id(28)]
    pub oam_line: OamLineBuffer,
    /// Active Mode-3 pixel FIFO and fetcher state.
    #[id(29)]
    pub mode3: Mode3State,
}

impl GbPpu {
    /// Cold power-on PPU state (LCD disabled, seeded `OBP0`/`OBP1`, blank span pending).
    #[must_use]
    pub const fn cold(model: PpuModel, obp0: u8, obp1: u8) -> Self {
        Self {
            model,
            lcdc: 0x00,
            stat_enable: 0x00,
            scy: 0x00,
            scx: 0x00,
            line: 0,
            dot: 0,
            lyc: 0x00,
            bgp: 0x00,
            obp0,
            obp1,
            wy: 0x00,
            wx: 0x00,
            next_dot_at: u64::MAX,
            exposed_ly: 0,
            comparator_ly: COMPARATOR_UNAVAILABLE,
            reported_mode: 0,
            lyc_eq: false,
            lyc_irq_level: false,
            stat_wire: false,
            stat_sources: 0,
            flags: FLAG_BLANK_SPAN_PENDING,
            win_line: -1,
            mode3_end_dot: 0,
            last_mode3_len: 0,
            cgb: CgbSeam::for_model(model),
            glitches: TransientGlitches::clear(),
            oam_line: OamLineBuffer::empty(),
            mode3: Mode3State::idle(),
        }
    }

    /// Deterministic post-boot handover PPU state (R-SYS §5).
    #[must_use]
    #[allow(clippy::too_many_arguments, reason = "handover snapshot fields")]
    pub const fn handover(
        model: PpuModel,
        lcdc: u8,
        stat_enable: u8,
        line: u8,
        dot: u16,
        lyc: u8,
        bgp: u8,
        obp: [u8; 2],
    ) -> Self {
        let lcd_on = (lcdc & LCDC_ENABLE) != 0;
        let exposed_ly = if !lcd_on || (line == 153 && dot >= 6) {
            0
        } else {
            line
        };
        let reported_mode = if !lcd_on {
            0
        } else if line >= 144 {
            1
        } else if dot < 84 {
            2
        } else if dot < 256 {
            3
        } else {
            0
        };
        let comparator_ly = if lcd_on {
            exposed_ly
        } else {
            COMPARATOR_UNAVAILABLE
        };
        let lyc_eq = lcd_on && comparator_ly == lyc;
        let stat_sources = if !lcd_on {
            0
        } else if reported_mode == 1 {
            STAT_SRC_VBLANK
        } else if reported_mode == 2 {
            STAT_SRC_OAM
        } else if reported_mode == 0 {
            STAT_SRC_HBLANK
        } else {
            0
        };
        Self {
            model,
            lcdc,
            stat_enable: stat_enable & STAT_ENABLE_MASK,
            scy: 0x00,
            scx: 0x00,
            line,
            dot,
            lyc,
            bgp,
            obp0: obp[0],
            obp1: obp[1],
            wy: 0x00,
            wx: 0x00,
            next_dot_at: if lcd_on { 0 } else { u64::MAX },
            exposed_ly,
            comparator_ly,
            reported_mode,
            lyc_eq,
            lyc_irq_level: lyc_eq,
            stat_wire: false,
            stat_sources,
            flags: 0,
            win_line: -1,
            mode3_end_dot: if lcd_on && line < 144 && dot >= 256 {
                255
            } else {
                0
            },
            last_mode3_len: 172,
            cgb: CgbSeam::for_model(model),
            glitches: TransientGlitches::clear(),
            oam_line: OamLineBuffer::empty(),
            mode3: Mode3State::idle(),
        }
    }

    #[must_use]
    pub const fn lcd_enabled(&self) -> bool {
        (self.lcdc & LCDC_ENABLE) != 0
    }

    #[must_use]
    pub const fn suppressed_first_frame(&self) -> bool {
        (self.flags & FLAG_SUPPRESSED_FIRST_FRAME) != 0
    }

    #[must_use]
    pub const fn first_line_after_enable(&self) -> bool {
        (self.flags & FLAG_FIRST_LINE_AFTER_ENABLE) != 0
    }

    #[must_use]
    pub const fn blank_span_pending(&self) -> bool {
        (self.flags & FLAG_BLANK_SPAN_PENDING) != 0
    }

    pub const fn mark_blank_span_pending(&mut self) {
        self.flags |= FLAG_BLANK_SPAN_PENDING;
    }

    pub fn emit_pending_blank_span(&mut self, at: u64, output: &mut impl FrameSink) {
        if self.blank_span_pending() {
            self.flags &= !FLAG_BLANK_SPAN_PENDING;
            output.span(
                Span {
                    raster: 0,
                    start: at,
                    period: 4,
                },
                &[GB_PIXEL_BLANK],
            );
        }
    }

    /// Total dots on the current physical scanline (448 on first startup line, 456 otherwise).
    #[must_use]
    pub const fn line_dots(&self) -> u16 {
        if self.line == 0 && self.first_line_after_enable() {
            448
        } else {
            456
        }
    }

    /// Active physical `(line, dot)` executing at tick `at`.
    ///
    /// `step_dot` executes the scheduled dot and immediately advances `(line, dot)` and
    /// `next_dot_at` to the next dot. Queries issued later on that same tick pass `at` so
    /// they inspect the active dot rather than `dot + 1`.
    #[must_use]
    pub const fn active_pos_at(&self, at: u64) -> (u8, u16) {
        if !self.lcd_enabled() || self.next_dot_at <= at {
            return (self.line, self.dot);
        }
        if self.dot > 0 {
            (self.line, self.dot - 1)
        } else if self.line == 0 {
            if self.first_line_after_enable() {
                (0, 0)
            } else {
                (153, 455)
            }
        } else {
            (self.line - 1, 455)
        }
    }

    /// Current physical PPU mode (`0` HBlank/off, `1` `VBlank`, `2` OAM search, `3` Draw).
    #[must_use]
    pub const fn physical_mode(&self) -> u8 {
        self.physical_mode_for(self.line, self.dot)
    }

    /// Physical PPU mode active at tick `at`.
    #[must_use]
    pub const fn physical_mode_at(&self, at: u64) -> u8 {
        let (line, dot) = self.active_pos_at(at);
        self.physical_mode_for(line, dot)
    }

    const fn physical_mode_for(&self, line: u8, dot: u16) -> u8 {
        if !self.lcd_enabled() {
            return 0;
        }
        if line >= 144 {
            return 1;
        }
        if self.mode3.active {
            return 3;
        }
        if line == 0 && self.first_line_after_enable() {
            if dot >= 78 && self.mode3_end_dot == 0 {
                3
            } else {
                0
            }
        } else if dot >= 4 && dot < 84 {
            2
        } else if dot >= 84 && self.mode3_end_dot == 0 {
            3
        } else {
            0
        }
    }

    /// CPU-visible `LY` (`$FF44`), including `+2`/`+3` and line-153 wrap delays (R-PPU §5).
    #[must_use]
    pub const fn read_ly(&self) -> u8 {
        if self.lcd_enabled() {
            self.exposed_ly
        } else {
            0
        }
    }

    /// CPU-visible `STAT` (`$FF41`). Reports mode 0 instead of mode 2 during OAM DMA (R-PPU §5).
    #[must_use]
    pub const fn read_stat(&self, oam_dma_active: bool) -> u8 {
        let mut mode = if self.lcd_enabled() {
            self.reported_mode & 0x03
        } else {
            0
        };
        if oam_dma_active && mode == 2 {
            mode = 0;
        }
        let lyc_bit = if self.lyc_eq { 0x04 } else { 0x00 };
        0x80 | (self.stat_enable & STAT_ENABLE_MASK) | lyc_bit | mode
    }

    /// Whether CPU VRAM reads are permitted by the PPU access gate (R-PPU §§6, 8).
    #[must_use]
    pub const fn vram_read_open(&self) -> bool {
        self.vram_read_open_for(self.line, self.dot)
    }

    /// Whether CPU VRAM reads are permitted at tick `at`.
    #[must_use]
    pub const fn vram_read_open_at(&self, at: u64) -> bool {
        let (line, dot) = self.active_pos_at(at);
        self.vram_read_open_for(line, dot)
    }

    const fn vram_read_open_for(&self, line: u8, dot: u16) -> bool {
        if !self.lcd_enabled() || line >= 144 {
            return true;
        }
        let release = if self.cgb.double_speed { 1 } else { 0 };
        if line == 0 && self.first_line_after_enable() {
            let close_at = if self.model.is_dmg_family() || self.cgb.double_speed {
                78
            } else {
                83
            };
            return dot < close_at
                || (self.mode3_end_dot != 0 && dot >= self.mode3_end_dot + release);
        }
        if self.model.is_dmg_family() && dot >= 80 && dot < 84 {
            return false;
        }
        dot < 84 || (self.mode3_end_dot != 0 && dot >= self.mode3_end_dot + release)
    }

    /// Whether CPU VRAM writes are permitted by the PPU access gate (R-PPU §§6, 8).
    #[must_use]
    pub const fn vram_write_open(&self) -> bool {
        self.vram_write_open_for(self.line, self.dot)
    }

    /// Whether CPU VRAM writes are permitted at tick `at`.
    #[must_use]
    pub const fn vram_write_open_at(&self, at: u64) -> bool {
        let (line, dot) = self.active_pos_at(at);
        self.vram_write_open_for(line, dot)
    }

    const fn vram_write_open_for(&self, line: u8, dot: u16) -> bool {
        if !self.lcd_enabled() || line >= 144 {
            return true;
        }
        let release = if self.cgb.double_speed { 1 } else { 0 };
        if line == 0 && self.first_line_after_enable() {
            let close_at = if self.model.is_dmg_family() || self.cgb.double_speed {
                78
            } else {
                83
            };
            return dot < close_at
                || (self.mode3_end_dot != 0 && dot >= self.mode3_end_dot + release);
        }
        dot < 84 || (self.mode3_end_dot != 0 && dot >= self.mode3_end_dot + release)
    }

    /// Whether CPU OAM reads are permitted by the PPU access gate (R-PPU §§6, 8).
    #[must_use]
    pub const fn oam_read_open(&self) -> bool {
        self.oam_read_open_for(self.line, self.dot)
    }

    /// Whether CPU OAM reads are permitted at tick `at`.
    #[must_use]
    pub const fn oam_read_open_at(&self, at: u64) -> bool {
        let (line, dot) = self.active_pos_at(at);
        self.oam_read_open_for(line, dot)
    }

    const fn oam_read_open_for(&self, line: u8, dot: u16) -> bool {
        if !self.lcd_enabled() || line >= 144 {
            return true;
        }
        let release = if self.cgb.double_speed || self.model.is_late_color() {
            1
        } else {
            0
        };
        if line == 0 && self.first_line_after_enable() {
            return dot < 78 || (self.mode3_end_dot != 0 && dot >= self.mode3_end_dot + release);
        }
        let close_at =
            if self.model.is_color_family() && !self.model.is_late_color() && self.cgb.double_speed
            {
                4
            } else {
                3
            };
        dot < close_at || (self.mode3_end_dot != 0 && dot >= self.mode3_end_dot + release)
    }

    /// Whether CPU OAM writes are permitted by the PPU access gate (R-PPU §§6, 8).
    #[must_use]
    pub const fn oam_write_open(&self) -> bool {
        self.oam_write_open_for(self.line, self.dot)
    }

    /// Whether CPU OAM writes are permitted at tick `at`.
    #[must_use]
    pub const fn oam_write_open_at(&self, at: u64) -> bool {
        let (line, dot) = self.active_pos_at(at);
        self.oam_write_open_for(line, dot)
    }

    const fn oam_write_open_for(&self, line: u8, dot: u16) -> bool {
        if !self.lcd_enabled() || line >= 144 {
            return true;
        }
        let release = if self.cgb.double_speed { 1 } else { 0 };
        if line == 0 && self.first_line_after_enable() {
            return dot < 76 || (self.mode3_end_dot != 0 && dot >= self.mode3_end_dot + release);
        }
        if self.model.is_dmg_family() && dot >= 80 && dot < 84 {
            return true;
        }
        let close_at = if self.model.is_dmg_family() {
            4
        } else if self.cgb.double_speed {
            2
        } else {
            0
        };
        dot < close_at || (self.mode3_end_dot != 0 && dot >= self.mode3_end_dot + release)
    }

    /// Whether CPU colour palette data (`$FF69`/`$FF6B`) access is permitted by the PPU gate (R-PPU §§6, 8).
    #[must_use]
    pub const fn cram_open(&self) -> bool {
        self.cram_open_for(self.line, self.dot)
    }

    /// Whether CPU colour palette data (`$FF69`/`$FF6B`) access is permitted at tick `at`.
    #[must_use]
    pub const fn cram_open_at(&self, at: u64) -> bool {
        let (line, dot) = self.active_pos_at(at);
        self.cram_open_for(line, dot)
    }

    const fn cram_open_for(&self, line: u8, dot: u16) -> bool {
        if !self.lcd_enabled() || line >= 144 {
            return true;
        }
        if self.mode3_end_dot != 0 {
            let open_delay = if self.cgb.double_speed { 3 } else { 5 };
            return dot >= self.mode3_end_dot + open_delay;
        }
        if line == 0 && self.first_line_after_enable() {
            dot < 80
        } else {
            dot < 87
        }
    }

    /// True on the exact visible-line dot (`mode3_end + 3`) that grants an armed HDMA block (R-PPU §9).
    #[must_use]
    pub const fn at_hdma_hblank_edge(&self) -> bool {
        self.lcd_enabled()
            && self.line < 144
            && self.mode3_end_dot != 0
            && self.dot == self.mode3_end_dot + 3
    }

    /// True while the PPU is in an eligible visible `HBlank` window for an immediate `FF55` HDMA block (R-PPU §9).
    #[must_use]
    pub const fn in_hdma_hblank(&self) -> bool {
        self.lcd_enabled()
            && self.line < 144
            && self.reported_mode == 0
            && !(self.dot == 3 && self.mode3_end_dot == 0)
            && !(self.line == 0 && self.first_line_after_enable() && self.mode3_end_dot == 0)
    }

    /// Write `$FF4C` (`KEY0`): selects CGB native vs DMG compatibility mode while boot overlay is active (R-PPU §7).
    pub const fn write_key0(&mut self, value: u8) {
        if self.model.is_color_family() && !self.cgb.boot_locked {
            self.cgb.key0 = value;
            self.cgb.cgb_native = (value & 0x0c) == 0;
        }
    }

    /// Lock boot-only CGB registers (`KEY0`, compat `CRAM`, `OPRI` effect) when `$FF50` bit 0 is written (R-PPU §7).
    pub const fn lock_boot(&mut self) {
        if self.model.is_color_family() {
            self.cgb.boot_locked = true;
        }
    }

    /// Read `$FF4F` (`VBK`): `$FE | bank` on colour silicon (including compatibility), `$FF` on DMG (R-PPU §7).
    #[must_use]
    pub const fn read_vbk(&self) -> u8 {
        if self.model.is_color_family() {
            0xfe | (self.cgb.vbk & 1)
        } else {
            0xff
        }
    }

    /// Write `$FF4F` (`VBK`): gated by native CGB software mode (R-PPU §7).
    pub const fn write_vbk(&mut self, value: u8) {
        if self.model.is_color_family() && self.cgb.cgb_native {
            self.cgb.vbk = value & 1;
        }
    }

    /// Read `$FF6C` (`OPRI`): `$FE | latch` on colour silicon, `$FF` on DMG (R-PPU §7).
    #[must_use]
    pub const fn read_opri(&self) -> u8 {
        if !self.model.is_color_family() || self.cgb.opri_reg {
            0xff
        } else {
            0xfe
        }
    }

    /// Write `$FF6C` (`OPRI`): boot or `KEY0.3` updates both latch and effective order;
    /// post-boot native updates latch only; post-boot compat discards writes (R-PPU §7).
    pub const fn write_opri(&mut self, value: u8) {
        if !self.model.is_color_family() {
            return;
        }
        let coord = (value & 1) != 0;
        let key0_bit3 = (self.cgb.key0 & 0x08) != 0;
        if !self.cgb.boot_locked || key0_bit3 {
            self.cgb.opri_reg = coord;
            self.cgb.opri_coord = coord;
        } else if self.cgb.cgb_native {
            self.cgb.opri_reg = coord;
        }
    }

    /// Read `$FF68` (`BCPS`/`BGPI`): bit 6 forced high on colour silicon, `$FF` on DMG (R-PPU §7).
    #[must_use]
    pub const fn read_bcps(&self) -> u8 {
        if self.model.is_color_family() {
            0x40 | (self.cgb.bcps & 0xbf)
        } else {
            0xff
        }
    }

    /// Write `$FF68` (`BCPS`/`BGPI`).
    pub const fn write_bcps(&mut self, value: u8) {
        if self.model.is_color_family() {
            self.cgb.bcps = value & 0xbf;
        }
    }

    /// Read `$FF6A` (`OCPS`/`OBPI`): bit 6 forced high on colour silicon, `$FF` on DMG (R-PPU §7).
    #[must_use]
    pub const fn read_ocps(&self) -> u8 {
        if self.model.is_color_family() {
            0x40 | (self.cgb.ocps & 0xbf)
        } else {
            0xff
        }
    }

    /// Write `$FF6A` (`OCPS`/`OBPI`).
    pub const fn write_ocps(&mut self, value: u8) {
        if self.model.is_color_family() {
            self.cgb.ocps = value & 0xbf;
        }
    }

    /// Whether CGB palette ports are mapped in the current hardware and boot mode.
    #[must_use]
    pub const fn cram_visible(&self) -> bool {
        self.model.is_color_family() && (self.cgb.cgb_native || !self.cgb.boot_locked)
    }

    /// Read `$FF69` (`BCPD`/`BGPD`), gated by visibility and Mode 3 CRAM lock (R-PPU §§7–8).
    #[must_use]
    pub const fn read_bcpd(&self) -> u8 {
        self.read_bcpd_for(self.line, self.dot)
    }

    /// Read `$FF69` (`BCPD`/`BGPD`) using the CRAM gate active at tick `at`.
    #[must_use]
    pub const fn read_bcpd_at(&self, at: u64) -> u8 {
        let (line, dot) = self.active_pos_at(at);
        self.read_bcpd_for(line, dot)
    }

    #[allow(clippy::cast_lossless, reason = "const fn integer widening")]
    const fn read_bcpd_for(&self, line: u8, dot: u16) -> u8 {
        if !self.cram_visible() || !self.cram_open_for(line, dot) {
            return 0xff;
        }
        self.cgb.bg_cram[(self.cgb.bcps & 0x3f) as usize]
    }

    /// Write `$FF69` (`BCPD`/`BGPD`). Always auto-increments when visible and bit 7 is set,
    /// even when Mode 3 blocks the CRAM byte write (R-PPU §7).
    pub const fn write_bcpd(&mut self, value: u8) {
        self.write_bcpd_for(self.line, self.dot, value);
    }

    /// Write `$FF69` (`BCPD`/`BGPD`) using the CRAM gate active at tick `at`.
    pub const fn write_bcpd_at(&mut self, value: u8, at: u64) {
        let (line, dot) = self.active_pos_at(at);
        self.write_bcpd_for(line, dot, value);
    }

    #[allow(clippy::cast_lossless, reason = "const fn integer widening")]
    const fn write_bcpd_for(&mut self, line: u8, dot: u16, value: u8) {
        if !self.cram_visible() {
            return;
        }
        let idx = (self.cgb.bcps & 0x3f) as usize;
        if self.cram_open_for(line, dot) {
            self.cgb.bg_cram[idx] = value;
        }
        if (self.cgb.bcps & 0x80) != 0 {
            self.cgb.bcps = 0x80 | ((self.cgb.bcps + 1) & 0x3f);
        }
    }

    /// Read `$FF6B` (`OCPD`/`OBPD`), gated by visibility and Mode 3 CRAM lock (R-PPU §§7–8).
    #[must_use]
    pub const fn read_ocpd(&self) -> u8 {
        self.read_ocpd_for(self.line, self.dot)
    }

    /// Read `$FF6B` (`OCPD`/`OBPD`) using the CRAM gate active at tick `at`.
    #[must_use]
    pub const fn read_ocpd_at(&self, at: u64) -> u8 {
        let (line, dot) = self.active_pos_at(at);
        self.read_ocpd_for(line, dot)
    }

    #[allow(clippy::cast_lossless, reason = "const fn integer widening")]
    const fn read_ocpd_for(&self, line: u8, dot: u16) -> u8 {
        if !self.cram_visible() || !self.cram_open_for(line, dot) {
            return 0xff;
        }
        self.cgb.obj_cram[(self.cgb.ocps & 0x3f) as usize]
    }

    /// Write `$FF6B` (`OCPD`/`OBPD`). Always auto-increments when visible and bit 7 is set,
    /// even when Mode 3 blocks the CRAM byte write (R-PPU §7).
    pub const fn write_ocpd(&mut self, value: u8) {
        self.write_ocpd_for(self.line, self.dot, value);
    }

    /// Write `$FF6B` (`OCPD`/`OBPD`) using the CRAM gate active at tick `at`.
    pub const fn write_ocpd_at(&mut self, value: u8, at: u64) {
        let (line, dot) = self.active_pos_at(at);
        self.write_ocpd_for(line, dot, value);
    }

    #[allow(clippy::cast_lossless, reason = "const fn integer widening")]
    const fn write_ocpd_for(&mut self, line: u8, dot: u16, value: u8) {
        if !self.cram_visible() {
            return;
        }
        let idx = (self.cgb.ocps & 0x3f) as usize;
        if self.cram_open_for(line, dot) {
            self.cgb.obj_cram[idx] = value;
        }
        if (self.cgb.ocps & 0x80) != 0 {
            self.cgb.ocps = 0x80 | ((self.cgb.ocps + 1) & 0x3f);
        }
    }

    /// Apply the DMG first-released-VRAM-dot bit-12 read alias when active (R-PPU §8).
    #[must_use]
    pub const fn alias_cpu_vram_read(&self, addr: u16) -> u16 {
        if (self.flags & FLAG_VRAM_RELEASE_ALIAS) != 0
            && self.model.is_dmg_family()
            && (self.mode3.last_pattern_addr & 0x1000) == 0
        {
            addr & !0x1000
        } else {
            addr
        }
    }

    /// Current DMG mode-2 OAM scan row (`0..20`), or `None` outside mode 2 (R-PPU §8).
    #[must_use]
    pub const fn oam_scan_row(&self) -> Option<u8> {
        self.oam_scan_row_for(self.line, self.dot)
    }

    /// DMG mode-2 OAM scan row active at tick `at`.
    #[must_use]
    pub const fn oam_scan_row_at(&self, at: u64) -> Option<u8> {
        let (line, dot) = self.active_pos_at(at);
        self.oam_scan_row_for(line, dot)
    }

    #[allow(
        clippy::cast_possible_truncation,
        reason = "dot in 5..=80 implies 1 + (dot - 5) / 4 < 20"
    )]
    const fn oam_scan_row_for(&self, line: u8, dot: u16) -> Option<u8> {
        if self.lcd_enabled() && line < 144 && !(line == 0 && self.first_line_after_enable()) {
            if dot == 4 {
                Some(0)
            } else if dot >= 5 && dot <= 80 {
                Some((1 + (dot - 5) / 4) as u8)
            } else if dot >= 81 && dot <= 83 {
                Some(19)
            } else {
                None
            }
        } else {
            None
        }
    }

    /// Classify the current OAM scan position into edge vs interior corruption phase (R-PPU §8).
    #[must_use]
    pub const fn oam_scan_edge(&self) -> OamScanEdge {
        self.oam_scan_edge_for(self.line, self.dot)
    }

    /// Classify the OAM scan position active at tick `at`.
    #[must_use]
    pub const fn oam_scan_edge_at(&self, at: u64) -> OamScanEdge {
        let (line, dot) = self.active_pos_at(at);
        self.oam_scan_edge_for(line, dot)
    }

    #[allow(
        clippy::cast_possible_truncation,
        reason = "dot in 5..=80 implies 1 + (dot - 5) / 4 < 20"
    )]
    const fn oam_scan_edge_for(&self, line: u8, dot: u16) -> OamScanEdge {
        if !self.lcd_enabled() || line >= 144 || (line == 0 && self.first_line_after_enable()) {
            return OamScanEdge::None;
        }
        if dot == 4 {
            OamScanEdge::Initial
        } else if dot >= 5 && dot <= 80 {
            OamScanEdge::Interior((1 + (dot - 5) / 4) as u8)
        } else if dot >= 81 && dot <= 83 {
            OamScanEdge::Terminal
        } else {
            OamScanEdge::None
        }
    }

    /// True strictly before executing dot 0 of physical line 144 at `at` (ADR-0025 §4).
    #[must_use]
    pub const fn is_real_vblank_cut(&self, at: u64) -> bool {
        self.lcd_enabled() && self.line == 144 && self.dot == 0 && self.next_dot_at == at
    }

    /// Predict the next physical `(line 144, dot 0)` tick strictly greater than `frame_start`,
    /// assuming no future `LCDC` writes (pure query for `next_frame_cut`).
    #[must_use]
    pub fn predict_real_vblank_tick(&self, frame_start: u64) -> Option<u64> {
        if !self.lcd_enabled() || self.next_dot_at == u64::MAX {
            return None;
        }
        let dots_to_144: u64 =
            if self.line == 144 && self.dot == 0 && self.next_dot_at > frame_start {
                0
            } else if self.line < 144 {
                let cur_rem = u64::from(self.line_dots() - self.dot);
                let full_lines = u64::from(143 - self.line);
                cur_rem + full_lines * 456
            } else {
                let cur_rem = u64::from(456 - self.dot);
                let vblank_rem = u64::from(153 - self.line);
                cur_rem + (vblank_rem + 144) * 456
            };
        Some(
            self.next_dot_at
                .saturating_add(dots_to_144.saturating_mul(GbTimebase::DOT)),
        )
    }

    /// Exact duration in dots of the most recently completed Mode-3 transfer.
    #[must_use]
    pub const fn last_mode3_length(&self) -> u16 {
        self.last_mode3_len
    }

    /// Current internal window line counter (`-1` before first window trigger on a frame).
    #[must_use]
    pub const fn window_line(&self) -> i16 {
        self.win_line
    }

    /// Whether a `VBlank` IRQ, STAT re-evaluation, or DMG STAT-write bug is pending.
    #[inline]
    #[must_use]
    pub const fn has_pending_irq(&self) -> bool {
        (self.flags & (FLAG_PENDING_VBLANK_IRQ | FLAG_PENDING_STAT_EVAL)) != 0
            || self.glitches.dmg_stat_bug_ticks > 0
    }

    /// Advance `count` consecutive PPU dots starting at `self.next_dot_at`, skipping idle
    /// VBlank/HBlank spans, interior Mode-2 OAM scan overhead, and clean BG-only visible
    /// scanlines when safe.
    ///
    /// Preconditions: `self.lcd_enabled()`, no active OAM/VRAM DMA contention, and `count`
    /// does not cross the `(144, 0)` `VBlank` frame cut (starting at `(144, 0)` is allowed).
    /// Returns accumulated `(vblank_irq, stat_irq)` edges flushed per transition.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::too_many_lines,
        reason = "skip is bounded by remaining dots; single state-machine loop avoids extra frame jumps"
    )]
    pub fn step_many_dots(
        &mut self,
        count: u32,
        bus: &impl PpuBus,
        output: &mut impl FrameSink,
    ) -> (bool, bool) {
        if count == 0 || !self.lcd_enabled() {
            return (false, false);
        }
        let mut rem = count;
        let mut vb = false;
        let mut st = false;
        while rem > 0 {
            if self.glitches.is_clear() {
                if self.line >= 144 {
                    let idle_start = if self.line == 153 { 13 } else { 7 };
                    if self.dot >= idle_start {
                        let skip = rem.min(u32::from(456 - self.dot));
                        self.flags &= !FLAG_VRAM_RELEASE_ALIAS;
                        self.dot += skip as u16;
                        self.next_dot_at = self
                            .next_dot_at
                            .saturating_add(u64::from(skip) * GbTimebase::DOT);
                        if self.dot >= 456 {
                            self.dot = 0;
                            self.line = if self.line >= 153 { 0 } else { self.line + 1 };
                        }
                        rem -= skip;
                        continue;
                    }
                } else if self.mode3_end_dot != 0 && self.dot >= self.mode3_end_dot + 2 {
                    let line_len = self.line_dots();
                    let skip = rem.min(u32::from(line_len - self.dot));
                    self.flags &= !FLAG_VRAM_RELEASE_ALIAS;
                    self.dot += skip as u16;
                    self.next_dot_at = self
                        .next_dot_at
                        .saturating_add(u64::from(skip) * GbTimebase::DOT);
                    if self.dot >= line_len {
                        self.dot = 0;
                        if self.line == 0 {
                            self.flags &= !FLAG_FIRST_LINE_AFTER_ENABLE;
                        }
                        self.line += 1;
                    }
                    rem -= skip;
                    continue;
                } else if !(self.cgb.double_speed
                    || (self.line == 0 && self.first_line_after_enable()))
                    && self.dot == 0
                    && rem >= 456
                    && (self.flags & FLAG_WY_COMPARE_PENDING) == 0
                    && !self.mode3.wx166_armed_next_line
                {
                    // Dot 0 transitions.
                    self.flags &= !FLAG_VRAM_RELEASE_ALIAS;
                    self.mode3_end_dot = 0;
                    if self.line == 0 {
                        self.flags &= !FLAG_WY_TRIGGERED;
                        self.win_line = -1;
                    }
                    // Dot 2 transitions.
                    self.exposed_ly = self.line;
                    self.set_comparator_unavailable();
                    if self.line == 0 {
                        self.stat_sources &= !STAT_SRC_VBLANK;
                    } else {
                        self.stat_sources = (self.stat_sources & !STAT_SRC_HBLANK) | STAT_SRC_OAM;
                    }
                    self.flags |= FLAG_PENDING_STAT_EVAL;
                    let (v, s) = self.flush_irqs();
                    vb |= v;
                    st |= s;
                    // Dot 4 transitions.
                    self.reported_mode = 2;
                    self.stat_sources = STAT_SRC_OAM;
                    self.set_comparator_line(self.line);
                    if (self.lcdc & LCDC_WIN_ENABLE) != 0 && self.line == self.wy {
                        self.flags |= FLAG_WY_TRIGGERED;
                    }
                    self.oam_line.clear();
                    self.flags |= FLAG_PENDING_STAT_EVAL;
                    let (v, s) = self.flush_irqs();
                    vb |= v;
                    st |= s;
                    // Full 40-entry OAM scan.
                    let height: u16 = if (self.lcdc & LCDC_OBJ_TALL) != 0 {
                        16
                    } else {
                        8
                    };
                    let sy = u16::from(self.line) + 16;
                    for idx in 0u8..40 {
                        let y = bus.read_oam(idx * 4);
                        let oy = u16::from(y);
                        if sy >= oy && sy < oy + height {
                            let x = bus.read_oam(idx * 4 + 1);
                            self.oam_line.insert_sorted(y, x, idx);
                        }
                    }
                    let window_on_line = (self.flags & FLAG_WY_TRIGGERED) != 0
                        && (self.lcdc & LCDC_WIN_ENABLE) != 0
                        && self.wx <= 166;
                    if self.oam_line.count != 0 || window_on_line {
                        self.dot = 84;
                        self.next_dot_at = self.next_dot_at.saturating_add(84 * GbTimebase::DOT);
                        rem -= 84;
                        continue;
                    }
                    self.render_clean_bg_scanline(bus, output, &mut vb, &mut st);
                    rem -= 456;
                    continue;
                } else if !(self.line == 0 && self.first_line_after_enable())
                    && self.dot >= 5
                    && self.dot < 84
                {
                    let skip = rem.min(u32::from(84 - self.dot));
                    self.flags &= !FLAG_VRAM_RELEASE_ALIAS;
                    for _ in 0..skip {
                        self.step_oam_scan_dot(bus);
                        self.dot += 1;
                    }
                    self.next_dot_at = self
                        .next_dot_at
                        .saturating_add(u64::from(skip) * GbTimebase::DOT);
                    rem -= skip;
                    continue;
                }
            }
            self.step_dot(self.next_dot_at, bus, output);
            if self.has_pending_irq() {
                let (v, s) = self.flush_irqs();
                vb |= v;
                st |= s;
            }
            rem -= 1;
        }
        (vb, st)
    }

    #[allow(
        clippy::cast_possible_truncation,
        clippy::too_many_lines,
        reason = "fine is in 0..8 and clean BG renderer handles DMG, CGB native, and compat in one pass"
    )]
    fn render_clean_bg_scanline(
        &mut self,
        bus: &impl PpuBus,
        output: &mut impl FrameSink,
        vb: &mut bool,
        st: &mut bool,
    ) {
        // Dot 84 transition into Mode 3.
        self.reported_mode = 3;
        self.stat_sources &= !STAT_SRC_OAM;
        self.flags |= FLAG_PENDING_STAT_EVAL;
        let (v, s) = self.flush_irqs();
        *vb |= v;
        *st |= s;

        let fine = self.scx & 7;
        let map_base: u16 = if (self.lcdc & LCDC_BG_MAP) != 0 {
            0x9c00
        } else {
            0x9800
        };
        let bg_y = self.line.wrapping_add(self.scy);
        let map_row = map_base + u16::from(bg_y >> 3) * 32;
        let unsigned = (self.lcdc & LCDC_TILE_UNSIGNED) != 0;
        let base_col = u16::from(self.scx >> 3);
        let is_dmg = self.model.is_dmg_family();
        let cgb_native = self.model.is_color_family() && self.cgb.cgb_native;
        let bg_enabled = (self.lcdc & LCDC_BG_ENABLE) != 0;

        let fetch_tile = |k: u16| -> (u16, u8, u8, u16, u8, u16, u8) {
            let map_addr = map_row + ((base_col + k) & 31);
            let tile = bus.read_vram(0, map_addr);
            let attr = if cgb_native {
                bus.read_vram(1, map_addr)
            } else {
                0
            };
            let mut row = bg_y & 7;
            if cgb_native && (attr & 0x40) != 0 {
                row = 7 - row;
            }
            let base: u16 = if unsigned {
                0x8000 + u16::from(tile) * 16
            } else {
                let signed = i16::from(i8::from_ne_bytes([tile]));
                u16::try_from(0x9000_i32 + i32::from(signed) * 16).unwrap_or(0x8800)
            };
            let lo_addr = base + u16::from(row) * 2;
            let hi_addr = lo_addr + 1;
            let vbank = if cgb_native { (attr >> 3) & 1 } else { 0 };
            let lo = bus.read_vram(vbank, lo_addr);
            let hi = bus.read_vram(vbank, hi_addr);
            (map_addr, tile, attr, lo_addr, lo, hi_addr, hi)
        };

        let mut px_buf = [top_bus::av::PixelCode(0); 160];
        let mut tile19 = (0u16, 0u8, 0u8, 0u16, 0u8, 0u16, 0u8);
        let mut tile20 = (0u16, 0u8, 0u8, 0u16, 0u8, 0u16, 0u8);
        let tile_count = if fine == 0 { 20u16 } else { 21u16 };

        if self.suppressed_first_frame() {
            px_buf.fill(GB_PIXEL_BLANK);
            if fine == 0 {
                tile19 = fetch_tile(19);
            }
            tile20 = fetch_tile(20);
        } else if is_dmg && !bg_enabled {
            px_buf.fill(dmg_shade_pixel(self.bgp & 0x03));
            if fine == 0 {
                tile19 = fetch_tile(19);
            }
            tile20 = fetch_tile(20);
        } else if is_dmg {
            let shades = [
                dmg_shade_pixel(self.bgp & 0x03),
                dmg_shade_pixel((self.bgp >> 2) & 0x03),
                dmg_shade_pixel((self.bgp >> 4) & 0x03),
                dmg_shade_pixel((self.bgp >> 6) & 0x03),
            ];
            let mut out_x = 0usize;
            for k in 0..tile_count {
                let entry = fetch_tile(k);
                if k == 19 {
                    tile19 = entry;
                } else if k == 20 {
                    tile20 = entry;
                }
                let lo = entry.4;
                let hi = entry.6;
                let start_i = if k == 0 { usize::from(fine) } else { 0 };
                let end_i = 8usize.min(start_i + (160 - out_x));
                for i in start_i..end_i {
                    let bit = 7 - i;
                    let color = (((hi >> bit) & 1) << 1) | ((lo >> bit) & 1);
                    px_buf[out_x] = shades[usize::from(color)];
                    out_x += 1;
                }
            }
            if fine == 0 {
                tile20 = fetch_tile(20);
            }
        } else if cgb_native {
            let mut out_x = 0usize;
            for k in 0..tile_count {
                let entry = fetch_tile(k);
                if k == 19 {
                    tile19 = entry;
                } else if k == 20 {
                    tile20 = entry;
                }
                let attr = entry.2;
                let lo = entry.4;
                let hi = entry.6;
                let pal = attr & 0x07;
                let x_flip = (attr & 0x20) != 0;
                let pal_codes = [
                    cgb_rgb555_pixel(self.cgb.bg_color(pal, 0)),
                    cgb_rgb555_pixel(self.cgb.bg_color(pal, 1)),
                    cgb_rgb555_pixel(self.cgb.bg_color(pal, 2)),
                    cgb_rgb555_pixel(self.cgb.bg_color(pal, 3)),
                ];
                let start_i = if k == 0 { usize::from(fine) } else { 0 };
                let end_i = 8usize.min(start_i + (160 - out_x));
                for i in start_i..end_i {
                    let bit = if x_flip { i } else { 7 - i };
                    let color = (((hi >> bit) & 1) << 1) | ((lo >> bit) & 1);
                    px_buf[out_x] = pal_codes[usize::from(color)];
                    out_x += 1;
                }
            }
            if fine == 0 {
                tile20 = fetch_tile(20);
            }
        } else {
            // CGB DMG-compatibility mode.
            let shades = if bg_enabled {
                [
                    cgb_rgb555_pixel(self.cgb.bg_color(0, self.bgp & 0x03)),
                    cgb_rgb555_pixel(self.cgb.bg_color(0, (self.bgp >> 2) & 0x03)),
                    cgb_rgb555_pixel(self.cgb.bg_color(0, (self.bgp >> 4) & 0x03)),
                    cgb_rgb555_pixel(self.cgb.bg_color(0, (self.bgp >> 6) & 0x03)),
                ]
            } else {
                [cgb_rgb555_pixel(self.cgb.bg_color(0, self.bgp & 0x03)); 4]
            };
            let mut out_x = 0usize;
            for k in 0..tile_count {
                let entry = fetch_tile(k);
                if k == 19 {
                    tile19 = entry;
                } else if k == 20 {
                    tile20 = entry;
                }
                let lo = entry.4;
                let hi = entry.6;
                let start_i = if k == 0 { usize::from(fine) } else { 0 };
                let end_i = 8usize.min(start_i + (160 - out_x));
                for i in start_i..end_i {
                    let bit = 7 - i;
                    let color = (((hi >> bit) & 1) << 1) | ((lo >> bit) & 1);
                    px_buf[out_x] = shades[usize::from(color)];
                    out_x += 1;
                }
            }
            if fine == 0 {
                tile20 = fetch_tile(20);
            }
        }

        let span_start = self
            .next_dot_at
            .saturating_add(u64::from(97 + u16::from(fine)) * GbTimebase::DOT);
        output.span(
            Span {
                raster: u16::from(self.line),
                start: span_start,
                period: 4,
            },
            &px_buf,
        );

        // Reconstruct exact end-of-line Mode-3 state so snapshots match per-dot stepping.
        self.mode3.active = false;
        self.mode3.lead_in = 0;
        self.mode3.cursor = 160;
        self.mode3.panel_x = 160;
        self.mode3.obj_fifo.clear();
        self.mode3.obj_phase = ObjServicePhase::Idle;
        self.mode3.obj_slot = 0;
        self.mode3.fetch_is_window = false;
        self.mode3.window_active = false;
        self.mode3.win_tile_x = 0;
        self.mode3.wx0_stall_pending = false;
        self.mode3.wx166_armed_next_line = false;
        self.mode3.late_match_repeat = false;
        self.mode3.last_emitted_pixel = px_buf[159].0;
        self.mode3.fetch_scy = self.scy;

        if fine == 0 {
            let x_flip19 = cgb_native && (tile19.2 & 0x20) != 0;
            self.mode3.bg_fifo.clear();
            self.mode3
                .bg_fifo
                .push_tile_row(tile19.4, tile19.6, tile19.2, x_flip19);
            self.mode3.bg_fifo.head = 8;
            self.mode3.bg_fifo.len = 0;
            self.mode3.fetch_map_addr = tile20.0;
            self.mode3.fetch_tile = tile20.1;
            self.mode3.fetch_attr = tile20.2;
            self.mode3.fetch_lo = tile20.4;
            self.mode3.fetch_hi = tile20.6;
            self.mode3.last_pattern_addr = tile20.5;
            self.mode3.bg_phase = BgFetchPhase::Push;
        } else {
            let x_flip20 = cgb_native && (tile20.2 & 0x20) != 0;
            self.mode3.bg_fifo.clear();
            self.mode3
                .bg_fifo
                .push_tile_row(tile20.4, tile20.6, tile20.2, x_flip20);
            self.mode3.bg_fifo.head = fine;
            self.mode3.bg_fifo.len = 8 - fine;
            self.mode3.fetch_map_addr = tile20.0;
            self.mode3.fetch_tile = tile20.1;
            self.mode3.fetch_attr = tile20.2;
            self.mode3.fetch_lo = tile20.4;
            self.mode3.fetch_hi = tile20.6;
            self.mode3.last_pattern_addr = tile20.5;
            if fine == 1 {
                self.mode3.bg_phase = BgFetchPhase::TileAddr;
            } else {
                let tile21 = fetch_tile(21);
                self.mode3.fetch_map_addr = tile21.0;
                match fine {
                    2 => self.mode3.bg_phase = BgFetchPhase::TileData,
                    3 => {
                        self.mode3.fetch_tile = tile21.1;
                        self.mode3.fetch_attr = tile21.2;
                        self.mode3.bg_phase = BgFetchPhase::LowAddr;
                    }
                    4 => {
                        self.mode3.fetch_tile = tile21.1;
                        self.mode3.fetch_attr = tile21.2;
                        self.mode3.bg_phase = BgFetchPhase::LowData;
                    }
                    5 => {
                        self.mode3.fetch_tile = tile21.1;
                        self.mode3.fetch_attr = tile21.2;
                        self.mode3.fetch_lo = tile21.4;
                        self.mode3.last_pattern_addr = tile21.3;
                        self.mode3.bg_phase = BgFetchPhase::HighAddr;
                    }
                    6 => {
                        self.mode3.fetch_tile = tile21.1;
                        self.mode3.fetch_attr = tile21.2;
                        self.mode3.fetch_lo = tile21.4;
                        self.mode3.last_pattern_addr = tile21.3;
                        self.mode3.bg_phase = BgFetchPhase::HighData;
                    }
                    _ => {
                        self.mode3.fetch_tile = tile21.1;
                        self.mode3.fetch_attr = tile21.2;
                        self.mode3.fetch_lo = tile21.4;
                        self.mode3.fetch_hi = tile21.6;
                        self.mode3.last_pattern_addr = tile21.5;
                        self.mode3.bg_phase = BgFetchPhase::Push;
                    }
                }
            }
        }

        // Exact HBlank/STAT transitions for dots 254+fine, 256+fine, 257+fine.
        self.stat_sources |= STAT_SRC_HBLANK;
        self.mode3_end_dot = 256 + u16::from(fine);
        self.last_mode3_len = 172 + u16::from(fine);
        self.reported_mode = 0;
        self.flags |= FLAG_PENDING_STAT_EVAL;
        let (v, s) = self.flush_irqs();
        *vb |= v;
        *st |= s;

        self.dot = 0;
        self.line += 1;
        self.next_dot_at = self.next_dot_at.saturating_add(456 * GbTimebase::DOT);
    }

    /// Advance `count` consecutive PPU dots starting at `start_at`, delegating to [`Self::step_many_dots`].
    #[inline]
    pub fn step_dots_fast(
        &mut self,
        count: u16,
        start_at: u64,
        bus: &impl PpuBus,
        output: &mut impl FrameSink,
    ) -> (bool, bool) {
        debug_assert_eq!(self.next_dot_at, start_at);
        self.step_many_dots(u32::from(count), bus, output)
    }

    /// Step one physical PPU dot at `at` (ADR-0025 §3.2 step 1).
    pub fn step_dot(&mut self, at: u64, bus: &impl PpuBus, output: &mut impl FrameSink) {
        if !self.lcd_enabled() || self.next_dot_at != at {
            return;
        }
        self.flags &= !FLAG_VRAM_RELEASE_ALIAS;

        if self.line == 144 && self.dot == 0 {
            self.flags &=
                !(FLAG_SUPPRESSED_FIRST_FRAME | FLAG_WY_TRIGGERED | FLAG_WY_COMPARE_PENDING);
            self.win_line = -1;
            self.mode3.wx166_armed_next_line = false;
        }

        if self.line < 144 {
            if self.line == 0 && self.first_line_after_enable() {
                self.step_first_line_dot(at, bus, output);
            } else {
                self.step_visible_line_dot(at, bus, output);
            }
        } else if self.line < 153 {
            self.step_vblank_line_dot();
        } else {
            self.step_line_153_dot();
        }

        if self.glitches.tick_dot() {
            self.flags |= FLAG_PENDING_STAT_EVAL;
        }

        let line_len = self.line_dots();
        self.dot += 1;
        if self.dot >= line_len {
            if self.mode3.active {
                // Overlong transfer reaches the line boundary: abort cleanly and preserve OAM selection (R-PPU §2).
                self.mode3.active = false;
                self.oam_line.reset_served();
                self.reported_mode = 0;
            }
            self.dot = 0;
            if self.line == 0 {
                self.flags &= !FLAG_FIRST_LINE_AFTER_ENABLE;
            }
            self.line += 1;
            if self.line >= 154 {
                self.line = 0;
            }
        }

        self.next_dot_at = at.saturating_add(GbTimebase::DOT);
    }

    fn step_first_line_dot(&mut self, at: u64, bus: &impl PpuBus, output: &mut impl FrameSink) {
        let sdot = self.dot;
        if sdot == 0 {
            self.oam_line.clear();
            self.mode3_end_dot = 0;
            if (self.lcdc & LCDC_WIN_ENABLE) != 0 && self.wy == 0 {
                self.flags |= FLAG_WY_TRIGGERED;
            }
        } else if sdot == 78 {
            self.reported_mode = 3;
            let wy_hit = (self.flags & FLAG_WY_TRIGGERED) != 0;
            self.mode3.begin(self.lcdc, wy_hit, &mut self.win_line);
            self.flags |= FLAG_PENDING_STAT_EVAL;
        }

        if sdot >= 78 && self.mode3.active {
            self.maybe_eval_pending_wy();
            self.step_mode3(at, sdot, 78, bus, output);
        } else if self.mode3_end_dot != 0 && self.dot == self.mode3_end_dot + 1 {
            self.reported_mode = 0;
            self.stat_sources |= STAT_SRC_HBLANK;
            self.flags |= FLAG_PENDING_STAT_EVAL;
        }
    }

    fn step_visible_line_dot(&mut self, at: u64, bus: &impl PpuBus, output: &mut impl FrameSink) {
        match self.dot {
            0 => {
                self.mode3_end_dot = 0;
                if self.line == 0 {
                    self.flags &= !FLAG_WY_TRIGGERED;
                    self.win_line = -1;
                }
            }
            2 => {
                self.exposed_ly = self.line;
                self.set_comparator_unavailable();
                if self.line == 0 {
                    self.stat_sources &= !STAT_SRC_VBLANK;
                } else {
                    self.stat_sources &= !STAT_SRC_HBLANK;
                    self.stat_sources |= STAT_SRC_OAM;
                }
                self.flags |= FLAG_PENDING_STAT_EVAL;
            }
            4 => {
                self.reported_mode = 2;
                self.stat_sources = STAT_SRC_OAM;
                self.set_comparator_line(self.line);
                if (self.lcdc & LCDC_WIN_ENABLE) != 0 && self.line == self.wy {
                    self.flags |= FLAG_WY_TRIGGERED;
                }
                self.oam_line.clear();
                self.flags |= FLAG_PENDING_STAT_EVAL;
            }
            84 => {
                self.reported_mode = 3;
                self.stat_sources &= !STAT_SRC_OAM;
                let wy_hit = (self.flags & FLAG_WY_TRIGGERED) != 0;
                self.mode3.begin(self.lcdc, wy_hit, &mut self.win_line);
                self.flags |= FLAG_PENDING_STAT_EVAL;
            }
            _ => {}
        }

        if self.dot >= 4 && self.dot < 84 {
            self.step_oam_scan_dot(bus);
        } else if self.dot >= 84 && self.mode3.active {
            self.maybe_eval_pending_wy();
            self.step_mode3(at, self.dot, 84, bus, output);
        } else if self.mode3_end_dot != 0 && self.dot == self.mode3_end_dot + 1 {
            self.reported_mode = 0;
            self.stat_sources |= STAT_SRC_HBLANK;
            self.flags |= FLAG_PENDING_STAT_EVAL;
        }
    }

    fn step_oam_scan_dot(&mut self, bus: &impl PpuBus) {
        let scan_dot = self.dot - 4;
        let sample = if self.model.samples_oam_at_slot_end() {
            (scan_dot & 1) == 1
        } else {
            (scan_dot & 1) == 0
        };
        if !sample {
            return;
        }
        let idx = u8::try_from(scan_dot / 2).unwrap_or(0);
        let y = bus.read_oam(idx * 4);
        let x = bus.read_oam(idx * 4 + 1);
        let height: u16 = if (self.lcdc & LCDC_OBJ_TALL) != 0 {
            16
        } else {
            8
        };
        let sy = u16::from(self.line) + 16;
        let oy = u16::from(y);
        if sy >= oy && sy < oy + height {
            self.oam_line.insert_sorted(y, x, idx);
        }
    }

    fn step_mode3(
        &mut self,
        at: u64,
        phase_dot: u16,
        start_dot: u16,
        bus: &impl PpuBus,
        output: &mut impl FrameSink,
    ) {
        let inp = Mode3Inputs {
            model: self.model,
            cgb: &self.cgb,
            glitches: self.glitches,
            line: self.line,
            lcdc: self.lcdc,
            scy: self.scy,
            scx: self.scx,
            bgp: self.bgp,
            obp0: self.obp0,
            obp1: self.obp1,
            wx: self.wx,
            wy_triggered: (self.flags & FLAG_WY_TRIGGERED) != 0,
            suppressed_first_frame: self.suppressed_first_frame(),
        };
        let step = self
            .mode3
            .step_dot(&inp, &mut self.win_line, &mut self.oam_line, bus);
        let raster = u16::from(self.line);
        match step {
            Mode3Step::Running(maybe_px) => {
                if let Some(px) = maybe_px {
                    output.span(
                        Span {
                            raster,
                            start: at,
                            period: 4,
                        },
                        &[px],
                    );
                }
                if !self.cgb.double_speed
                    && maybe_px.is_some()
                    && self.mode3.cursor == 158
                    && self.oam_line.next_eligible(166).is_none()
                    && self.oam_line.next_eligible(167).is_none()
                    && !((165..=166).contains(&self.wx)
                        && (self.lcdc & LCDC_WIN_ENABLE) != 0
                        && (self.flags & FLAG_WY_TRIGGERED) != 0)
                {
                    self.stat_sources |= STAT_SRC_HBLANK;
                    self.flags |= FLAG_PENDING_STAT_EVAL;
                }
            }
            Mode3Step::Finished(maybe_px) => {
                if let Some(px) = maybe_px {
                    output.span(
                        Span {
                            raster,
                            start: at,
                            period: 4,
                        },
                        &[px],
                    );
                }
                self.mode3_end_dot = self.dot;
                self.last_mode3_len = phase_dot.saturating_sub(start_dot);
                if !self.cgb.double_speed {
                    self.reported_mode = 0;
                }
                self.flags |= FLAG_VRAM_RELEASE_ALIAS | FLAG_PENDING_STAT_EVAL;
            }
        }
    }

    fn maybe_eval_pending_wy(&mut self) {
        if (self.flags & FLAG_WY_COMPARE_PENDING) == 0 {
            return;
        }
        // R-PPU §3: repeating 8-half-dot phase; DMG normal speed compares on phase 6 (`dot & 3 == 3`).
        let eligible = if self.cgb.double_speed {
            (self.dot & 3) == 1
        } else if self.model.is_color_family() {
            self.dot.trailing_zeros() >= 2
        } else {
            (self.dot & 3) == 3
        };
        if !eligible {
            return;
        }
        self.flags &= !FLAG_WY_COMPARE_PENDING;
        if (self.lcdc & LCDC_WIN_ENABLE) == 0 {
            return;
        }
        let cmp_line = if self.model.is_color_family() && !self.cgb.double_speed {
            Some(self.line)
        } else if self.comparator_ly == COMPARATOR_UNAVAILABLE {
            None
        } else {
            Some(self.comparator_ly)
        };
        if cmp_line == Some(self.wy) {
            self.flags |= FLAG_WY_TRIGGERED;
        }
    }

    fn step_vblank_line_dot(&mut self) {
        match self.dot {
            0 => {
                if self.line == 144 {
                    self.stat_sources &= !STAT_SRC_HBLANK;
                }
                self.set_comparator_unavailable();
                self.flags |= FLAG_PENDING_STAT_EVAL;
            }
            2 => {
                self.exposed_ly = self.line;
            }
            4 => {
                self.set_comparator_line(self.line);
                if self.line == 144 {
                    self.stat_sources |= STAT_SRC_VBLANK_OAM_PULSE;
                }
                self.flags |= FLAG_PENDING_STAT_EVAL;
            }
            5 if self.line == 144 => {
                self.reported_mode = 1;
                self.stat_sources |= STAT_SRC_VBLANK;
                self.flags |= FLAG_PENDING_VBLANK_IRQ | FLAG_PENDING_STAT_EVAL;
            }
            6 if self.line == 144 => {
                self.stat_sources &= !STAT_SRC_VBLANK_OAM_PULSE;
                self.flags |= FLAG_PENDING_STAT_EVAL;
            }
            _ => {}
        }
    }

    fn step_line_153_dot(&mut self) {
        let early_normal = !self.model.is_late_color() && !self.cgb.double_speed;
        match self.dot {
            0 => {
                // Preserve prior LY (152) on dots 0–1 while comparator is unavailable (R-PPU §5).
                self.set_comparator_unavailable();
                self.flags |= FLAG_PENDING_STAT_EVAL;
            }
            2 => {
                self.exposed_ly = 153;
            }
            4 if self.model.is_late_color() => {
                self.set_comparator_line(153);
                self.flags |= FLAG_PENDING_STAT_EVAL;
            }
            6 => {
                if early_normal {
                    self.exposed_ly = 0;
                    self.set_comparator_line(153);
                    self.flags |= FLAG_PENDING_STAT_EVAL;
                } else if !self.model.is_late_color() {
                    self.set_comparator_line(153);
                    self.flags |= FLAG_PENDING_STAT_EVAL;
                }
            }
            8 => {
                self.exposed_ly = 0;
                if early_normal {
                    self.set_comparator_unavailable();
                    self.flags |= FLAG_PENDING_STAT_EVAL;
                }
            }
            12 => {
                self.set_comparator_line(0);
                self.flags |= FLAG_PENDING_STAT_EVAL;
            }
            _ => {}
        }
    }

    const fn set_comparator_unavailable(&mut self) {
        self.comparator_ly = COMPARATOR_UNAVAILABLE;
        if self
            .model
            .clears_lyc_when_unavailable(self.cgb.double_speed)
        {
            self.lyc_eq = false;
        }
    }

    const fn set_comparator_line(&mut self, line: u8) {
        self.comparator_ly = line;
        self.lyc_eq = line == self.lyc;
        self.lyc_irq_level = self.lyc_eq;
    }

    /// Write `$FF40` (`LCDC`). Returns `Some(true)` on LCD-on, `Some(false)` on LCD-off.
    pub fn write_lcdc(&mut self, value: u8, at: u64, output: &mut impl FrameSink) -> Option<bool> {
        let old = self.lcdc;
        let was_on = (old & LCDC_ENABLE) != 0;
        let now_on = (value & LCDC_ENABLE) != 0;
        if was_on && now_on && self.model.is_dmg_family() {
            self.glitches.lcdc_prev = old;
            self.glitches.lcdc_ticks = 1;
        }
        self.lcdc = value;

        if was_on && !now_on {
            let raster = u16::from(self.line.min(143));
            self.line = 0;
            self.dot = 0;
            self.next_dot_at = u64::MAX;
            self.exposed_ly = 0;
            self.comparator_ly = COMPARATOR_UNAVAILABLE;
            self.reported_mode = 0;
            self.stat_wire = false;
            self.stat_sources = 0;
            self.flags = 0;
            self.win_line = -1;
            self.mode3_end_dot = 0;
            self.glitches = TransientGlitches::clear();
            self.oam_line.clear();
            self.mode3 = Mode3State::idle();
            output.span(
                Span {
                    raster,
                    start: at,
                    period: 4,
                },
                &[GB_PIXEL_BLANK],
            );
            return Some(false);
        }

        if !was_on && now_on {
            let prev_lyc_eq = self.lyc_eq;
            self.line = 0;
            self.dot = 0;
            self.next_dot_at = at.saturating_add(GbTimebase::DOT);
            self.exposed_ly = 0;
            self.reported_mode = 0;
            self.set_comparator_line(0);
            self.stat_wire = prev_lyc_eq && (self.stat_enable & STAT_LYC_INT) != 0;
            self.stat_sources = 0;
            self.win_line = -1;
            self.mode3_end_dot = 0;
            self.glitches = TransientGlitches::clear();
            self.oam_line.clear();
            self.mode3 = Mode3State::idle();
            self.flags =
                FLAG_SUPPRESSED_FIRST_FRAME | FLAG_FIRST_LINE_AFTER_ENABLE | FLAG_PENDING_STAT_EVAL;
            return Some(true);
        }

        if now_on {
            if (old & LCDC_WIN_ENABLE) != 0 && (value & LCDC_WIN_ENABLE) == 0 {
                // Clearing LCDC.5 retains queued pixels and returns to BG at next map fetch (R-PPU §3).
                if self.model.is_dmg_family()
                    && self.mode3.active
                    && self.mode3.window_active
                    && self.mode3.bg_fifo.is_empty()
                {
                    self.mode3.inject_zero_bg_pixel();
                }
                self.mode3.window_active = false;
            } else if (value & LCDC_WIN_ENABLE) != 0 {
                self.flags |= FLAG_WY_COMPARE_PENDING;
            }
        }
        None
    }

    /// Write `$FF41` (`STAT`). Stages DMG transient all-enabled pulse or CGB retained enable bit (R-PPU §5).
    pub const fn write_stat(&mut self, value: u8) {
        let old_enable = self.stat_enable;
        self.stat_enable = value & STAT_ENABLE_MASK;
        if self.lcd_enabled() {
            self.flags |= FLAG_PENDING_STAT_EVAL;
            if self.model.has_dmg_stat_bug() {
                self.glitches.dmg_stat_bug_ticks = 1;
                // R-PPU §5: HBlank-to-OAM edge can suppress the temporary OAM enable if HBlank alone was enabled.
                self.glitches.stat_suppress_oam_bug =
                    old_enable == STAT_HBLANK_INT && self.line < 144 && self.dot == 3;
            } else {
                self.glitches.cgb_stat_prev = old_enable;
                self.glitches.cgb_stat_ticks = 1;
            }
        }
    }

    /// Write `$FF42` (`SCY`).
    pub const fn write_scy(&mut self, value: u8) {
        self.scy = value;
    }

    /// Write `$FF43` (`SCX`).
    pub const fn write_scx(&mut self, value: u8) {
        self.scx = value;
    }

    /// Write `$FF45` (`LYC`). Schedules comparator re-evaluation when live (R-PPU §5).
    pub const fn write_lyc(&mut self, value: u8) {
        self.lyc = value;
        if self.lcd_enabled() {
            self.flags |= FLAG_PENDING_STAT_EVAL;
        }
    }

    /// Write `$FF47` (`BGP`) with 1-dot DMG old-OR-new transient glitch (R-PPU §4).
    pub const fn write_bgp(&mut self, value: u8) {
        if self.lcd_enabled() && self.model.is_dmg_family() {
            self.glitches.bgp_prev = self.bgp;
            self.glitches.bgp_ticks = 1;
        }
        self.bgp = value;
    }

    /// Write `$FF48` (`OBP0`) with 1-dot DMG old-OR-new transient glitch (R-PPU §4).
    pub const fn write_obp0(&mut self, value: u8) {
        if self.lcd_enabled() && self.model.is_dmg_family() {
            self.glitches.obp0_prev = self.obp0;
            self.glitches.obp0_ticks = 1;
        }
        self.obp0 = value;
    }

    /// Write `$FF49` (`OBP1`) with 1-dot DMG old-OR-new transient glitch (R-PPU §4).
    pub const fn write_obp1(&mut self, value: u8) {
        if self.lcd_enabled() && self.model.is_dmg_family() {
            self.glitches.obp1_prev = self.obp1;
            self.glitches.obp1_ticks = 1;
        }
        self.obp1 = value;
    }

    /// Write `$FF4A` (`WY`). Schedules a Y compare on the next eligible phase (R-PPU §3).
    pub const fn write_wy(&mut self, value: u8) {
        self.wy = value;
        if self.lcd_enabled() && (self.lcdc & LCDC_WIN_ENABLE) != 0 {
            self.flags |= FLAG_WY_COMPARE_PENDING;
        }
    }

    /// Write `$FF4B` (`WX`). Inhibits DMG late match for 1 dot and handles mid-window boundary glitch (R-PPU §§3–4).
    pub fn write_wx(&mut self, value: u8) {
        let changed = self.wx != value;
        let old_wx = self.wx;
        self.wx = value;
        if !self.lcd_enabled() {
            return;
        }
        if self.model.is_dmg_family() {
            self.glitches.wx_inhibit_ticks = 1;
            if changed
                && self.mode3.active
                && self.mode3.window_active
                && self.mode3.bg_phase == BgFetchPhase::TileAddr
            {
                self.mode3.inject_zero_bg_pixel();
            }
        } else if changed
            && (value == 0 || old_wx == 0)
            && self.mode3.active
            && self.mode3.window_active
            && self.mode3.bg_phase == BgFetchPhase::TileAddr
        {
            self.mode3.inject_zero_bg_pixel();
        }
    }

    /// Flush pending `VBlank` (`IF.0`) and `STAT` (`IF.1`) interrupt edges (ADR-0025 §3.2 step 3).
    #[inline]
    pub const fn flush_irqs(&mut self) -> (bool, bool) {
        let vblank_irq = (self.flags & FLAG_PENDING_VBLANK_IRQ) != 0;
        let eval_stat = (self.flags & FLAG_PENDING_STAT_EVAL) != 0;
        let dmg_bug = self.glitches.dmg_stat_bug_ticks > 0;
        self.flags &= !(FLAG_PENDING_VBLANK_IRQ | FLAG_PENDING_STAT_EVAL);

        if !self.lcd_enabled() {
            self.glitches.dmg_stat_bug_ticks = 0;
            self.glitches.stat_suppress_oam_bug = false;
            self.glitches.cgb_stat_ticks = 0;
            return (false, false);
        }

        if eval_stat && self.comparator_ly != COMPARATOR_UNAVAILABLE {
            self.lyc_eq = self.comparator_ly == self.lyc;
            self.lyc_irq_level = self.lyc_eq;
        }

        let mut stat_irq = false;
        if eval_stat || dmg_bug {
            let old_wire = self.stat_wire;
            let hblank = (self.stat_sources & STAT_SRC_HBLANK) != 0;
            let vblank = (self.stat_sources & STAT_SRC_VBLANK) != 0;
            let oam = (self.stat_sources & (STAT_SRC_OAM | STAT_SRC_VBLANK_OAM_PULSE)) != 0;
            let lyc = self.lyc_irq_level;

            if dmg_bug {
                self.glitches.dmg_stat_bug_ticks = 0;
                let oam_bug = oam && !self.glitches.stat_suppress_oam_bug;
                self.glitches.stat_suppress_oam_bug = false;
                let any_active = hblank || vblank || oam_bug || lyc;
                if !old_wire && any_active {
                    stat_irq = true;
                }
            }

            let effective_enable =
                if self.model.is_color_family() && self.glitches.cgb_stat_ticks > 0 {
                    let retain = if self.cgb.double_speed {
                        STAT_HBLANK_INT
                    } else {
                        STAT_LYC_INT
                    };
                    (self.stat_enable & !retain) | (self.glitches.cgb_stat_prev & retain)
                } else {
                    self.stat_enable
                };

            let new_wire = ((effective_enable & STAT_HBLANK_INT) != 0 && hblank)
                || ((effective_enable & STAT_VBLANK_INT) != 0 && vblank)
                || ((effective_enable & STAT_OAM_INT) != 0 && oam)
                || ((effective_enable & STAT_LYC_INT) != 0 && lyc);
            if !old_wire && new_wire {
                stat_irq = true;
            }
            self.stat_wire = new_wire;
        }
        (vblank_irq, stat_irq)
    }

    /// Apply a qualified DMG/MGB OAM corruption event directly to 160-byte OAM storage (R-PPU §8).
    pub fn apply_oam_corruption(
        &self,
        oam: &mut [u8],
        kind: OamCorruptionKind,
        addr: u16,
        row: u8,
    ) {
        self.apply_oam_corruption_for(self.line, self.dot, oam, kind, addr, row);
    }

    /// Apply a qualified DMG/MGB OAM corruption event using the scan edge active at tick `at`.
    pub fn apply_oam_corruption_at(
        &self,
        at: u64,
        oam: &mut [u8],
        kind: OamCorruptionKind,
        addr: u16,
        row: u8,
    ) {
        let (line, dot) = self.active_pos_at(at);
        self.apply_oam_corruption_for(line, dot, oam, kind, addr, row);
    }

    fn apply_oam_corruption_for(
        &self,
        line: u8,
        dot: u16,
        oam: &mut [u8],
        kind: OamCorruptionKind,
        addr: u16,
        row: u8,
    ) {
        if !self.model.is_dmg_family() {
            return;
        }
        let is_mgb = self.model.is_mgb();
        match self.oam_scan_edge_for(line, dot) {
            OamScanEdge::None => {}
            OamScanEdge::Initial => match kind {
                OamCorruptionKind::Write => oam::corrupt_initial_edge_write(oam, addr),
                OamCorruptionKind::Read | OamCorruptionKind::ReadWrite => {
                    oam::corrupt_initial_edge_read(oam, addr);
                }
            },
            OamScanEdge::Terminal => match kind {
                OamCorruptionKind::Write => oam::corrupt_terminal_edge_write(oam, addr),
                OamCorruptionKind::Read | OamCorruptionKind::ReadWrite => {
                    oam::corrupt_terminal_edge_read(oam, addr);
                }
            },
            OamScanEdge::Interior(_) => oam::apply_corruption(oam, row, kind, is_mgb),
        }
    }
}

impl Stateful for GbPpu {
    type Scalars = GbPpu;
    type Config = PpuModel;
    const CHUNK: [u8; 4] = *b"GBPP";
    const VERSION: u16 = 2;

    fn config(&self) -> &PpuModel {
        &self.model
    }

    fn save_scalars(&self, out: &mut Self) {
        *out = *self;
    }

    fn load_scalars(&mut self, src: &Self) {
        *self = *src;
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, _f: F) {}
    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, _f: F) {}

    fn validate(s: &Self, model: &PpuModel) -> Result<(), StateError> {
        if s.model != *model
            || (s.stat_enable & !STAT_ENABLE_MASK) != 0
            || (s.stat_sources & !STAT_SRC_VALID_MASK) != 0
            || s.line >= 154
            || s.dot >= s.line_dots()
            || s.reported_mode > 3
            || s.exposed_ly >= 154
            || (s.comparator_ly >= 154 && s.comparator_ly != COMPARATOR_UNAVAILABLE)
            || !(-1..=144).contains(&s.win_line)
            || s.mode3_end_dot >= 456
            || s.last_mode3_len > 456
            || !s.cgb.valid(s.model)
            || !s.glitches.valid()
            || !s.oam_line.valid()
            || !s.mode3.valid()
        {
            return Err(StateError::InvalidScalar);
        }
        if s.lcd_enabled() {
            if s.next_dot_at == GbTimebase::HORIZON {
                return Err(StateError::InvalidScalar);
            }
        } else if s.next_dot_at != u64::MAX
            || s.line != 0
            || s.dot != 0
            || s.stat_wire
            || s.mode3.active
            || s.reported_mode != 0
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }
}
