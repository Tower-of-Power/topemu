// SPDX-License-Identifier: MPL-2.0
//! Atari Television Interface Adaptor (TIA) — C010444 (NTSC), C011903 (PAL), C101688-002 (integrated Junior) \[1].
//!
//! # Used in
//!
//! Atari VCS / 2600, including four- and six-switch machines and Junior.
//! The 7800 in compatibility mode and Coleco Gemini equivalents provide
//! revision evidence only (single-source, medium \[1]). See §12.
//!
//! # Overview
//!
//! The 6507 programs a live raster. TIA supplies horizontal timing, six
//! overlapping video sources, collision memory, two sound channels and six
//! input comparators or switches. Software supplies vertical timing
//! (official \[2]). One colour clock (CC) per pixel, three CC per CPU cycle.
//! Nominal CC rates are about 3.579545 MHz NTSC, 3.546894 MHz PAL and
//! 3.562500 MHz SECAM (high for the ratios, medium for nominal frequencies
//! \[3]\[4]). MAME's NTSC console and Stella's DPC timing use
//! 3.579575 MHz \[3]\[5]. ADR-0020 uses 45 Md ticks/CC on each board,
//! approximate for PAL and exact for NTSC and SECAM. SECAM uses its
//! own 160,312,500 Hz Md epoch (U-1450) \[6]\[27].
//!
//! The TIA power-on state is the fixture below. The D10 seed affects
//! no TIA state unless the developer option to randomise TIA startup
//! is on. Record that choice, seed and chip revision for replay. This
//! is the project contract for repeatable boots \[6], based on Stella's
//! standard chip (single-source, medium \[7]\[15]\[17]\[20]\[21]).
//!
//! - Start at h=0 in blank with all five position counters zero.
//!   No object is drawing or moving. No writes or collisions are pending.
//! - All writable data starts zero except the five motion registers
//!   at $80. HMCLR instead sets them to zero. Player scale, copy count
//!   and missile and ball widths start at one.
//! - Capacitors start discharged, dump off. Trigger latching is disabled
//!   with both stored values low (§9). Audio starts as in §10.
//!
//! For trace comparisons disable developer variations, random pins,
//! random startup, jitter, colour loss and debug overrides. Unqualified
//! Stella timing is **single-source (Stella), medium**. Consensus is high
//! unless qualified. Hardware measurements are scoped to their specimen.
//!
//! # Register / port map
//!
//! Hex offsets after board selection. Writes decode A5..0, reads A3..0.
//! Adjacent numbered registers are in ascending order. A strobe ignores
//! the data. **Function bits** identify defined fields. See §9 for the
//! electrical model of every remaining bit (official fields \[2], decode
//! and unused addresses \[5]\[7]\[8]).
//!
//! ```text
//! Write  Register           Significant bits
//! 00     VSYNC              1 vertical sync
//! 01     VBLANK             7 dump, 6 latch triggers, 1 video blank
//! 02     WSYNC              strobe wait for line
//! 03     RSYNC              strobe horizontal reset
//! 04-05  NUSIZ0/1           5:4 missile width, 2:0 copies/player scale
//! 06-09  COLUP0/1,PF,BK     7:4 hue, 3:1 luminance
//! 0A     CTRLPF             5:4 ball width, 2 priority, 1 score, 0 reflect
//! 0B-0C  REFP0/1            3 reverse player
//! 0D-0F  PF0/1/2            7:4, 7:0, 7:0 playfield
//! 10-14  RESP0/1,RESM0/1,
//!        RESBL              strobe reset object position
//! 15-16  AUDC0/1            3:0 waveform
//! 17-18  AUDF0/1            4:0 frequency
//! 19-1A  AUDV0/1            3:0 volume
//! 1B-1C  GRP0/1             7:0 player graphics
//! 1D-1F  ENAM0/1,ENABL      1 enable missile/ball
//! 20-24  HMP0/1,HMM0/1,
//!        HMBL               7:4 signed motion
//! 25-27  VDELP0/1,VDELBL    0 select delayed data
//! 28-29  RESMP0/1           1 lock missile to player
//! 2A     HMOVE              strobe start motion
//! 2B     HMCLR              strobe clear motion values
//! 2C     CXCLR              strobe clear collisions
//! 2D-3F  unused             no effect
//!
//! Read   Register   Function bits  D7                 D6
//! 00     CXM0P       C0            M0-P1              M0-P0
//! 01     CXM1P       C0            M1-P0              M1-P1
//! 02     CXP0FB      C0            P0-PF              P0-BL
//! 03     CXP1FB      C0            P1-PF              P1-BL
//! 04     CXM0FB      C0            M0-PF              M0-BL
//! 05     CXM1FB      C0            M1-PF              M1-BL
//! 06     CXBLPF      80            BL-PF              0
//! 07     CXPPMM      C0            P0-P1              M0-M1
//! 08     INPT0       80            left analogue A    0
//! 09     INPT1       80            left analogue B    0
//! 0A     INPT2       80            right analogue A   0
//! 0B     INPT3       80            right analogue B   0
//! 0C     INPT4       80            left trigger       0
//! 0D     INPT5       80            right trigger      0
//! 0E     unused      00            0                  0
//! 0F     unused      00            0                  0
//! ```
//!
//! # Behaviour and quirks
//!
//! ## 1. Horizontal timing and clock origin
//!
//! Number a normal line h=0..227. HBLANK covers 0..67, picture x=h−68
//! covers 0..159. The six-bit horizontal shift register advances every
//! four CC. Shift right and feed bit 5 with XNOR of bits 0 and 1. Decode
//! ordinal 56 to force zero next step. All ones also recovers to zero.
//! State sequence in hex, starting with ordinal 0 on the first row
//! (consensus \[2]\[9]\[10], derived from feedback).
//!
//! ```text
//!  0  00 20 30 38 3C 3E 1F 2F 37 3B 3D 1E 0F 27 33 39
//! 16  1C 2E 17 2B 35 1A 0D 06 03 21 10 28 34 3A 1D 0E
//! 32  07 23 31 18 2C 36 1B 2D 16 0B 25 12 09 04 22 11
//! 48  08 24 32 19 0C 26 13 29 14
//! ```
//!
//! Distinguish decode from output. Ordinal 4 asserts HSYNC at h=16.
//! Ordinal 8 releases it four CC later than its decode, at 36. Burst
//! runs from 36 to 52 (end decode 12). Decode 16 or 18 releases blank at 68 or 76.
//! Decode 36 gives the second half at 148. Decode 56 starts the next
//! blank at 228. These are schematic timings \[9]\[10], medium for pin
//! edges. Stella models the blank boundary directly \[7]. Audio has
//! separate phases (§10).
//!
//! ## 2. Bus phase and ties
//!
//! The board grants an access at g with cost c and supplies one
//! effect instant e with `g ≤ e < g+c` \[27]. For the 135-tick NTSC/PAL
//! cycle, the A26 board places e in the last colour clock (Md ticks
//! g+90..g+134). Process all three CC of the cycle before the read
//! sample or write commit at e. Effects start at t, the next CC. Use
//! one instant for every register class. Only the latencies below vary.
//! From line start, CPU cycle 1 gives t=3 and cycle 76 gives t=0 on
//! the next line \[6]\[7]\[11].
//! For CC t apply immediate effects, retire queued effects due now in
//! issue order, compare motion, clock objects, resolve colour and latch
//! collisions, then advance h. The read at e misses a collision formed on
//! t. Preserve pending events across line and frame cuts \[7]\[11].
//!
//! ```text
//! Latency from t    Effect (standard Stella)
//! 0                 VSYNC, VBLANK D7/D6, WSYNC, RSYNC, RESxx, CXCLR,
//!                   NUSIZ, CTRLPF, COLUxx, VDELxx, RESMPx, AUDxx
//! 1                 VBLANK D1, GRPx and cross-latches, ENAxx, REFPx
//! 2                 PFx, HMxx, HMCLR
//! 6                 HMOVE
//! ```
//!
//! These are effective delays \[7]\[11]. MAME advances its bitmap to
//! `4*floor((x+1)/4)+4` for PF writes, uses zero delay for VBLANK
//! and three for HMOVE \[5]. Compare resulting edges, since its position
//! model also compensates within register handlers.
//!
//! ## 3. Sync, blanking and the frame cut
//!
//! WSYNC requests RDY low. Allow consecutive writes, stall the next
//! read, release at line wrap. With no intervening write the wait is
//! `(228−h) mod 228` CC, zero at h=0. Clocks continue during the wait.
//! After WSYNC releases RDY, the held read occupies h=0..2 and is
//! sampled at t=3 in this CC convention \[7]\[11]\[27].
//!
//! RSYNC forces h=225, leaving three CC before wrap. Keep the old x
//! origin for that tail, clear the unfinished picture from the strobe
//! and allow those final clocks to redraw in-range pixels. Do not reset
//! object counters or rephase audio. Gopher2600 schedules alignment and
//! counter reset separately. MAME ignores RSYNC \[5]\[7]\[10]\[11].
//! U-1410 covers the physical edge.
//!
//! A strobe applied at h ≥ 226 would put the old origin past the end of
//! the line, because the tail is always three CC. This model saturates
//! the origin at 225, so the tail redraws h 225..227 (picture x
//! 157..159) and the output position never leaves the line. U-1410
//! covers the real behaviour. The playfield lookup reflects the right
//! half by `39 − x/4` and relies on that bound.
//!
//! VSYNC D1 is software level, independent of VBLANK D1. Only VBLANK
//! suppresses picture and collision accumulation in the reference pixel
//! path. Neither stops object sequencing. Atari recommends three lines
//! of sync in a 262-line NTSC example and instructs software to count
//! at least two \[2]\[7]. A digital threshold approximates receiver
//! sync integration. The exact lock threshold is unknown (U-1411).
//!
//! - **Stella** arms on rise. Count line wraps while asserted. The second
//!   qualifies it. Cut on the subsequent falling write, even mid-line.
//!   Earlier falls cancel. Repeated levels do nothing. Two wraps can take
//!   less than 456 CC. A rise at h=225 and fall 231 CC later qualifies
//!   on normal lines. A rise at h=0 for the same duration fails \[12].
//! - **Gopher2600** counts HSYNC falling edges, default minimum two,
//!   tests at VSYNC fall and commits at TV line wrap \[13].
//! - **MAME** calls back and rebases on rise with no pulse-width test.
//!   Its greater-than-five-line check gates a bitmap update only \[5].
//!
//! ADR-0020 adopts the qualified fall as the session boundary \[6]\[12],
//! with a floor of its own: **one whole line, 228 CC**, at any phase. Two
//! commercial cartridges hold VSYNC for 234 and 252 CC, every 262 lines,
//! and no pulse in a set of 536 cartridges is shorter than a line. A
//! receiver that needed two lines would roll on both games. A fall
//! before the 20th horizontal wrap after a qualified one does not cut: the
//! receiver is still in the vertical retrace that the first one started. One cartridge sends
//! such a second pulse four lines later in every field. Keep the beam phase
//! and split audio at the timestamp without clearing the partial sample.
//! For unsynchronised output Stella counts eligible wraps while waiting
//! for rise (past nominal lines minus three or first frame) or qualified
//! fall (no age condition). Eligibility also requires VBLANK or age over
//! 624 lines. The 51st counted wrap forces completion. The counter resets
//! on completion and entry to picture \[12]. ADR-0020 instead counts
//! **all 675 wraps** (624+51) since the last cut, even through malformed
//! pulse trains. Mark the forced cut unless a qualified fall coincides,
//! in which case report the qualified cut once. Never insert
//! a fictitious VSYNC or use the user's crop to change frame timing.
//!
//! ## 4. Object counters, starts and resets
//!
//! Each P0, P1, M0, M1 and BL has its own 40-state counter of the same
//! family as §1 with a four-phase prescaler. Use equivalent phase c=0..159
//! in object clocks. Advance only on received clocks, ordinarily once
//! per picture CC. Preserve across blank and line wrap. Sample current
//! output before testing c and incrementing it modulo 160 \[9]\[14].
//!
//! ```text
//! NUSIZ low bits    Starts relative to main (CC)    CC/player bit
//! 0                 0                              1
//! 1                 0 16                           1
//! 2                 0 32                           1
//! 3                 0 16 32                        1
//! 4                 0 64                           1
//! 5                 0                              2
//! 6                 0 32 64                        1
//! 7                 0                              4
//! ```
//!
//! Main decode at c=156, extra decodes at 12, 28, 60 respectively.
//! Missiles share copies only. Ball has just the main decode. Width in
//! CC is 1, 2, 4, 8 for field 0..3 of NUSIZ D5..4 (missile) or CTRLPF
//! D5..4 (ball). Copy and width fields are official \[2]\[14].
//!
//! For precise timing let age zero denote the first clock **after**
//! a decode. Normal player starts at age 5, stretched at 6, missile
//! and ball at 4. Thus a decode on d first emits at d+6, d+7 or d+5.
//! A start rearms the sequencer independently of pixel data \[14]\[15].
//! For resets before the tick at t use the following phase loads \[7]\[15].
//!
//! ```text
//!                          c loaded   k = c−157
//! in blank, h < 73            159          2
//! extended blank h=73..75     158          1
//! picture                     157          0
//! ```
//!
//! RESP and RESM skip the main decode. For an idle single copy the
//! next main pixel is at x+5 (P) or x+4 (M) modulo 160 on the next
//! pass. Add one for stretched P. A regular blank reset gives P at x=3
//! and M at x=2. Extended blank adds eight to the origin and uses k above
//! (subtract k from 5 or 4). Extra copy decodes can still fire.
//! RESBL also arms the ball at age k, so it can light at t+4
//! in the picture. Count received clocks for all these offsets \[14]\[15].
//!
//! A player reset during ages 0..3 rewinds that start to age k, otherwise
//! leave the active copy alone. RESM during preparation sets age k.
//! During output let j=age−4. Width 8 retains the current four-clock
//! half and sets its offset to k, width 4 sets j=k. Width 2 in picture
//! advances j=0 to 1, width 1 continues. In blank cancel a width 1 or 2
//! pulse if j is below its width. These edge rules need revision tests
//! \[15], U-1412.
//!
//! RESMP D1 hides and inhibits new missile starts while set. After both
//! ordinary ticks, whenever the player's main copy (not a NUSIZ duplicate)
//! is at bit index 4 (zero based), copy the player's updated c minus
//! 5, 8 or 12 for scales 1, 2 or 4 to the missile modulo 160.
//! Clearing releases the tracked phase, subject to ENAM. Expect offsets
//! +4, +6 and +10 from the player's first pixel, respectively
//! \[14]\[15]\[16]. A brief lock missing the sampling window does not
//! centre the missile. MAME instead recomputes position on a RESMP
//! write with the previous lock bit set \[5]. Gopher2600 varies reset
//! delay with motion state and temperature settings \[25].
//!
//! ## 5. Changes during a copy
//!
//! NUSIZ changes future decodes immediately. On an idle player also
//! test the preceding c with the new pattern. A newly enabled start
//! there is at age 0. A changed pattern removing the originating decode
//! at age 0 or 1 cancels the start. A missile already at or beyond its
//! new width terminates. CTRLPF changes the ball's width comparison
//! without resetting its phase \[14]\[15].
//!
//! Stella's effective player scale transitions follow this table \[15].
//! Use age a from §4 and b=1 in HBLANK, 0 elsewhere. A delay of n means
//! skip n eligible advances and switch after the next. Eligibility uses
//! the incremented age, at least 5 for old scale 1 or 6 for old scale
//! 2/4. Advance the bit under the old scale first, at each new age
//! 5+i for 1x or 6+i×scale for 2x/4x, i=1..8. Stop at bit 8. Keep
//! the bit index on a scale switch. Idle changes are immediate.
//!
//! ```text
//! Transition   When                                  Result
//! 1 to 2/4     a < 3+b                               immediate
//!              otherwise                             delay 1 (0 if b=1 and a>=5)
//! 2/4 to 1     a < 3+b                               immediate
//!              3+b <= a < 5+b                        immediate, rewind age by 1
//!              later                                 delay 1−b
//! 2 vs 4       a < 6 or (b=1 and (a−6) mod old=0)    immediate
//!              otherwise                             delay old−((a−6) mod old)
//! ```
//!
//! GRP0 updates P0 live data and captures P1 live into P1 old.
//! GRP1 updates P1 live and captures both P0 live and ENABL live into
//! their old latches. VDEL selects old when set, live when clear. No
//! line edge transfers data. REFP clear selects D7 first, set selects
//! D0 first. Re-evaluate the selected pattern even partway through a
//! copy. ENAM directly gates each missile after its delay. ENABL updates
//! the ball's live bit. See §2 for when each becomes effective (official
//! function \[2], timing \[7]\[15]\[16]).
//!
//! ## 6. Horizontal motion
//!
//! HMOVE at t starts or restarts all five motion latches at t+6.
//! Offer a pulse at every h divisible by four from then on, including
//! the starting CC if aligned. Compare pulse ordinal 0..15 **before**
//! delivery against 8 plus the signed high nibble for each still armed
//! object. Equality disarms that object without a pulse. Deliver an
//! extra object clock only in HBLANK, including the extended blank at
//! h=68..75. In picture it overlaps the ordinary clock. Continue
//! across lines until all stop \[7]\[14]\[15].
//!
//! The blank extension is sampled at h=67 and cleared during h=0
//! after motion. Starting at h=1..67 therefore blanks x=0..7 and
//! withholds eight ordinary clocks. A start in picture leaves the
//! current blank unchanged. A start exactly at h=0 can deliver motion
//! but loses the extension. A very late strobe can first take effect
//! on the next line. PF keeps its original phase even beneath the bar
//! \[7]\[9]. For a complete early train, displacement right is 8 minus
//! delivered clocks. $80 gives +8, $00 zero and $70 −7. For late
//! strobes count actual deliveries. For example t=219 starts at 225,
//! so h=0 next line gets the first comparison without a bar \[7]\[14].
//!
//! Reference output \[31] (single-source, Stella, HM=0, ball reset at
//! x=2, visible background) fixes the late edge. Let c be the CPU
//! cycle in which the HMOVE write completes (t=3c). Next line, c=66
//! to 74 leave the ball at x=0,159,158,157,157,156,155,154,154 with
//! no bar. Cycle 73 is the example above and cycle 74 starts exactly
//! at h=0. From cycle 75, and for a write right after WSYNC, the next
//! line has the bar at x=0..7 and the ball is back at x=2 beneath it.
//!
//! `HMxx` takes effect at t+2, including during a train. HMCLR replaces
//! all five values with zero after two CC. Neither rearms a stopped
//! object. Atari advises waiting 24 CPU cycles before changing motion
//! \[2]. If a rewrite skips equality, Stella compares against **zero**
//! on every offer after ordinal 15. A stuck object can advance another
//! 17 clocks per ordinary blank until $80 releases it or HMOVE restarts
//! it. Example with $70 and HMOVE at h=9: ordinals 14 and 15 fall at
//! 72 and 76. Rewriting $60 at h=69, 72, 75 respectively stops at
//! 14, misses both, or stops at 15. This distinguishes a live compare
//! from a precomputed displacement \[7]\[14]\[16], U-1413.
//!
//! While still moving, a missile reaching age 3 on an ordinary tick
//! uses phase (h+1) mod 4. Phase 2 suppresses the pulse. Phase 3
//! starts widths 1/2 one clock early and widens 1 to 2. Other phases
//! keep normal width. The ball instead takes phase at decode from c
//! minus c sampled at the latest motion comparison, modulo four. Phase
//! 2 gives zero width, phase 3 advances the new start by one for narrow
//! widths and widens 1 to 2. Use altered widths only during motion.
//! This produces missing and doubled stars \[14]. See §12 for alternate
//! phase behaviour.
//!
//! ## 7. Playfield, priority and colour
//!
//! PF samples one bit at x=0,4,...,156, holding it for four CC.
//! The left sequence is PF0 D4→7, PF1 D7→0, PF2 D0→7. Repeat it
//! on the right or reverse the entire sequence if CTRLPF D0 is set.
//! Stella samples reflect at x=0 and 79. A change at x=80 misses
//! the right-half decision \[2]\[17].
//!
//! For each actual cell start s=68+4i, i=0..39, take the latest PF
//! write for its source with t+2 ≤ s. With t ≡ 0 (mod 3), writes at
//! x=43,46,49 are reachable. The earliest new cells begin at
//! x=48,48,52 respectively. A PF2 sweep \[31] (clear at line start,
//! then write $FF at x=10,13,...,70) lights the first cell at x=48 for
//! every write up to x=46, then at 52,56,60,60,64,68,72,72 for the
//! writes at x=49,52,...,70. A write at x=46 therefore shows from x=48
//! as the rule predicts. Only cells addressing the changed bits can
//! differ. The rule carries past line wrap and through the bar. MAME's
//! rounding in §2 gives the same boundary for these examples \[5]\[7]\[17].
//!
//! First active source wins, with background last. Pn and Mn use
//! `COLUPn`. BL uses COLUPF. PF uses COLUPF except in score mode
//! (consensus \[7]\[17]\[18], official controls \[2]).
//!
//! ```text
//! CTRLPF D2:D1    Front to back                    PF colour
//! 00              P0 M0 P1 M1 PF BL BK             PF
//! 01              P0 M0 PF P1 M1 BL BK             P0 x < 80, P1 otherwise
//! 1x              PF BL P0 M0 P1 M1 BK             PF
//! ```
//!
//! In score mode left PF can cover P1 even with D2 clear. A COLU
//! write applies at t, including inside a PF cell. Emit D7..1 as a
//! seven-bit code (hue×8 + luminance), plus separate blank flags.
//! D0 is ignored. Black picture data and blanking remain distinguishable.
//! Palette, phosphor, crop and PAL colour loss are presentation \[6]\[7]\[17].
//!
//! ## 8. Collisions
//!
//! Each pair of active sources in the six-way set P0/P1/M0/M1/BL/PF
//! sets its own sticky bit in the map, independent of colour, priority
//! or other hits. Use enabled, reflected and delayed source pixels.
//! VBLANK D1 **inhibits new hits** after its one-CC delay and preserves
//! old ones (consensus \[7]\[18]). HBLANK still samples object outputs,
//! including after any extra motion clock. PF goes inactive on wrap
//! and resumes at h=68 even under extended blank. Thus blanked pixels
//! can collide. Reads, VSYNC and line wrap never clear the 15 bits.
//! CXCLR clears all immediately. A continuing overlap sets them again
//! on the same CC's subsequent collision sample \[2]\[7]\[14]\[15]\[16]\[17].
//!
//! ## 9. Reads and input pins
//!
//! This refines plan D10 \[6]. The effective drive mask is $C0 on every
//! offset, even where one or both upper bits have no defined function.
//! For **all** 16 offsets merge the table's D7/D6, including zeros,
//! with the preceding CPU data bus byte's low six bits. Include dummy
//! accesses and writes. With previous $FF, $0E returns $3F and released
//! INPT4 returns $BF. Using the complement of the functional mask as
//! open bus would return $FF twice. Stella and Gopher2600 agree on
//! the upper pair. Gopher2600 explicitly models $C0 drive throughout.
//! MAME also masks to six residual bits but approximates their history
//! from instruction memory \[5]\[8]\[19]. Use Stella's bus history.
//! The `partial-drive` probes use operands below $40 and cannot settle
//! D6. The model matches ale-79's `tiadriven_test` on INPT D6
//! \[16]\[19]. Physical drive vs pull-down remains U-1414.
//! The developer option for randomising undriven bits changes D5–D0
//! only \[6]\[7]\[8].
//!
//! INPT4/5 read high when released. Writing VBLANK with D6 clear
//! rearms both stored values high and passes the live pin levels.
//! With D6 set, capture is **asynchronous**. The board delivers
//! timestamped pin-6 transitions. A low while enabled latches that
//! port low at its timestamp, even if released before the next read.
//! A low already present at enable also counts. Neither a read nor
//! another D6=1 write clears a press \[2]\[27] (board contract).
//!
//! The stored value starts low, so enabling D6 before any D6=0 write
//! reads pressed until D6 is cleared (single-source (Stella), medium
//! \[20], U-1451). Use capture on read **only** for Stella comparisons.
//! It misses a low pulse wholly between reads \[8]\[20]\[27]. U-1415
//! tracks short pulses and incomplete dumps.
//!
//! D7 high forces all four analogue reads low and discharges their
//! capacitors. On release charge from the residual voltage. Account
//! for elapsed time under the **old** connection before each change.
//! A disconnected input holds charge. Stella uses exponential approach
//! to 5 V or ground through external resistance plus `1.8 kΩ`, C=68 nF,
//! and 50 Ω to ground during dump. Remaining voltage difference scales
//! by `exp(−elapsed/(R C))`. Read high only **above** the voltage
//! reached from zero after 379 lines at 1 MΩ. The model calibrates
//! seconds with 228×262×60 or 228×312×50 CC/s. Use deterministic
//! fixed-point equivalents. See U-1451 for RC constants and INPT
//! power-on, U-1415 for partial discharge \[20]\[27].
//!
//! ## 10. Two independent audio channels
//!
//! Each uses an uninterrupted modulo-228 CC timebase, initially aligned
//! to h. Stella samples instantaneous amplitude **before** phase events.
//! Divider phases occur at 9 and 81. Output shifts and sample closures
//! occur at 37 and 149. So output intervals really are 112 then 116 CC,
//! while divider intervals are 72 then 156. The first accumulation spans
//! 0..37 inclusive. Gopher2600 steps by three and tests windows containing
//! those events. MAME uses a uniform CC/114 stream \[5]\[21]\[22]. Use
//! Stella timing (single-source, medium), including after RSYNC.
//! Gopher2600 cites Stella as a source for the generator, so matching
//! stage logic alone gives no independent hardware confirmation \[22].
//!
//! AUDC selects these steady functions in hex (official descriptions
//! \[2], expanded using \[21]\[22]). The gate column specifies when the
//! four-stage section advances on a qualified shift. N is the five-bit
//! section. The sparse gate accepts N=2 or 3, twice per 31-state cycle,
//! so the guide's divide-by-15 shorthand for 2 is approximate.
//!
//! ```text
//! AUDC   Output family                       Gate
//!  0     settle high (DC)                    always
//!  1     poly4 (15)                          always
//!  2     sparse poly4                        sparse
//!  3     poly5 clocks poly4                  N low bit
//!  4     divide by 2                         always
//!  5     divide by 2                         always
//!  6     asymmetric divide by 31             sparse
//!  7     poly5 clocks divide by 2            N low bit
//!  8     joined poly9 (511)                  always
//!  9     poly5 (31)                          always
//!  A     sampled poly5, divide by 31         sparse
//!  B     shift in ones until high            N low bit
//!  C     divide by 6                         always
//!  D     divide by 6                         always
//!  E     divide by 93                        sparse
//!  F     poly5 clocks divide by 6            N low bit
//! ```
//!
//! For exact phase and mode transitions, use the following equivalent
//! logical stages (medium \[21]\[22]). Denote the four-stage register by
//! Q, numbered from output Q0. Choose polarity so both N and Q shift
//! right **without** inversions between stages. In this convention the
//! standard reset is Q=$A, N=0, divider=0, enable=false, stored N0 and
//! N input zero, gate open, registers zero. The two phases communicate
//! through held signals, which matters even for AUDF=1.
//!
//! - At divider phase compare the old five-bit count with AUDF. Equality
//!   enables the following output phase. Count cycles from zero through
//!   AUDF inclusive. Count 31 always wraps but enables only on equality.
//!   Reducing AUDF below count can therefore cause a long interval.
//! - Only if the **previous** enable was true, refresh the gate from
//!   the table, save N0 and determine the next N input from the current
//!   stages. Otherwise retain all three signals. For AUDC low pair
//!   nonzero the N input is N0 XOR N2, forced high at N=0. For low
//!   pair zero use Q0 XOR N0, forced high for mode 0 or both registers
//!   zero. This couples the two sections in mode 8.
//! - At an enabled output phase N shifts in that held input. When the
//!   held gate is open Q shifts too. Its incoming bit uses **current**
//!   AUDC and the pre-shift stages. The following truth conditions
//!   give ones, all other cases give zero \[21]\[22].
//!
//! ```text
//! AUDC     Input to Q3 (ordinary shift polarity)
//! 0        always
//! 1..3     Q0 differs from Q1, or Q=0
//! 4..7     Q3 is clear
//! 8..B     saved N0 is set
//! C..F     Q1 is clear, or upper three bits of Q equal binary 101
//! ```
//!
//! AUDC and AUDF writes change their next respective sampling points
//! without restarting the stages. AUDV immediately changes the amplitude
//! to its low nibble when Q0 is high, zero otherwise. Use a settled
//! high output for a four-bit DAC. A write at t contributes starting
//! at t, even mid-line. Retain the sums and sample count through pauses
//! and snapshots \[7]\[21]. For example, on a constant high channel a
//! change from 0 to 15 at CC 94 yields floor(56×15/112)=7 at 149.
//!
//! At each closure truncate each channel's CC average separately.
//! For mono sum those two integers to v=0..30. The reference level is
//! `floor(65534 v / (30+v))`. Checks for v=0,1,10,15,20,30 give
//! 0,2114,16383,21844,26213,32767. Isolated Stella stereo uses
//! `floor(98301 v / (30+v))` per channel, v≤15. Keep the two stems
//! and apply the nonlinear sum before resampling mono. Gopher2600
//! halves its mono table output. MAME adds linear levels and shortcuts
//! 0 and B to DC. These levels specify Stella compatibility, not
//! calibrated voltages \[21]\[22], U-1416.
//!
//! ### Implementation contract
//!
//! The audio block is `audio::Audio`. It runs on its own 228-clock phase
//! and never reads the horizontal counter. These choices fix what the
//! sources leave open. They are project policy, with the confidence of the
//! single-source timing above.
//!
//! 1. **Order within a clock.** A due AUDC, AUDF or AUDV write applies,
//!    each channel adds its amplitude to its running sum, then the phase
//!    event of that clock runs. A closure therefore takes its sample before
//!    the shift at the same clock.
//! 2. **Refresh, then compare.** A divider phase first refreshes the held
//!    gate, saved N0 and N input when the **previous** enable was true. It
//!    then compares the count and sets the enable for the output phase that
//!    follows. The output phase shifts N, and Q when the gate is open, only
//!    when that enable is set.
//! 3. **Interval lengths.** The first interval sums clocks 0..=37 (38
//!    clocks). Later intervals sum 112 clocks (38..=149) and 116 clocks
//!    (150..=37 of the next period). Each channel's average is the integer
//!    quotient of its sum by the clocks actually summed.
//! 4. **Held level.** The mono level of a closure replaces the previous
//!    one from the start of the clock that closed it, although that clock
//!    is part of the interval it closes.
//! 5. **Canonical stream.** Both lanes carry the mono level, converted to
//!    48 kHz by the time-weighted integer mean of the held level over each
//!    output interval, without filtering or DC removal
//!    (`top_audio::a2600`). The stereo transfer and the two stems are
//!    available to presentation through `Audio::stems` and
//!    `audio::stereo_level`. They are not part of the canonical digest.
//! 6. **Power.** A power cycle restarts both channels at phase zero and
//!    silences the held level from that tick. The PCM grid keeps its
//!    index.
//! 7. **Nominal pitch.** Music targets need a pitch for each waveform.
//!    `audio::MEAN_CYCLE` gives the mean rising-edge period of every AUDC
//!    in shifts, found by running the §10 stage logic over its full
//!    recurrence (project analysis of the §10 table, not a console
//!    measurement, consensus of the stage logic only). A shift takes
//!    AUDF+1 divider periods of 114 CC on average. Pure waveforms give
//!    2, 6, 31 and 93 shifts (AUDC 4/5, C/D, 6/A and E). The gated and
//!    polynomial ones have a mean rate only and serve as timbre (U-3130).
//!
//! ## 11. Television standards and palette evidence
//!
//! The presentation index is the full seven-bit code from §7. NTSC
//! has 16 hue rows including grey at 0. PAL has grey rows 0,1,E,F and
//! 12 chromatic rows, hence 104 distinct entries at eight levels.
//! PAL-60 uses PAL clock and colours with a short, typically 262-line
//! software field. SECAM ignores hue. Increasing luminance 0..7 selects
//! black, blue, red, magenta, green, cyan, yellow, white \[3]\[4]\[23].
//! Gopher2600 can combine chroma from successive SECAM lines. Use
//! Stella's direct mapping as baseline \[23].
//!
//! ### Reproducible presentation palette
//!
//! Generate RGB outside the core (D8 \[6]). Split each seven-bit index
//! as 8H+L, with hue H=0..15 and luminance L=0..7. Angles are in
//! degrees. For each channel offset d below, output the byte
//! `floor(255 × clamp(Y+d, 0, 1))`. Keep full precision until then.
//!
//! - **NTSC**. With t=(L/7)^0.801, row zero has Y=0.95t and I=Q=0,
//!   and the other rows have Y=0.12+0.62t, I=A cos θ and Q=A sin θ. θ is
//!   measured from +I towards +Q. The R, G, B offsets are
//!   (0.956I+0.621Q, −0.272I−0.647Q, −1.106I+1.703Q).
//!
//!   ```text
//!   H     1    2    3    4    5    6    7    8    9   10   11   12   13   14   15
//!   θ   -34  -10    4   17   51   85  123  153  171  184  209  242  276  314  342
//!   A   .23  .25  .30  .34  .26  .19  .18  .22  .23  .23  .23  .21  .14  .14  .20
//!   ```
//!
//!   These numbers are a fit of this model to the colours that Stella
//!   shows with its default palette, phosphor off (single-source, medium
//!   \[32]). Both emulators ran 182 60 Hz cartridges with the same input.
//!   At equal picture positions, each of our codes was paired with the
//!   colour of Stella, for pairs of 40 pixels or more. A code takes its
//!   most common pair, one vote for each cartridge, if it has at least two
//!   votes and half of all. This gives 127 of the 128 codes. Code 0 is
//!   missing, and the model makes it black. The fit is an unweighted least
//!   squares over the 381 channel values, and the numbers are rounded
//!   after it. The RMS error of the final table is 16.3 of 255, and the
//!   largest 57. The best even phase step gives an RMS of 21.
//! - **PAL**. With t=(L/7)^0.928, the grey rows have Y=0.92t and U=V=0,
//!   and the other rows have Y=0.06+0.91t, U=A cos θ and V=A sin θ. θ is
//!   measured from +U towards +V. The R, G, B offsets are
//!   (1.403V, −0.344U−0.714V, 1.773U).
//!
//!   ```text
//!   H     2     3    4     5    6    7    8    9   10   11   12   13
//!   θ   158  -155  134  -128  104  -92   66  -56   35  -30   12   -9
//!   A   .26   .25  .23   .22  .20  .19  .20  .22  .24  .25  .26  .26
//!   ```
//!
//!   The numbers are a fit made as the NTSC one, over 60 cartridges that
//!   both emulators ran at 50 Hz (single-source, medium \[32]). The four
//!   grey rows give equal colours, so they count as one. This gives 80 of
//!   the 104 distinct colours, at least five in each colour row. Black is
//!   missing, and the model makes it black. The RMS error of the final
//!   table over those 80 is 6.0 of 255, and the largest 21.
//! - **SECAM** uses direct RGB bytes for L=0..7, independent of H.
//!   In RRGGBB hex these are `000000 2121FF F03C79 FF50FF 7FFF00
//!   7FFFFF FFFF3F FFFFFF` (single-source, medium \[23]).
//!
//! Derived checks for COLU bytes $28 and $38 give `B8792B CF6B38`
//! on NTSC and `BC9C2C 73C032` on PAL. In the byte order below the
//! synthesised NTSC and PAL SHA-1s respectively are
//! `3a959fe9006b6b8982a712933b144c505730f5aa` and
//! `97d9e0c9e0589d58826d60cb96a9826d41993cd4`. They follow from the
//! recipe above, which `tools/a2600_palette.py` runs.
//!
//! ### Reference comparisons
//!
//! For compatibility only, these SHA-1 fingerprints identify Stella's
//! **standard**, unadjusted tables. Hash the 128 RGB triples in ascending
//! code order, R first, no padding, no odd colour-loss slots. Expand the
//! eight SECAM entries 16 times. They identify reference data only \[23].
//!
//! ```text
//! NTSC   7d91083c847698478a9b847dcfbef9025f0a5afa
//! PAL    f051bd140f53de90ba5662d1d1969b9abb54811f
//! SECAM  cdde0be193c289d95a23b80b2950e7b7f39a373f
//! ```
//!
//! Gopher2600 traces its legacy tables to Stella. MAME synthesises NTSC
//! from I/Q with a 26.2° phase step and PAL from U/V. Colour adjustment
//! and decoding affect comparisons (single-source, medium \[23]\[24]).
//! Andrew O'Neil's Australian all-black PAL unit, July 2026, provides
//! a separate stacked RF capture of the `colors` ramp \[16]. Measured
//! on that 1920×1080 capture (SHA-1 `da21dea54f711edf802b17aba155b0ab7293b9c5`),
//! the per-channel lower medians over x=800..1119 at y=110,140,170,200
//! are respectively RGB (123,127,123), (123,126,121), (229,115,0),
//! (52,222,0), zero-based. These are capture-chain samples, not a
//! calibrated RGB transfer function. U-1417 tracks all three standards.
//!
//! ## 12. Revision controls
//!
//! Use independent, explicit chip configuration. Default all variations
//! off. Stella and Gopher2600 document the following sensitivities.
//! The effects below follow Stella unless qualified \[7]\[14]\[15]\[17]\[25].
//! No title or chip marking alone selects a workaround.
//!
//! - Inverted motion phase per object class suppresses an ordinary step
//!   coincident with an accepted visible motion pulse. Missile phase
//!   affects Cosmic Ark stars, player phase the Kool-Aid Man score.
//!   Short late motion omits the h=0 delivery while retaining comparison.
//! - Late reset per class subtracts one from the §4 phase load during
//!   blank while motion is armed before its first comparison. Gopher2600
//!   also describes early starts and temperature-dependent reset edges.
//!   Keep these separate from the late reset option (U-1412, U-1413).
//! - PF data can take three CC instead of two. COLUPF (including ball)
//!   and COLUBK may each lag one CC. Score colours can switch at x=79.
//!   Delayed player capture can take two CC without delaying live GRP.
//!   Stella exposes a ball delay setting but the inspected GRP1 write
//!   schedules ball capture at fixed +1. Keep +1 pending U-1418.
//! - Reports include moving-object phase shifts on late Junior and
//!   PAL 7800, a one-pixel masking missile error in Pitfall II on
//!   integrated Junior, and differing copy counts on Coleco Gemini
//!   VF4013 and E4002 specimens. Treat correlations as single-source,
//!   low for other units \[1]. U-1419 covers board attribution.
//!
//! ## 13. Community timing oracles
//!
//! SHA-1 of the uncompressed binary, measured here without executing
//! it. Expectations are single-source, medium \[16]\[19]\[26]\[29]\[30]. Compare
//! self-tests at RAM $80 ($A5 pass, $5A fail, details $81..83) or
//! compare screenshot transitions in CC. The suite's rendered PNGs
//! and its PAL RF captures have different provenance \[16].
//!
//! ```text
//! Eckhard Stolberg [26]          RESP near a copy start, two vs three columns
//! 096a81f542ff09b5e44479c6e1eeb646e5172659  2or3.bin
//! ale-79 [19]                   indexed dummy-read residue, D6 on inputs
//! 39bdadb6456c2426cef31d05754d023861fd8889  tiadriven_test.bin
//!
//! Norbert Landsteiner [29]      selectable tone, divider and volume
//! 18c951411ce0614fc8139a39ae61c27ff82954ad  Studio2600.bin
//! 3d1bcb960ccd35d9cf3a02b1dde1ec4704134a0b  Studio2600_PAL60.bin
//! alijani1 [30]                 four paddle charge times in lines ($00..FC)
//! 660381c3566123bbfdd4e31982e72e904aaa7562  atari2600-4paddle-tester.a26
//!
//! Andrew O'Neil [16]            append _pal.a26 to each name below
//! collision/
//! a645b3c92776cc0d761ed2f07403df191d06c1f4  all-pairs           15 bit assignments
//! 3ff4d582bc567715a3c92e22ba401115e93b472c  blank-gating       HBLANK vs VBLANK
//! 21f0f28e97cb4f55fdfd1ed65d846b93e16ed9ab  latches            sticky vs CXCLR
//! 92237bc724fa6652de5e389882b4602baaf6325b  resbl-kill         pending ball start
//! a62a7bda54ca96364f5229fa4ed26145be841f8a  reset-phase        P0/M0/BL vs PF
//! cpu/
//! 5abea3805cd7c9e5ce35dd849744536d3d20d589  floating-bus       $2E and $3E vs RAM
//! 2e06c576fd980b26dab3b9244c01b276a03e345f  open-bus           absolute vs zero page
//! 9b4032386a134745b21c23b3847858b8d7da7ce2  partial-drive      mirrored operands
//! a340eeec3cf03db4929ccd1368335de52207c463  rmw-wsync          two writes, one halt
//! tia-render/
//! c5e138682b9f143105b5c8a2499c279337538f85  colors             128-code ramp
//! 629030c027be83cbf7e0c7887bc231b92231247b  missile-reset-lock release offsets
//! 7251f2ceac0ad076c6c3059b7875e362a2555913  score-mode         PF colour split
//! 4e6829646e59bb8fcae57084c57d80b578116c79  vertical-delay     old vs live P0
//! tia-timing/
//! d616bfad03df7a1141beb753b8531ae5e754074c  hmove-comb         blank width
//! 6ef65e07007df40fdbc2716cdfd18208ab929bd7  hmove-late         partial pulse train
//! 8a8315069b5e37917c79c3bd1b3a4a102dcba6c6  hmove-rewrite-race last comparison
//! e6825129e1f6cd66f7cd0bcf573260de97cd9356  hmove-stuck-latch  drift and release
//! aefce7c1cd72f1255532a163675a21a0d350a6d0  hmove-values       16 displacements
//! 663c6c3e06989c014c4eb2370104af46182f506f  midline-color      immediate colour
//! 828f4daebb0dabd7d59970bbc2e3906d525561e6  midline-grp        live serial data
//! 70aabd2475fc5f9217da1d84f23598467159c6a3  midline-pf         cell boundaries
//! 57516b65710985a9c2f70cbaf22db0d3c33dd151  midline-resp       reset sweep
//! 5f37923cd07f2a0370217367b8af7d6ed565243a  midline-vblank     nine-CC blank notch
//! a538a316b003b8d4d12faeb4f8bc51c46aa961ba  nusiz-draw         same-line sizing
//! defc2b9f15591a78a0fecfc44d91e2b3232a28d1  rsync              PF vs object phase
//! 5c2dd3a29d05f14063349c3dc76826969b15fc19  wsync              76 cycles per line
//! 360d1c4b7ab83957234ffbfaf934d8019c1191eb  wsync-line-end     cycle 76 vs 77
//! ```
//!
//! The unused-offset reads in `open-bus` and `floating-bus` leave
//! both upper bits zero in the preceding byte. They test residue but
//! cannot distinguish the two drive models in §9 \[16]\[19].
//!
//! Two further probes have no verified binary hash here. Gopher2600
//! cites Omegamatrix's **Test RSYNC** for horizontal realignment and
//! **Games that do bad things to HMOVE...** for normal versus delayed
//! blank release at setting 14 \[10]. Bradford W. Mott's published test
//! sweeps the delay from WSYNC and both players' motion values \[28].
//!
//! The audio and paddle probes are manual checks \[29]\[30]. No public
//! oracle was found in the surveyed tests for exact DAC write phase,
//! incomplete dumps, INPT4/5 pulses between reads or the VSYNC frame
//! cut. Test the §10 average of 7, vary dump width at fixed resistance,
//! inject a low entirely between reads after rearming (§9) and compare
//! the two 231-CC pulses in §3, which both qualify here.
//!
//! # Known unknowns
//!
//! - U-1410 — Which HSYNC and audio edges move on an RSYNC near line wrap?
//! - U-1411 — How short a VSYNC pulse locks a receiver at each horizontal phase?
//! - U-1412 — Which reset and scale changes cancel a pending copy at the blank boundary?
//! - U-1413 — Which chip revisions lose a visible clock or miss a motion stop on a late `HMxx` write?
//! - U-1414 — Do unused D6 and D7 outputs actively drive zero or merely decay low on each board?
//! - U-1415 — Which short trigger pulses latch between reads, and how much charge survives a short dump?
//! - U-1416 — Which sub-cycle phases and output transfer curves apply to separate and tied sound pins?
//! - U-1417 — Which measured transfer functions represent NTSC, PAL and SECAM at documented calibration settings?
//! - U-1418 — Which chips delay PF, colour, score and player or ball transfers together?
//! - U-1419 — Can a marking reliably predict Junior, 7800 and clone motion or copy timing?
//!
//! # References
//!
//! Source locations below are relative to the named repository root.
//! Stella TIA files are under `src/emucore/tia/` unless qualified,
//! Gopher2600 paths under `hardware/` and MAME paths under `src/`.
//!
//! 1. Atari Compendium, [TIA revisions and specimen reports](https://www.ataricompendium.com/faq/vcs_tia/vcs_tia.html),
//!    versions 8–10, C101688-002, PAL 2600AP, 7800 and Gemini entries.
//! 2. Steve Wright, Atari, [Stella Programmer's Guide](https://www.atariage.com/2600/programming/2600_101/docs/stella.html),
//!    1979, unofficial HTML transcription, Television Protocol, TIA
//!    §§1–12, register descriptions AUDC/AUDV and read/write summaries.
//! 3. Stella team, [Stella](https://github.com/stella-emu/stella/tree/d3b63f664e7a9ea77f19bd7d568ac2fef88d0137),
//!    `src/emucore/ConsoleTiming.hxx:25–28`, `src/emucore/Console.cxx:251–258`,
//!    `src/emucore/CartDPC.cxx:43–45`, `FrameLayout.hxx:23–28`,
//!    `TIAConstants.hxx:45–55`.
//! 4. `JetSetIlly` et al., [Gopher2600](https://github.com/JetSetIlly/Gopher2600/tree/ad4c8d52bc797dff10d2a2c8e95a0de679235fa2),
//!    `clocks/clocks.go:29–41`, `television/specification/specifications.go:280–355`.
//! 5. MAME team, [MAME](https://github.com/mamedev/mame/tree/c94e98df8fa5e863db1cd7eca379200a96936d6a),
//!    `mame/atari/a2600.cpp:189–211,264–269,420–470,606–655`,
//!    `mame/atari/tia.cpp:720–732,911–945,987–1022,1192–1321,1500–1750,1780–1907`.
//! 6. `TopEmu`, [M-A26 decisions](https://plans.paulo.dev/p/m-a26-atari-2600-bb8cffbe),
//!    D1–4, D8, D10–11, D14. Project policy, not hardware evidence.
//! 7. Stella \[3], `TIA.cxx:35–65,148–188,240–264,610–1009,1057–1128,
//!    1476–1490,1634–1665,1687–1836,1882,1934–2005,2040–2082,2151–2279,2317–2322`.
//! 8. Stella \[3], `TIA.cxx:523–607,2324–2392`, `src/emucore/System.hxx:192,566–587,620–639`.
//!    Gopher2600 \[4], `memory/vcs/tia.go:27–40,94,221`, `memory/memory.go:167–200`.
//! 9. Andrew Towers, [Atari 2600 TIA Hardware Notes](https://retroisle.com/atari/vcs/Technical/Hardware/TIAnotes.php),
//!    v1.0, 2003, Polynomial Counters, Horizontal Sync Counter,
//!    Player Horizontal Position Counters and HMOVE discussion.
//! 10. Gopher2600 \[4], `tia/polycounter/table.go:24–53`,
//!     `tia/tia.go:205–229,340–361,381–504,513–560`.
//! 11. Stella \[3], `src/emucore/M6502.cxx:111–124,149–162,185–200`,
//!     `DelayQueue.hxx:101–145`.
//! 12. Stella \[3], `frame-manager/AbstractFrameManager.cxx:41–46,75–81,91–99`,
//!     `frame-manager/FrameManager.cxx:52–104,150–207,287–312`,
//!     `frame-manager/FrameManager.hxx:37–51`.
//! 13. Gopher2600 \[4], `television/television.go:582–680`,
//!     `preferences/television.go:96`.
//! 14. Stella \[3], `DrawCounterDecodes.cxx:21–58`, `Player.hxx:171–176,345–430`,
//!     `Missile.hxx:300–406`, `Ball.hxx:374–460`.
//! 15. Stella \[3], `Player.cxx:29–223,294–338,352–384`,
//!     `Missile.cxx:29–127,145–168,223–230`, `Ball.cxx:29–114,188–195,208–227`.
//! 16. Andrew O'Neil, [missingno-vcs-tests](https://github.com/ajoneil/missingno-vcs-tests/tree/891c079976a2f68033ca4af2fe2fd85aaf1906c9),
//!     `README.md:3–46,61–75` and §13 names under `roms/` with `.asm`
//!     suffix, opening test descriptions. In particular
//!     `roms/tia-timing/hmove-rewrite-race.asm:1–49`,
//!     `roms/tia-render/missile-reset-lock.asm:1–40`,
//!     `roms/cpu/partial-drive.asm:1–35` and `roms/tia-render/colors.asm:1–30`
//!     with `colors_pal_capture.png`. Hashes from
//!     [published binaries](https://github.com/ajoneil/missingno/tree/5e5b8d7dad46355e9bf48b53978d7d91d2ec9e23/crates/systems/vcs/tests/accuracy/roms).
//! 17. Stella \[3], `Playfield.hxx:287–315`, `Playfield.cxx:28–118,139–170,205–250`.
//! 18. Gopher2600 \[4], `tia/video/video.go:279–457,698`.
//! 19. ale-79, [Gopher2600 issue 16](https://github.com/JetSetIlly/Gopher2600/issues/16),
//!     indexed read test and attachment, 2021.
//! 20. Stella \[3], `LatchedInput.cxx:21–49`, `AnalogReadout.cxx:29–123`,
//!     `AnalogReadout.hxx:63,158–164`, `TIA.cxx:567–594,645–653,2280–2315`.
//! 21. Stella \[3], `Audio.hxx:156–210`, `Audio.cxx:24–57,79–107,116–132`,
//!     `AudioChannel.hxx:53–82`, `AudioChannel.cxx:21–115`.
//! 22. Gopher2600 \[4], `tia/tia.go:583–600`, `tia/audio/audio.go:112–148`,
//!     `tia/audio/doc.go:16–34`, `tia/audio/channels.go:39–123`,
//!     `tia/audio/mix/mix.go:60–76`.
//!     MAME \[5], `devices/sound/tiasound.cpp:48–84,135–198,530–549`.
//! 23. Stella \[3], `src/common/PaletteHandler.cxx:329–343,456–563,611–753`,
//!     `src/common/PaletteHandler.hxx:36–40,285–296`.
//!     Gopher2600 \[4], `television/colourgen/legacy.go:22–67`,
//!     `television/colourgen/colourgen.go:300–355,380–421,454–505`.
//!     MAME \[5], `mame/atari/tia.cpp:49–125,236–349`.
//! 24. Thomas Jentzsch et al., [NTSC adjustment discussion](https://forums.atariage.com/topic/375698-how-are-ntsc-console-colors-really-set-up/),
//!     2024. Gopher2600 \[4], `television/colourgen/calibration.go:22–71`.
//! 25. Gopher2600 \[4], `tia/revision/bugs.go:21–101`,
//!     `tia/video/player.go:413–477`, `tia/video/missile.go:270–311,429–449`.
//! 26. Eckhard Stolberg, [Stellalist 2or3 probe](https://www.biglist.com/lists/stella/archives/199901/msg00089.html),
//!     January 1999, attachment `bin00004.bin`.
//! 27. `TopEmu`, [board contracts](https://github.com/Tower-of-Power/topemu/tree/0883eba9938c3335754301ba906fc7df13b98eca),
//!     `crates/top-6502/src/lib.rs:118–135`,
//!     `crates/top-core/src/a2600/io.rs:318–340,1025–1045,1083–1090`,
//!     U-1450 and U-1451 in `docs/unknowns/`.
//! 28. Bradford W. Mott, [Games that do bad things to HMOVE...](https://www.biglist.com/lists/stella/archives/199804/msg00198.html),
//!     24 April 1998. See also Gopher2600 \[4], root `README.md:88–90`.
//! 29. Norbert Landsteiner, [Studio2600](https://www.masswerk.at/rc2018/04/studio2600/),
//!     April 2018, controls and NTSC and PAL-60 downloads.
//! 30. alijani1, [Four-Paddle Tester](https://github.com/alijani1/atari2600-4paddle-tester/tree/c261788c173dc35d64a8e70226f79e5b5d5913dc),
//!     `README.md:16–45`, [v1.0.0 download](https://github.com/alijani1/atari2600-4paddle-tester/releases/tag/v1.0.0).
//! 31. Stella \[3] at `d3b63f664e7a9ea77f19bd7d568ac2fef88d0137`, run as a
//!     black box on 2026-12-17 (R-DIG, #991): built unmodified, SDL
//!     dummy video driver, `-rawstream` TIA colour indices, no source
//!     read for this item. It shows 228 rows, rasters 23..250 of the
//!     262-line field, calibrated with a probe that wrote the row number
//!     to COLUBK. Rasters 1..22 and 251..262 are not observable. The
//!     steady frames are bit-identical and every one matches the
//!     expected rows of `testroms/a2600/cells.s` (frame SHA-256 prefix
//!     `6a01482e376d87a3`) and `late.s` (`699069a6c0bb2354`), whose
//!     images match `SHA256SUMS`. The PF2 and HMOVE sweeps use two
//!     scratch kernels of our own, not committed. Confidence:
//!     single-source (Stella).
//! 32. Stella \[3], libretro core with SHA-256 prefix `66765f91b8232a3d`,
//!     run as a black box on 2026-12-31: screen captures with the default
//!     options and `stella_phosphor=off`. No source or table was read for
//!     this item.
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

use top_state::Pod;

/// Md ticks per colour clock (ADR-0020).
pub const PERIOD: u32 = 45;
pub const LINE_CLOCKS: u16 = 228;
pub const LINE_TICKS: u32 = LINE_CLOCKS as u32 * PERIOD;
pub const HBLANK_CLOCKS: u16 = 68;
pub const FIELD_WRAP_LIMIT: u16 = 675;
/// The shortest VSYNC pulse that ends a field, in colour clocks (§3).
const SYNC_CLOCKS: u8 = 228;
/// Where the count of a pulse starts. The values below are the horizontal wraps
/// that older states counted in its place.
const SYNC_START: u8 = 3;
const SYNC_DONE: u8 = SYNC_START + SYNC_CLOCKS;
/// Horizontal wraps after a qualified fall before another one counts (§3).
const RETRACE_LINES: u16 = 20;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
#[repr(u8)]
pub enum FieldEnd {
    QualifiedFall = 1,
    Forced675 = 2,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct FieldBoundary {
    #[id(1)]
    pub sequence: u64,
    #[id(2)]
    pub at: u64,
    #[id(3)]
    pub reason: FieldEnd,
    #[id(4)]
    pub aligned: bool,
}

/// Horizontal and sync continuation. The board stages each write at the
/// bus strobe and applies it at the next colour clock.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent sync and blank latches"
)]
pub struct TimingShell {
    #[id(1)]
    h: u16,
    #[id(2)]
    rsync_origin: Option<u16>,
    #[id(3)]
    wsync: bool,
    #[id(4)]
    vsync: bool,
    #[id(5)]
    vblank: u8,
    #[id(6)]
    video_blank: bool,
    #[id(7)]
    blank_next_clock: Option<bool>,
    #[id(8)]
    high_clocks: Option<u8>,
    #[id(9)]
    field_wraps: u16,
    #[id(10)]
    boundary: FieldBoundary,
    #[id(11)]
    bar: bool,
}

impl TimingShell {
    const NO_BOUNDARY: FieldBoundary = FieldBoundary {
        sequence: 0,
        at: 0,
        reason: FieldEnd::Forced675,
        aligned: false,
    };

    pub const COLD: Self = Self {
        h: 0,
        rsync_origin: None,
        wsync: false,
        vsync: false,
        vblank: 0,
        video_blank: false,
        blank_next_clock: None,
        high_clocks: None,
        field_wraps: 0,
        boundary: Self::NO_BOUNDARY,
        bar: false,
    };

    #[must_use]
    pub const fn h(self) -> u16 {
        self.h
    }

    #[must_use]
    pub const fn hblank(self) -> bool {
        self.position() < if self.bar { 76 } else { HBLANK_CLOCKS }
    }

    #[must_use]
    pub const fn raster(self) -> u16 {
        self.field_wraps
    }

    /// Physical output position, including the three-clock RSYNC tail.
    ///
    /// A tail only exists while `h` is in 225..=227, which [`Self::valid`]
    /// enforces on a restore; the saturating subtraction keeps an unvalidated
    /// state from wrapping, and the origin never exceeds 225, so the result
    /// stays inside the line.
    #[must_use]
    pub const fn position(self) -> u16 {
        match self.rsync_origin {
            Some(origin) => origin + self.h.saturating_sub(225),
            None => self.h,
        }
    }

    #[must_use]
    pub const fn vblank(self) -> bool {
        self.video_blank
    }

    #[must_use]
    pub const fn vblank_pins(self) -> u8 {
        self.vblank
    }

    #[must_use]
    pub const fn vsync(self) -> bool {
        self.vsync
    }

    #[must_use]
    pub const fn held(self) -> bool {
        self.wsync
    }

    #[must_use]
    pub const fn boundary(self) -> Option<FieldBoundary> {
        if self.boundary.sequence == 0 {
            None
        } else {
            Some(self.boundary)
        }
    }

    /// Reanchor field detection to the board's publication regime. Beam,
    /// WSYNC, RSYNC, VBLANK and the hardware VSYNC pin keep their state.
    pub fn restart_field_detection(&mut self) {
        self.high_clocks = None;
        self.field_wraps = 0;
        self.boundary = Self::NO_BOUNDARY;
    }

    #[must_use]
    pub fn valid(self) -> bool {
        self.valid_with_sync_origin(false)
    }

    /// Validate a board that can begin field detection while VSYNC is high.
    #[must_use]
    pub fn valid_with_sync_origin(self, reanchored: bool) -> bool {
        self.h < LINE_CLOCKS
            && (!self.wsync || self.h != 0)
            && self
                .rsync_origin
                .is_none_or(|h| h <= 225 && h % 3 == 0 && self.h >= 225)
            && self.vblank & !0xc2 == 0
            && self
                .blank_next_clock
                .map_or(self.video_blank == (self.vblank & 2 != 0), |next| {
                    next == (self.vblank & 2 != 0)
                })
            && self.field_wraps < FIELD_WRAP_LIMIT
            && self
                .high_clocks
                .is_none_or(|n| self.vsync && n <= SYNC_DONE)
            && (reanchored
                || !self.vsync
                || self.high_clocks.is_some()
                || self.boundary().is_some())
            && self
                .boundary()
                .map_or(self.boundary == Self::NO_BOUNDARY, |b| {
                    b.sequence != 0
                        && b.at != 0
                        && (!b.aligned || (b.sequence > 1 && b.reason == FieldEnd::QualifiedFall))
                })
    }

    /// Apply immediate effects before the older one-clock video-blank entry.
    /// Per-colour-clock work, including TIA1 collision latching, belongs here.
    /// The board processes the third clock here before reads at the CPU strobe.
    pub fn start_clock(&mut self, write: Option<(u8, u8)>) {
        let older_blank = self.blank_next_clock.take();
        match write {
            Some((0, data)) if self.vsync != (data & 2 != 0) => {
                self.vsync = data & 2 != 0;
                self.high_clocks = self.vsync.then_some(SYNC_START);
            }
            Some((1, data)) => {
                self.vblank = data & 0xc2;
                self.blank_next_clock = Some(data & 2 != 0);
            }
            Some((2, _)) => self.wsync = self.h != 0,
            Some((3, _)) => {
                // A late strobe keeps the three-clock tail inside the line.
                self.rsync_origin = Some(self.h.min(225));
                self.h = 225;
            }
            _ => {}
        }
        if let Some(video_blank) = older_blank {
            self.video_blank = video_blank;
        }
    }

    /// Advance `n` clocks that neither wrap the line nor carry a write,
    /// as `n` calls of [`Self::end_clock`] with no write would.
    pub(crate) fn skip_clocks(&mut self, n: u16) {
        debug_assert!(self.h + n < LINE_CLOCKS);
        self.hold_sync(n);
        self.h += n;
    }

    /// Count clocks of a high VSYNC, before `h` moves. An older state holds
    /// wraps: with none, the pulse is at most as old as the line, and one or two
    /// are taken as a whole line, so that the field of the state still ends.
    fn hold_sync(&mut self, clocks: u16) {
        if let Some(count) = &mut self.high_clocks {
            let held = match *count {
                0 => self.h,
                older if older < SYNC_START => u16::from(SYNC_CLOCKS),
                count => u16::from(count - SYNC_START),
            };
            let held = held.saturating_add(clocks).min(SYNC_CLOCKS.into());
            *count = SYNC_START + u8::try_from(held).unwrap_or(SYNC_CLOCKS);
        }
    }

    /// Advance the horizontal counter and count wraps, then qualify a fall
    /// already committed on the bus. The pin write stays pending at the new
    /// clock. All other per-colour-clock work belongs in [`Self::start_clock`]
    /// so collision latching precedes a read on the third clock (TIA §2).
    pub fn end_clock(&mut self, next: u64, write: Option<(u8, u8)>) -> Option<FieldBoundary> {
        self.hold_sync(1);
        self.h += 1;
        if self.h == LINE_CLOCKS {
            self.h = 0;
            self.rsync_origin = None;
            self.wsync = false;
            self.field_wraps += 1;
        }
        let retrace =
            self.boundary.reason == FieldEnd::QualifiedFall && self.field_wraps < RETRACE_LINES;
        let qualified = matches!(write, Some((0, data)) if data & 2 == 0)
            && self.high_clocks == Some(SYNC_DONE)
            && !retrace;
        let reason = if qualified {
            FieldEnd::QualifiedFall
        } else if self.field_wraps == FIELD_WRAP_LIMIT {
            FieldEnd::Forced675
        } else {
            return None;
        };
        let boundary = FieldBoundary {
            sequence: self.boundary.sequence + 1,
            at: next,
            reason,
            aligned: qualified
                && self
                    .boundary()
                    .is_some_and(|b| b.reason == FieldEnd::QualifiedFall),
        };
        self.field_wraps = 0;
        self.high_clocks = None;
        self.boundary = boundary;
        Some(boundary)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cycle(
        tia: &mut TimingShell,
        clock: &mut u64,
        write: Option<(u8, u8)>,
    ) -> Option<FieldBoundary> {
        let mut pending = None;
        for i in 0..3 {
            tia.start_clock(None);
            *clock += u64::from(PERIOD);
            pending = tia.end_clock(*clock, if i == 2 { write } else { None });
        }
        // Apply the write separately where the test can inspect the pin tie.
        pending
    }

    #[test]
    fn a2600_hblank_vblank_and_rsync_tail() {
        let mut tia = TimingShell::COLD;
        for h in 0..228 {
            assert_eq!(tia.h(), h);
            assert_eq!(tia.hblank(), h < 68);
            tia.start_clock((h == 66).then_some((1, 0xc2)));
            assert_eq!(tia.vblank(), h >= 67);
            assert_eq!(tia.vblank_pins(), if h >= 66 { 0xc2 } else { 0 });
            assert_eq!(
                tia.end_clock(u64::from(h + 1) * u64::from(PERIOD), None),
                None
            );
        }
        tia.start_clock(Some((2, 0xff)));
        assert!(!tia.held());
        tia.end_clock(10_305, None);
        tia.start_clock(None);
        tia.end_clock(10_350, None);
        tia.start_clock(None);
        tia.end_clock(10_395, None);
        tia.start_clock(Some((3, 0)));
        assert_eq!(tia.h(), 225);
        assert!(tia.hblank());
        for at in [10_440, 10_485, 10_530] {
            tia.end_clock(at, None);
        }
        assert_eq!(tia.h(), 0);
    }

    #[test]
    fn a2600_late_rsync_keeps_the_tail_inside_the_line() {
        for strobe in 218..LINE_CLOCKS {
            let mut tia = TimingShell::COLD;
            for _ in 0..strobe {
                tia.start_clock(None);
                tia.end_clock(0, None);
            }
            tia.start_clock(Some((3, 0)));
            assert_eq!(tia.h(), 225, "strobe at {strobe}");
            let mut last = 0;
            for _ in 0..3 {
                assert!(
                    tia.valid() || (strobe < 225 && strobe % 3 != 0),
                    "strobe at {strobe}"
                );
                assert_eq!(tia.position(), strobe.min(225) + tia.h() - 225);
                last = tia.position();
                tia.end_clock(0, None);
            }
            assert_eq!(last, strobe.min(225) + 2);
            assert!(last < LINE_CLOCKS, "strobe at {strobe}");
            assert_eq!(tia.h(), 0);
        }
    }

    #[test]
    fn a2600_a_pulse_of_one_line_ends_a_field_at_any_phase() {
        for (start, high_cycles, qualifies) in [
            (0, 76, true),
            (0, 75, false),
            (40, 76, true),
            (40, 75, false),
            (75, 76, true),
            (75, 2, false),
        ] {
            let mut tia = TimingShell::COLD;
            let mut clock = 0;
            for _ in 0..start {
                cycle(&mut tia, &mut clock, None);
            }
            tia.start_clock(Some((0, 2)));
            for _ in 1..high_cycles {
                cycle(&mut tia, &mut clock, None);
            }
            let boundary = cycle(&mut tia, &mut clock, Some((0, 0)));
            assert_eq!(
                boundary.map(|b| b.reason),
                qualifies.then_some(FieldEnd::QualifiedFall)
            );
            assert!(tia.vsync());
            tia.start_clock(Some((0, 0)));
            assert!(!tia.vsync());
        }
    }

    /// One clock at a time, or whole runs of clocks up to the end of a line.
    fn hold(tia: &mut TimingShell, clocks: u16, runs: bool) {
        let mut left = clocks;
        while left > 0 {
            let run = (LINE_CLOCKS - 1 - tia.h()).min(left);
            if runs && run > 0 {
                tia.skip_clocks(run);
                left -= run;
            } else {
                tia.start_clock(None);
                assert_eq!(tia.end_clock(1, None), None);
                left -= 1;
            }
        }
    }

    #[test]
    fn a2600_the_pulse_floor_is_exact_by_clock_and_by_run() {
        for start in [0, 1, 100, 225, 227] {
            for clocks in [1, 227, 228, 229, 700] {
                let ends = [false, true].map(|runs| {
                    let mut tia = TimingShell::COLD;
                    hold(&mut tia, start, runs);
                    tia.start_clock(Some((0, 2)));
                    hold(&mut tia, clocks - 1, runs);
                    let end = tia.end_clock(9, Some((0, 0)));
                    assert_eq!(end.is_some(), clocks >= 228, "{clocks} from {start}");
                    (tia, end)
                });
                assert_eq!(ends[0], ends[1], "{clocks} from {start}");
            }
        }
    }

    /// A state from before the count of clocks holds the wraps of the pulse.
    #[test]
    fn a2600_an_older_state_inside_a_pulse_still_ends_its_field() {
        for (wraps, h, ends) in [(2, 0, true), (2, 227, true), (1, 9, true), (0, 90, false)] {
            let mut tia = TimingShell::COLD;
            hold(&mut tia, h, true);
            tia.vsync = true;
            tia.high_clocks = Some(wraps);
            assert!(tia.valid());
            let end = tia.end_clock(9, Some((0, 0)));
            assert_eq!(end.is_some(), ends, "{wraps} wraps at {h}");
            assert!(tia.valid());
        }
    }

    #[test]
    fn a2600_a_second_pulse_inside_the_retrace_does_not_cut() {
        for (gap, cuts) in [(4, false), (19, false), (20, true), (262, true)] {
            let mut tia = TimingShell::COLD;
            let mut clock = 0;
            let mut ends = 0;
            for line in 0..gap + 4 {
                let rise = line == 0 || line == gap;
                let fall = line == 2 || line == gap + 2;
                for cpu in 0..76 {
                    if cpu == 0 && rise {
                        tia.start_clock(Some((0, 2)));
                    } else if cpu == 0 && fall {
                        tia.start_clock(Some((0, 0)));
                    }
                    let falls = cpu == 75 && (line == 1 || line == gap + 1);
                    if let Some(end) = cycle(&mut tia, &mut clock, falls.then_some((0, 0))) {
                        assert_eq!(end.reason, FieldEnd::QualifiedFall);
                        ends += 1;
                    }
                }
            }
            assert_eq!(ends, 1 + i32::from(cuts), "{gap} lines");
            assert!(!tia.vsync());
        }
    }

    #[test]
    fn a2600_qualified_fall_wins_at_ceiling() {
        let mut tia = TimingShell::COLD;
        let mut clock = 0;
        for line in 0..675 {
            if line == 673 {
                tia.start_clock(Some((0, 2)));
            }
            for cpu in 0..76 {
                let ceiling = line == 674 && cpu == 75;
                let end = cycle(&mut tia, &mut clock, ceiling.then_some((0, 0)));
                assert_eq!(
                    end.map(|b| b.reason),
                    ceiling.then_some(FieldEnd::QualifiedFall)
                );
            }
        }
        assert_eq!(clock, 675 * u64::from(LINE_TICKS));
    }
}

/// INPT4/5 continuation, separate from the horizontal timing shell.
/// Bits 0 and 1 correspond to the left and right jack's pin 6.
#[derive(Clone, Copy, Pod)]
pub struct TriggerInputs {
    #[id(1)]
    live: u8,
    #[id(2)]
    held: u8,
}

impl TriggerInputs {
    pub const COLD: Self = Self { live: 3, held: 0 };

    /// Publish every transition, including pulses between CPU reads.
    pub const fn publish(&mut self, pins: u8, vblank: u8) {
        self.live = pins & 3;
        if vblank & 0x40 != 0 {
            self.held &= self.live;
        }
    }

    /// Apply VBLANK D6 at the same tick as the timing shell write.
    pub const fn vblank(&mut self, value: u8) {
        if value & 0x40 == 0 {
            self.held = 3;
        } else {
            self.held &= self.live;
        }
    }

    #[must_use]
    pub const fn levels(self, vblank: u8) -> u8 {
        if vblank & 0x40 == 0 {
            self.live
        } else {
            self.held
        }
    }

    #[must_use]
    pub const fn valid(self, vblank: u8) -> bool {
        self.live <= 3 && self.held <= 3 && (vblank & 0x40 == 0 || self.held & !self.live == 0)
    }
}
pub mod audio;
mod objects;
mod video;
mod view;
pub use video::{
    HBLANK, Revision, TAG_PRIORITY, TAG_SCORE, TAG_SOURCES, Tia, VBLANK, function_mask,
};
pub use view::{
    BallView, ChannelView, MissileView, ObjectView, PlayerView, QueuedWrite, SoundView, TiaView,
};
