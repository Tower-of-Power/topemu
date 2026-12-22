// SPDX-License-Identifier: MPL-2.0
//! Mega CD gate-array stamp (rotation/scaling) engine: the comparison model
//! for texture reading, image-buffer writing, job lifetime and cycle budget
//! (budget keys G1-G14 resolve in Claims and References below).
//!
//! # Used in
//!
//! Mega Drive / Genesis with a Mega CD attachment, 2M Word RAM mode. The
//! gate array owns register-window decoding, Word RAM ownership and aliases,
//! and interrupt delivery (`crate::mcd::gate`, `crate::mcd::word`); this
//! module covers the stamp-texture reader and image-buffer writer within
//! that device. All RAM addresses are byte offsets into the physical
//! 256 KiB 2M Word RAM space. Stamp output goes to Word RAM, not directly
//! to the VDP; software hands the buffer to the Main CPU and transfers it
//! to VRAM.
//!
//! # Overview
//!
//! Per output line the engine fetches one eight-byte trace vector (X/Y
//! start and signed deltas in 24-bit fixed point), walks H dots through a
//! big-endian stamp map into 16x16 or 32x32 packed-nibble art (flip then
//! rotate), and writes destination nibbles into an 8x8-cell image buffer
//! under the PM priority mask, all at a comparison cost of three Sub clocks
//! per Word RAM operation. A TVBA write starts a job; GRON reports busy and
//! level-1 interrupt reports completion. The model here is the non-strict
//! comparison budget: a Main-owned start waits for the Sub-owned handoff,
//! and a 1M start is unsupported in both profiles.
//!
//! # Register / port map
//!
//! ```text
//! $FF8058  Stamp data size   GRON(15,RO) SMS(2) STS(1) RPT(0), 14:3 reserved
//! $FF805A  Stamp map base    value in 4-byte units, size-specific mask
//! $FF805C  Image V cells     bits 4:0 = cells-per-column minus 1 (1-32)
//! $FF8060  Image offset      LINE(5:3), DOT(2:0) within the first 8x8 cell
//! $FF8062  H dot count       bits 8:0, up to 511
//! $FF8064  V line count      bits 7:0, up to 255, counts down during a job
//! $FF8066  TVBA trace base   bits 15:1, byte base (value & $FFFE) * 4; starts job
//! Map masks  SMS/STS: 0/0 $FF80, 0/1 $FFE0, 1/0 $8000, 1/1 $E000
//! Trace      8 bytes/line: X start, Y start (13.3), dX, dY (signed 1.4.11)
//! Map entry  bit15 H-flip, bits 14:13 rotation, bits 10:0 stamp number
//! ```
//!
//! # Behaviour and quirks
//!
//! ## Behaviour
//!
//! ### Registers
//!
//! These are sub-CPU word addresses in the gate-array window. Registered
//! fields in the table use the documented word bit numbering. Unused bits
//! in readable words are specified as zero. Software should use word
//! access where the manual labels it. Byte writes to those words, visibility
//! while rendering and reset scope are covered below. \[G1, G7, G13]
//!
//! ```text
//! | Address | Register | Access | Fields and effects | Evidence |
//! | `$FF8058` | Stamp data size | R/W except GRON | Bit 15 GRON, read-only busy. Bit 2 SMS, 0 = 256×256 dots, 1 = 4096×4096. Bit 1 STS, 0 = 16×16 dots per stamp, 1 = 32×32. Bit 0 RPT, 0 = zero outside, 1 = repeat. Bits 14:3 reserved. | G1 |
//! | `$FF805A` | Stamp map base | R/W word | Map base in four-byte units, with size-specific masks below. | G1–G2 |
//! | `$FF805C` | Image buffer vertical cell count | R/W | Bits 4:0 hold column capacity minus one, so 0…31 encodes 1…32 cells. Bits 15:5 reserved. | G1 |
//! | `$FF805E` | Image buffer base | R/W word | Bits 15:3 carry byte address A17:A5. Base byte address is `(value & $FFF8) × 4`. Bits 2:0 reserved. | G1 |
//! | `$FF8060` | Image buffer offset | R/W | Bits 5:3 LINE and bits 2:0 DOT select starting row and column within the first 8×8 cell. Bits 15:6 reserved. | G1, G6 |
//! | `$FF8062` | Horizontal dot count (H) | R/W word | Bits 8:0 hold the number of dots per output line, up to 511. Bits 15:9 reserved. Zero-width edge behaviour is open. | G1, G13 |
//! | `$FF8064` | Vertical dot count (V) | R/W word | Bits 7:0 hold the number of output lines, up to 255, and count down during rendering. Bits 15:8 reserved. Reload for each job. Zero-height edge behaviour is open. | G1, G7, G13 |
//! | `$FF8066` | Trace vector table base | W word per Sega | Bits 15:1 carry byte address A17:A3. Base byte address is `(value & $FFFE) × 4`. Bit 0 reserved. A write starts conversion in its normal idle, 2M-owned case. Readback in Krikzz's lab contradicts the W-only label. | G1, G7, G12–G13 |
//! ```
//!
//! ```text
//! | SMS | STS | Map dots per side | Stamps per side | Table bytes | Mask on register value | Byte alignment |
//! | 0 | 0 | 256 | 16 | 512 | `$FF80` | 512 |
//! | 0 | 1 | 256 | 8 | 128 | `$FFE0` | 128 |
//! | 1 | 0 | 4096 | 256 | 131072 | `$8000` | 131072 |
//! | 1 | 1 | 4096 | 128 | 32768 | `$E000` | 32768 |
//! ```
//!
//! Multiply the masked register value by four before indexing Word RAM.
//! The SMS=1/STS=0 row has one address bit, A17. Sega's prose says to set
//! it for that configuration. Models decode both halves with the same
//! mask. The p. 36 parenthetical stamp-size captions for the two large
//! maps invert the dimensions. Register bit definitions and table byte
//! sizes give the mapping in this table. The write-time versus use-time
//! masking of stored bits is open. \[G1–G2, G13]
//!
//! ### Source sampling
//!
//! There is one eight-byte trace vector per output line, in output order.
//! The table contains four big-endian words. Use line `r` at byte address
//! `(trace_base + 8r) & $3FFFF`. The first dot samples the starting
//! coordinate. Add the signed deltas after each dot, including a zero or
//! out-of-map result. Each line starts from its own four words. \[G1, G3]
//!
//! ```text
//! | Byte offset | Word | Interpretation |
//! | 0 | X start | 13 integer bits and 3 fractional bits. |
//! | 2 | Y start | Same representation. |
//! | 4 | ΔX | Signed two's complement, 1 sign bit, 4 integer magnitude positions, 11 fractional positions. Range −16 to 15.99951171875 dots per output dot. |
//! | 6 | ΔY | Same representation. |
//! ```
//!
//! Interpret each start word as a modular 16-bit pattern and shift it left
//! eight into a 24-bit accumulator. Sign-extend the deltas to that same
//! width. Each sum wraps modulo `2^24`. The sample indices are the upper
//! 13 bits. For a 256-dot map, non-repeat accepts 0…255. For a 4096-dot map
//! it accepts 0…4095. Coordinates below zero wrap into the high portion of
//! the accumulator and fail that test until they return in range. RPT
//! instead reduces each index modulo the active map dimension. Sample an
//! out-of-range non-repeat coordinate as color index zero. The trace-vector
//! page says two compensatory methods are used to compute ΔX and ΔY and
//! does not define them.
//! U-0234. \[G1, G3]
//!
//! For an in-range or wrapped dot, divide both integer coordinates by the
//! stamp side to find its map column and row. The big-endian map word is
//! at `map_base + 2 × (row × stamps_per_side + column)`. Entry bits
//! 15, 14:13 and 10:0 are horizontal flip, rotation, and stamp number.
//! Write zero to reserved bits 12:11. In 32×32 mode the two low stamp
//! number bits are ignored for the art address, making the start 512-byte
//! aligned. In 16×16 mode all 11 address bits count and each stamp uses
//! 128 bytes. The effective art byte base is `128 × effective_stamp_number`,
//! with the low two number bits cleared for 32×32 mode. Effective stamp
//! zero contributes zero in the comparison models below. \[G1, G4]
//!
//! For local source coordinates `(x,y)` modulo stamp size, let `m`
//! be the stamp side minus one. Apply the horizontal flip first, replacing
//! `x` by `m − x` if bit 15 is set. Then use this **sampling** transform
//! for the resulting coordinates. \[G4]
//!
//! ```text
//! | Rotation code | Art sample coordinates |
//! | 0 | `(x, y)` |
//! | 1 | `(m − y, x)` |
//! | 2 | `(m − x, m − y)` |
//! | 3 | `(y, m − x)` |
//! ```
//!
//! ### Image buffer and write priority
//!
//! Source art and destination are packed four bits per dot. An 8×8 cell
//! uses 32 bytes, four consecutive bytes per row. Cells within each
//! column have consecutive addresses. For a plane with `C` cells per
//! column and coordinates `x,y`, use byte offset
//! `32 × (floor(x/8) × C + floor(y/8)) + 4 × (y mod 8) + floor((x mod 8)/2)`.
//! The even dot selects the upper nibble. The odd dot selects the lower
//! nibble. \[G1, G6]
//!
//! For source art, use the transformed coordinates, the stamp art base and
//! `C = stamp_side/8`. For output dot `d` on line `r`, use
//! `x = DOT + d`, `y = LINE + r`, and `C = V-cell + 1`. Add the result
//! to the image base and wrap the physical address to 18 bits. A line
//! beyond the configured column capacity therefore spills linearly into
//! the following cells and can overlap the next destination column.
//! The capacity sets the address stride and does not clip the operation
//! to `8C` lines. Sega's offset example advises leaving room for this
//! spill. Preserve nibbles outside the H × V rectangle at the start and
//! end of each partial destination word. There is no separate clear
//! before rendering. \[G1, G6]
//!
//! Priority bits PM1:PM0 in the gate-array memory mode register control
//! this mask per addressed nibble. A normal sub-CPU write in 2M mode
//! uses ordinary RAM semantics. In 1M mode the documented CPU priority
//! effect belongs to the dot-image aperture, which is described in the
//! gate-array spec (`crates/top-core/src/mcd/gate.rs`). \[G5]
//!
//! ```text
//! | PM | Destination nibble after the ASIC write |
//! | 0 | Source, including zero. |
//! | 1 | Source if destination was zero. Otherwise retain destination. |
//! | 2 | Source if source is nonzero. Otherwise retain destination. |
//! | 3 | Prohibited by Sega. The ASIC writers in GPGX, ares, BlastEm and PicoDrive keep the destination nibble. The 1M CPU dot-image aperture is a different path: the gate-array spec (`crates/top-core/src/mcd/gate.rs`) records ares dropping that CPU write and jgenesis storing it. Neither result is a hardware measurement. |
//! ```
//!
//! ### Job lifetime, arbitration and interrupt
//!
//! In the documented 2M sequence, the sub-CPU owns Word RAM, initializes
//! the configuration and writes TVBA. GRON identifies an in-progress job.
//! Fetch the vector for a line, resolve each dot through the map and art,
//! and write the destination. V-dot counts down as the job advances. A
//! completion interrupt is level 1 on the sub-CPU and the engine returns
//! to idle. Sega ties completion to the final dot write. The translated
//! developer bulletin also warns that the V count can reach zero during
//! the last line. A polling program can use GRON to distinguish busy
//! from complete. Precise V decrement, GRON deassertion and IRQ timestamps
//! relative to the last physical RAM write are unsettled. \[G1, G7, G13]
//!
//! The gate-array level-1 enable is bit 1 of the sub interrupt mask.
//! GPGX and `MiSTer` latch a level-1 request only if enabled at completion
//! and clear pending level 1 when masked or acknowledged. Treat those
//! as comparison semantics for pending-state tests. Test masked finish,
//! mask then unmask before acknowledgment, and reset with pending IRQ.
//! The main CPU has no direct completion interrupt or graphics-register
//! window. It can observe status reported by sub-CPU software and use its
//! normal RAM access path when granted ownership. \[G7, G10, G13]
//!
//! The corrected console probe in GPGX prior discussion shows a slow operation
//! when 2M RAM is repeatedly handed back to the main CPU. GPGX stalls the
//! ASIC while main owns that memory and resumes with the job still active.
//! The hardware result supports ownership-gated progress. It leaves
//! handoff phase, in-flight reads and writes, partial-word preservation, and
//! the effect of moving to 1M unresolved. GPGX also shows a case of corrupt
//! main-side reads when sub owns Word RAM. Keep denied CPU transactions
//! subject to the gate-array rules. The sub-CPU can poll registers while a
//! job runs. Shared Word RAM access timing depends on bus grants. \[G8,
//! G10, G13]
//!
//! In the non-strict 2M model, an idle TVBA write with positive H and V
//! starts a job even if Main still owns Word RAM. Set GRON and retain the
//! trace base. Withhold the first vector fetch until Sub owns 2M, just as
//! for a job suspended between beats. Start arbitration at the handoff,
//! without credit for time spent waiting. V and the destination stay
//! unchanged during the wait and IRQ1 still requires completion. This
//! follows the GPGX start and ownership gates (`single-source`, G10 and
//! “Starting and stopping” below). G8 measures a handoff during conversion.
//! The initial latch timing remains `unknown` \[G13]. Strict execution stops
//! on a Main-owned start. A start in 1M remains unsupported in both modes.
//!
//! A trace from the Krikzz/MiSTer research shows destination writes in
//! groups of four dots, with bus activity for both graphics and sub-CPU.
//! For a scheduled implementation, preserve vector-read progress,
//! current coordinates, fetched map/art data, the pending destination
//! word and mask, and the remaining lines. Deliver reads and writes
//! at their emulated bus events so a CPU or DMA agent sees intermediate
//! memory state and a restore can resume mid-line. Source, trace and
//! destination regions can alias the same backing RAM. Exact behaviour
//! when a write changes a still-pending read remains open. \[G6, G8, G13]
//!
//! ### Cycle budget
//!
//! Sega gives a graphics-operation budget in 80 ns sub-CPU clocks on
//! p. 53. The visible minimum is V times
//! `13 − 2×(3 AND offset) − 9×((H + offset − 1) SHR 2)`. Both variable
//! terms are minus signs on the page. A literal reading at H=256, V=192
//! and offset=0 is `192 × (13 − 567) = −106,368`, which is not a usable
//! clock count. The positive form
//! `V × (13 + 9 × floor((H − 1)/4))` for zero offset is an inference,
//! not a transcription. At that inferred form the same point is 111,360
//! clocks (8.9088 ms) before refresh and 113,100 clocks (9.048 ms) after
//! the printed refresh term. Sega's maximum budget adds three clocks per
//! sub-CPU 2M access and per DMA 2M access, plus
//! `3 × floor((minimum + CPU clocks + DMA clocks)/192)` for refresh.
//! The 80 ns unit, the ×3 access terms and the /192 refresh term are on
//! the page. The budget gives no refresh phase or bus grant policy. \[G14]
//!
//! Use Mega CD ticks for scheduling. One sub-CPU clock is 80 ns or four nominal
//! 50 MHz master ticks. Krikzz's trace notes record four vector word
//! reads, stamp and dot reads, and a destination read-modify-write per
//! four-dot group. `MiSTer`'s accompanying capture shows the graphics and
//! sub-CPU accesses on the Word RAM buses. GPGX interprets the nominal
//! uncontended access as 3 sub clocks (240 ns). The factor of 4 in front
//! of that 3 at the cited line is GPGX's cycle unit, four counts per sub
//! clock. The same unit makes one PCM frame `384 × 4` counts in that
//! core's PCM file. It is not 12 sub clocks per access. Its comments describe
//! possible extra delays of 1–3 sub clocks from refresh or same-bank
//! CPU accesses. In the archived capture, successive
//! WR0 /RAS falling edges in one repeating run are 24 capture ticks apart
//! (near ticks 176, 200, 224 and 248). Nearby consecutive sub-CPU bus cycles
//! in the same trace are 32 capture ticks apart. Taking those to be
//! four-clock zero-wait CPU cycles gives the inferred three-clock spacing
//! for that run. The capture does not establish a universal arbitration
//! timetable. \[G8–G9,
//! G13]
//!
//! The captured bus sequence and GPGX's interpretation give this
//! **comparison budget** for positive width and height, with no wait
//! penalty. It is a reference test expectation. Its slope differs from the Sega budget transcription.
//!
//! ```text
//! | Item | Comparison cost in sub clocks |
//! | Four trace words for each line | `4 × 3 = 12` |
//! | Map and art fetch per dot | `2 × 3 = 6` |
//! | Destination word for a group of 1–4 dots | `3` |
//! | Line of H dots at horizontal offset DOT | `3 × (4 + 2H + ceil((H + (DOT mod 4))/4))` |
//! | V lines, same width and alignment | `V × line_cost` |
//! ```
//!
//! The line time scales with H at two reads per dot plus one destination
//! operation per crossed four-dot group. The job time scales linearly
//! with V in this comparison. At H=256, V=192, DOT=0 it gives 1,740 sub
//! clocks per line, 334,080 sub clocks or 1,336,320 master ticks per job
//! (26.7264 ms). Initial and final overhead, whether color zero shortcuts
//! memory beats, offsets within a destination word and bus penalties have
//! unresolved timing. The budget intentionally excludes zero dimensions.
//! \[G8–G9, G13]
//!
//! ### Reset
//!
//! At power-on, the manual gives `$0000` for words `$FF8058` through
//! `$FF8064` and for the interrupt mask. This makes GRON idle with
//! V-cell encoding zero (one cell). It leaves TVBA's initial word
//! unspecified. Sega separately says that gate-array initialization
//! resets the rotation block. Verify the effect of a main-controlled
//! sub-CPU reset and a peripheral reset on an in-flight operation and
//! its pending interrupt. Preserve Word RAM as governed by the
//! gate-array contract. \[G11, G13]
//!
//!
//! ## Claims, citations and confidence
//!
//! Manual citations use printed pages.
//!
//! ```text
//! | Key | Claim scope | Citation | Confidence |
//! | G1 | Registers, basic map and image geometry, trace format, completion | Sega Mega-CD Hardware Manual v1.0 <https://segaretro.org/images/5/51/Mega-CD_Hardware_Manual.pdf>, §3-8 pp. 35–54 | `official` |
//! | G2 | Four effective map masks | Same manual pp. 35–36, 48–51; ref: GPGX@2499cd3e:core/cd_hw/gfx.c:604–644; ref: jgenesis@c00da91e:backend/segacd-core/src/graphics.rs:424–448 | `consensus` for effective masks and geometry |
//! | G3 | 24-bit trace arithmetic including overflow, fetch-before-step and wrap | Sega hardware manual pp. 39–41; ref: BlastEm@1935a96634f8:cd_graphics.c:12–55,184–205; ref: MiSTer@a3a3da81:rtl/MCD/ASIC.vhd:2003–2055,2167–2168; ref: jgenesis@c00da91e:backend/segacd-core/src/graphics/fixedpoint.rs:3–36 | `consensus` for accumulator arithmetic. The unnamed delta methods are U-0234 |
//! | G4 | Stamp art addressing and rotation transform | Sega hardware manual pp. 36–37, 42, 48–51; ref: GPGX@2499cd3e:core/cd_hw/gfx.c:375–412,507–563; ref: BlastEm@1935a96634f8:cd_graphics.c:56–104; ref: MiSTer@a3a3da81:rtl/MCD/ASIC.vhd:2103–2157; ref: ares@1875ec6ec4:ares/md/mcd/gpu.cpp:35–73 | `official` for entry fields and packing, `consensus` for the flip-then-rotate table below, `single-source` for the jgenesis swap and the MiSTer stamp-zero test |
//! | G5 | Priority in 2M and 1M layouts | Sega hardware manual pp. 22–23, 54; reserved-mode comparison in ref: GPGX@2499cd3e:core/cd_hw/gfx.c:359–371 and ref: ares@1875ec6ec4:ares/md/mcd/gpu.cpp:86–93 | `official` for modes 0–2 and prohibited mode 3, `single-source` per implementation for mode 3 result |
//! | G6 | Image buffer packing, column capacity, offsets and unaffected edge nibbles | Sega hardware manual pp. 37–38, 41, 52–54; ref: GPGX@2499cd3e:core/cd_hw/gfx.c:567–595,646–653,738–745; ref: MiSTer@a3a3da81:rtl/MCD/ASIC.vhd:2160–2213 | `official` for format and spill, `consensus` for 18-bit destination space |
//! | G7 | GRON, V count and level-1 IRQ | Sega hardware manual pp. 19–21, 30, 35, 39, 41 and Sega technical bulletins <https://segaretro.org/images/2/2e/Sega-CD_Technical_Bulletins.pdf>, translated rotation/reduction notes p. 8 | `official` |
//! | G8 | Physical bus access examples and handoff slowdown | Krikzz lab trace notes <https://github.com/krikzz/MEGA-PRO/blob/20c883bc043da2cfed0a5c3a1c93275140283504/mcd-verificator/notes/asic-render.txt>; MiSTer graphics + sub-CPU Word RAM capture <https://github.com/MiSTer-devel/MegaCD_MiSTer/blob/a3a3da81d04b22533def34f26eb9d748be9d2d0c/docs/mcd%20logs/graphics_operations_and_68k_wordram_access.jpg>; corrected ownership probe <https://github.com/ekeeke/Genesis-Plus-GX/issues/461#issuecomment-1268231406> | `hw-measured` for those specific runs |
//! | G9 | GPGX time model and bus-cost interpretation | ref: GPGX@2499cd3e:core/cd_hw/gfx.c:658–671; hardware author reports emulator remains too fast <https://github.com/ekeeke/Genesis-Plus-GX/issues/461#issuecomment-1272490220> | `single-source` for the timing model |
//! | G10 | Start, handoff approximation and pending IRQ handling | ref: GPGX@2499cd3e:core/cd_hw/gfx.c:603–672,674–753; ref: GPGX@2499cd3e:core/cd_hw/scd.c:1481–1488,1550–1556,2366–2380; ref: MiSTer@a3a3da81:rtl/MCD/ASIC.vhd:1992–2002,2215–2219 | `single-source` per comparison model |
//! | G11 | Cold initialization and reset scope | Sega hardware manual pp. 21–22, 56–57; ref: ares@1875ec6ec4:ares/md/mcd/gpu.cpp:117–126; ref: jgenesis@c00da91e:backend/segacd-core/src/graphics.rs:142–157; ref: MiSTer@a3a3da81:rtl/MCD/ASIC.vhd:789–805,1985–2002 | `official` for specified power-on values and gate-array initialization, `unknown` for individual reset-edge effects |
//! | G12 | TVBA behaves as a live pointer in the hardware lab probe account | ref: Krikzz@20c883bc:mcd-verificator/src/asic.c:9–16,120–145 | `single-source` |
//! | G13 | Exact timing, latching, start during busy, zero sizes, unsupported register access | U-0021; U-0024 for refresh phase | `unknown` |
//! | G14 | Printed 80 ns clock, CPU/DMA and refresh budget, and the p. 53 minimum expression | Sega hardware manual p. 53, graphics operation time figure <https://segaretro.org/images/5/51/Mega-CD_Hardware_Manual.pdf#page=60> | `official` for the 80 ns unit, the ×3 access terms, the /192 refresh term, and the visible minus signs. The positive reconstruction is an inference. Measured applicability is U-0021 |
//! ```
//!
//!
//! ## Divergences
//!
//! - **Nominal timing and visibility.** GPGX clocks lines using the formula
//!   above. jgenesis estimates `3V × (4 + 2H + floor(H/4))` sub clocks
//!   and writes the image on the first processing tick. ares uses a
//!   period proportional to `5H` for each line. `BlastEm` advances through
//!   individual fetches and writes and separately estimates GRON/IRQ using
//!   `V × (13 + 2DOT + 9 × (H + DOT − 1))` sub clocks. `BlastEm`'s
//!   transcription drops both the AND and SHR terms visible on p. 53.
//!   Compare aligned and unaligned runs against the Sega and GPGX
//!   slopes before assigning a deadline. \[G8–G9, G13–G14] Ref: jgenesis@c00da91e:backend/segacd-core/src/graphics.rs:272–328;
//!   ref: ares@1875ec6ec4:ares/md/mcd/gpu.cpp:3–16,101–114;
//!   ref: `BlastEm@1935a96634f8:cd_graphics.c:175–249,311–351`.
//! - **Rotation handedness.** GPGX, ares, `BlastEm` and `MiSTer` use the given
//!   source-coordinate transform, with code 1 mapping `(x,y)` to
//!   `(m−y,x)`. jgenesis swaps the code 1 and 3 sample mappings.
//!   Sega labels them 90° and 270°. Use an asymmetric stamp to establish
//!   the actual orientation and flip order. \[G4] Ref: ares@1875ec6ec4:
//!   ares/md/mcd/gpu.cpp:64–82; ref: jgenesis@c00da91e:
//!   backend/segacd-core/src/graphics.rs:503–519.
//! - **Stamp zero and 32×32 low bits.** GPGX, ares, `BlastEm` and jgenesis
//!   test the index after masking in 32×32 mode. Current `MiSTer` HDL tests
//!   the original eleven bits for zero while dropping the two low bits for
//!   the art address. Entries 1–3 can distinguish these rules. \[G4] Ref:
//!   ares@1875ec6ec4:ares/md/mcd/gpu.cpp:35–70; ref:
//!   MiSTer@a3a3da81:rtl/MCD/ASIC.vhd:2024–2025,2132–2157;
//!   ref: jgenesis@c00da91e:backend/segacd-core/src/graphics.rs:478–501.
//! - **Active registers.** Sega marks TVBA write-only. Krikzz's lab
//!   describes the live pointer and `BlastEm` increments the visible TVBA
//!   word on line progress. `MiSTer` reads a stored base and keeps an
//!   internal cursor. ares reads a base and jgenesis returns zero for
//!   the TVBA address. Map-base readback is also disputed. Sega prints
//!   mode-specific masks. ares readback always clears register bits 6:0
//!   and returns bits 15:7 from the stored base, for every size. jgenesis
//!   keeps the stored base readable for all sizes. \[G1–G2, G12–G13] Ref:
//!   `BlastEm@1935a96634f8:cd_graphics.c:162–166`; ref:
//!   MiSTer@a3a3da81:rtl/MCD/ASIC.vhd:1076,1189–1191,2029–2055;
//!   ref: ares@1875ec6ec4:ares/md/mcd/io-internal.cpp:135–177;
//!   ref: jgenesis@c00da91e:backend/segacd-core/src/graphics.rs:160–196.
//! - **Byte writes.** Sega's p. 21 table permits byte access at
//!   `$FF8058`, `$FF805C` and `$FF8060`. The documented controls in
//!   those registers occupy their low bytes. jgenesis duplicates a byte
//!   onto both data lanes for word-only registers. `MiSTer` honors
//!   separate strobes for map base, image base and H, and uses the
//!   bus word for V and TVBA. Exact lane behaviour needs a probe.
//!   \[G1, G11, G13] Ref: jgenesis@c00da91e:backend/segacd-core/src/graphics.rs:200–237;
//!   ref: MiSTer@a3a3da81:rtl/MCD/ASIC.vhd:1036–1077.
//! - **Starting and stopping.** `BlastEm` ignores a start while busy.
//!   GPGX and jgenesis restart. ares rejects a start in 1M mode, while
//!   the GPGX update code only halts in 2M when main owns Word RAM. jgenesis
//!   defers actual V count changes until completion. ares decrements a
//!   narrow V count on each line and can wrap if it starts at zero.
//!   Neither H=0 nor V=0 has a confirmed generic completion or IRQ rule.
//!   \[G7, G10, G13] Ref: `BlastEm@1935a96634f8:cd_graphics.c:335–352`; ref:
//!   `GPGX@2499cd3e:core/cd_hw/gfx.c:604–671,674–709`; ref:
//!   jgenesis@c00da91e:backend/segacd-core/src/graphics.rs:272–328; ref:
//!   ares@1875ec6ec4:ares/md/mcd/gpu.cpp:3–16,101–114.
//!
//!
//! ## Test plan
//!
//! ```text
//! | Coverage | Test and observable |
//! | Existing ownership baseline | Historical mcd-verificator WORD RAM test <https://github.com/krikzz/MEGA-PRO/blob/20c883bc043da2cfed0a5c3a1c93275140283504/mcd-verificator/src/test_std.c#L352> covers CPU Word RAM behaviour. The developer ASIC harness <https://github.com/krikzz/MEGA-PRO/blob/20c883bc043da2cfed0a5c3a1c93275140283504/mcd-verificator/src/asic.c#L69-L178> can vary geometry and count GRON polls. The default entry <https://github.com/krikzz/MEGA-PRO/blob/20c883bc043da2cfed0a5c3a1c93275140283504/mcd-verificator/src/main.c#L24-L47> leaves it disabled. Use the corrected ownership probe from G8 as qualitative hardware evidence. |
//! | Address masks, art and priority | New self-checking Mode 1 test. Use distinct map entries in all four SMS/STS modes, asymmetric art cells, rotations and flips, zero and nonzero input against zero and nonzero destination for each PM, and widths 1–9 at all DOT/LINE offsets. Verify the untouched nibbles and hand off the buffer for a CRC. |
//! | Fixed-point and buffer wrapping | New trace-vector battery. Sweep fractional start and signed deltas near 0, −1, 255/256, 4095/4096 and the 24-bit wrap. Compare repeat/off, reverse steps, row overlap, RAM wrap and trace/destination aliasing. Make observable bus writes during the run to distinguish latched from live reads. |
//! | Throughput and completion | New PRG-RAM-resident sub-CPU harness. Sweep H and V, all offsets and each priority mode, and include H=0, V=0, aligned/clipped and blank/out-of-map sources. Timestamp start, destination writes, V-dot changes, GRON and IRQ on a logic analyser. Use a free-running gate-array counter for a coarse portable result and calibrate its scale against the sub clock. |
//! | Arbitration and visibility | Phase-sweep sub CPU access, CDC DMA, main-CPU ownership return and VDP DMA against vector reads, map/art reads and partial-word commits. Measure refresh and same-bank stalls, denied CPU accesses and ranges of visible intermediate pixels. Check no skipped or repeated writes on snapshot/resume. |
//! | End-to-end smoke | Test ROM census §3 and §6 lists RaycastDemo as a render smoke test. Compare output captured on hardware. It supplies no lockstep timing golden. |
//! ```
//!
//!
//! # Known unknowns
//!
//! - U-0233 — graphics register latches: byte lanes, TVBA readback, zero sizes, restart while busy, V/GRON/IRQ ordering.
//! - U-0234 — stamp sampling edges: rotation handedness, stamp numbers 1-3 in 32x32 mode, ASIC priority 3, signed-map boundary, aliasing, unnamed delta methods.
//! - U-0021 — gate-array/Word RAM ASIC timing for the cycle budget; U-0024 — refresh phase.
//!
//! # References
//!
//! 1. **G1** — [Sega Mega-CD Hardware Manual v1.0](https://segaretro.org/images/5/51/Mega-CD_Hardware_Manual.pdf), §3-8 pp. 35-54. Registers, map/image geometry, trace format, completion; `official`.
//! 2. **G2** — Hardware manual pp. 35-36, 48-51; GPGX `gfx.c:604-644` at `2499cd3e`; jgenesis `graphics.rs:424-448` at `c00da91e`. Effective map masks; `consensus`.
//! 3. **G3** — Hardware manual pp. 39-41; `BlastEm` `cd_graphics.c:12-55,184-205` at `1935a96634f8`; `MiSTer` `ASIC.vhd:2003-2055,2167-2168` at `a3a3da81`; jgenesis `fixedpoint.rs:3-36`. 24-bit accumulator arithmetic `consensus`; delta methods U-0234.
//! 4. **G4** — Hardware manual pp. 36-37, 42, 48-51; GPGX `gfx.c:375-412,507-563`; `BlastEm` `cd_graphics.c:56-104`; `MiSTer` `ASIC.vhd:2103-2157`; ares `gpu.cpp:35-73` at `1875ec6ec4`. Entry fields/packing `official`; flip-then-rotate `consensus`.
//! 5. **G5** — Hardware manual pp. 22-23, 54; GPGX `gfx.c:359-371`, ares `gpu.cpp:86-93`. Priority modes 0-2 `official`, mode 3 prohibited; mode-3 result `single-source` per implementation.
//! 6. **G6** — Hardware manual pp. 37-38, 41, 52-54; GPGX `gfx.c:567-595,646-653,738-745`; `MiSTer` `ASIC.vhd:2160-2213`. Image packing, spill, edge nibbles `official`; 18-bit destination `consensus`.
//! 7. **G7** — Hardware manual pp. 19-21, 30, 35, 39, 41; [Sega technical bulletins](https://segaretro.org/images/2/2e/Sega-CD_Technical_Bulletins.pdf), translated rotation notes p. 8. GRON, V count, IRQ1; `official`.
//! 8. **G8** — [Krikzz lab trace notes](https://github.com/krikzz/MEGA-PRO/blob/20c883bc043da2cfed0a5c3a1c93275140283504/mcd-verificator/notes/asic-render.txt); [MiSTer graphics + sub-CPU Word RAM capture](https://github.com/MiSTer-devel/MegaCD_MiSTer/blob/a3a3da81d04b22533def34f26eb9d748be9d2d0c/docs/mcd%20logs/graphics_operations_and_68k_wordram_access.jpg); corrected ownership probe (GPGX issue 461). `hw-measured` for those runs.
//! 9. **G9** — GPGX `gfx.c:658-671` at `2499cd3e`; hardware-author report (issue 461). Timing model `single-source`.
//! 10. **G10** — GPGX `gfx.c:603-672,674-753`, `scd.c:1481-1488,1550-1556,2366-2380`; `MiSTer` `ASIC.vhd:1992-2002,2215-2219`. Start/handoff/pending-IRQ comparison semantics; `single-source` each.
//! 11. **G11** — Hardware manual pp. 21-22, 56-57; ares `gpu.cpp:117-126`; jgenesis `graphics.rs:142-157`; `MiSTer` `ASIC.vhd:789-805,1985-2002`. Power-on values `official`; reset-edge effects `unknown`.
//! 12. **G12** — mcd-verificator `asic.c:9-16,120-145` at `20c883bc`: TVBA live-pointer lab account; `single-source`.
//! 13. **G13** — exact timing/latching/start/zero-size edges: U-0021, U-0024; `unknown`.
//! 14. **G14** — [Hardware manual p. 53 graphics-operation-time figure](https://segaretro.org/images/5/51/Mega-CD_Hardware_Manual.pdf#page=60): 80 ns unit, x3 access terms, /192 refresh term `official`; the positive minimum reconstruction is an inference (visible minus signs quoted in the notes).
use super::{CLOCK, CdPlayView, WordRamProfile, cd, gate::Unknown};
use crate::{Composition, Exec, Execution};
use core::num::NonZeroU64;
use top_bus::{CycleReq, Observer as _, Size};
use top_state::{MemBlock, pod_enum, pod_struct};
use top_time::{DomainTimebase, Time, Timebase};

pub(super) const MASTER: u8 = 5;
const MASK: u32 = 0x3ffff;
// G8/G9 comparison budget, three Sub clocks per Word RAM operation.
const BEAT: u64 = 12;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Phase {
    #[default]
    Vector,
    Map,
    Art,
    Store,
}
pod_enum!(Phase: u8 { Vector = 0, Map = 1, Art = 2, Store = 3 });

#[derive(Clone, Copy, Default)]
struct Job {
    next: u64,
    granted: bool,
    phase: Phase,
    trace: u32,
    vector_word: u8,
    vector: [u16; 4],
    x: u32,
    y: u32,
    map: u16,
    dot: u16,
    row: u16,
    packed: u16,
    mask: u16,
}
pod_struct!(Job {
    1 => next: u64, 2 => granted: bool, 3 => phase: Phase, 4 => trace: u32 => 0..0x40000,
    5 => vector_word: u8 => 0..4, 6 => vector: [u16;4], 7 => x: u32 => 0..0x0100_0000,
    8 => y: u32 => 0..0x0100_0000, 9 => map: u16, 10 => dot: u16 => 0..512,
    11 => row: u16 => 0..255, 12 => packed: u16, 13 => mask: u16,
});

#[derive(Clone, Copy)]
pub(super) struct Graphics {
    size: u16,
    map_base: u16,
    cells: u16,
    image_base: u16,
    offset: u16,
    width: u16,
    remaining: u16,
    job: Option<Job>,
}
pod_struct!(Graphics {
    1 => size: u16 => 0..8, 2 => map_base: u16, 3 => cells: u16 => 0..32,
    4 => image_base: u16, 5 => offset: u16 => 0..64, 6 => width: u16 => 0..512,
    7 => remaining: u16 => 0..256, 8 => job: Option<Job>,
});

pub(super) struct Effect {
    pub address: Option<u32>,
    pub stored: Option<u16>,
    pub sampled: u16,
    pub dot: bool,
    pub finished: bool,
}

impl Graphics {
    pub const POWER: Self = Self {
        size: 0,
        map_base: 0,
        cells: 0,
        image_base: 0,
        offset: 0,
        width: 0,
        remaining: 0,
        job: None,
    };

    pub const fn active(self) -> bool {
        self.job.is_some()
    }

    pub fn deadline(self, owns_2m: bool, profile: WordRamProfile) -> Option<u64> {
        let job = self.job?;
        if job.granted {
            Some(job.next)
        } else {
            owns_2m.then(|| profile.select(job.next))
        }
    }

    pub fn occupied_until(self) -> Option<u64> {
        self.job.filter(|j| j.granted).map(|j| j.next)
    }

    pub fn release(&mut self, edge: u64) {
        if let Some(job) = &mut self.job
            && !job.granted
        {
            job.next = job.next.max(edge);
        }
    }

    pub fn valid(self) -> bool {
        self.image_base.trailing_zeros() >= 3
            && self.job.is_none_or(|j| {
                (!j.granted || j.next >= BEAT)
                    && self.width != 0
                    && self.remaining != 0
                    && j.row + self.remaining <= 255
                    && j.trace.trailing_zeros() >= 3
                    && self.shape_valid(j)
            })
    }

    fn shape_valid(self, j: Job) -> bool {
        let x = self.offset % 8 + j.dot;
        let pixels = match j.phase {
            Phase::Vector if j.dot == 0 => 0,
            Phase::Map | Phase::Art if j.dot < self.width && j.vector_word == 0 => j.dot.min(x % 4),
            Phase::Store if j.dot < self.width && j.vector_word == 0 => (j.dot + 1).min(x % 4 + 1),
            _ => return false,
        };
        let end = if j.phase == Phase::Store {
            x % 4 + 1
        } else {
            x % 4
        };
        let mask = (end - pixels..end).fold(0, |mask, nibble| mask | (15 << (12 - 4 * nibble)));
        j.mask == mask && j.packed & !mask == 0
    }

    pub fn register(
        &mut self,
        offset: u32,
        req: &CycleReq,
        edge: u64,
        can_start: bool,
        strict: bool,
    ) -> Result<u16, Unknown> {
        if !req.kind.is_write() {
            // V decrements at an unsettled point within each line, and the
            // G7 bulletin warns that it can read 0 during the last one.
            if strict && (matches!(offset, 0x5a | 0x66) || offset == 0x64 && self.active()) {
                return Err(Unknown::GraphicsLatches);
            }
            return Ok(match offset {
                0x58 => self.size | (u16::from(self.active()) << 15),
                0x5a => self.map_base & self.map_mask(),
                0x5c => self.cells,
                0x5e => self.image_base,
                0x60 => self.offset,
                0x62 => self.width,
                0x64 => self.remaining,
                _ => 0, // TVBA is write-only in G1.
            });
        }
        let [_, _, hi, lo] = req.data.to_be_bytes();
        let value = u16::from_be_bytes([hi, lo]);
        if req.size != Size::Word {
            if !matches!(offset, 0x58 | 0x5c | 0x60) {
                return Err(Unknown::GraphicsLatches);
            }
            if !req.strobes().1 {
                return Ok(0);
            }
        }
        if self.active() {
            // No in-flight register latch or re-trigger rule is established.
            return Err(Unknown::GraphicsLatches);
        }
        match offset {
            0x58 => self.size = value & 7,
            0x5a => self.map_base = value,
            0x5c => self.cells = value & 31,
            0x5e => self.image_base = value & 0xfff8,
            0x60 => self.offset = value & 63,
            0x62 => self.width = value & 511,
            0x64 => self.remaining = value & 255,
            0x66 => {
                if self.width == 0 || self.remaining == 0 {
                    return Err(Unknown::GraphicsLatches);
                }
                if !can_start {
                    return Err(Unknown::WordRam);
                }
                self.job = Some(Job {
                    next: edge,
                    trace: u32::from(value & 0xfffe) * 4,
                    ..Job::default()
                });
            }
            _ => unreachable!("stamp register decode"),
        }
        Ok(0)
    }

    pub fn grant(
        &mut self,
        edge: u64,
        holder_end: Option<u64>,
        strict: bool,
    ) -> Result<(), Unknown> {
        let job = self.job.as_mut().expect("pending stamp beat");
        if strict && holder_end.is_some() {
            return Err(Unknown::WordRam);
        }
        if strict && job.next != edge {
            return Err(Unknown::Refresh);
        }
        if let Some(end) = holder_end {
            job.next = end;
        } else {
            job.granted = true;
            job.next = edge.saturating_add(BEAT);
        }
        Ok(())
    }

    pub(super) fn effect_diagnostic(
        &mut self,
        ram: &mut MemBlock,
        pm: u8,
        strict: bool,
        diagnostics: &mut crate::diagnostics::Ring,
    ) -> Result<Effect, Unknown> {
        let first = diagnostics.enabled()
            && self
                .job
                .is_some_and(|j| j.row == 0 && j.phase == Phase::Vector && j.vector_word == 0);
        let effect = self.effect(ram, pm, strict)?;
        if first {
            diagnostics.push(crate::DiagnosticEvent::Stamp { active: true });
        }
        if effect.finished {
            diagnostics.push(crate::DiagnosticEvent::Stamp { active: false });
        }
        Ok(effect)
    }

    /// The operation that owns the next beat, when that beat is its first
    /// vector read (`false`) or can be its last write (`true`).
    fn boundary(self) -> Option<bool> {
        let job = self.job?;
        if job.phase == Phase::Vector && job.vector_word == 0 && job.row == 0 {
            Some(false)
        } else {
            (job.phase == Phase::Store && self.remaining == 1 && job.dot + 1 == self.width)
                .then_some(true)
        }
    }

    /// Presentation record of the operation, taken before its boundary beat.
    fn observed_job(
        self,
        finished: bool,
        priority: u8,
        word_ram: &[u8],
    ) -> top_bus::av::md_layers::StampJob<'_> {
        let (row, trace) = self.job.map_or((0, 0), |j| (j.row, j.trace));
        top_bus::av::md_layers::StampJob {
            finished,
            size: self.size,
            map: u32::from(self.map_base & self.map_mask()) * 4,
            image: u32::from(self.image_base) * 4,
            cells: self.cells + 1,
            offset: [self.offset % 8, self.offset / 8],
            width: self.width,
            lines: row + self.remaining,
            trace: trace.wrapping_sub(u32::from(row) * 8) & MASK,
            priority,
            word_ram,
        }
    }

    #[allow(clippy::too_many_lines)] // One transition per stamp sequencer phase.
    pub fn effect(&mut self, ram: &mut MemBlock, pm: u8, strict: bool) -> Result<Effect, Unknown> {
        let mut job = self.job.expect("granted stamp beat");
        let address = self.address(job);
        let sampled = address.map_or(0, |addr| {
            let at = (addr & !1) as usize;
            u16::from_be_bytes([ram.bytes()[at], ram.bytes()[at + 1]])
        });
        let mut result = Effect {
            address: address.map(|a| a & !1),
            sampled,
            stored: None,
            dot: false,
            finished: false,
        };
        if strict && job.phase != Phase::Store && address.is_some_and(|a| self.written(job, a)) {
            return Err(Unknown::StampSample);
        }
        job.granted = false;
        match job.phase {
            Phase::Vector => {
                job.vector[usize::from(job.vector_word)] = sampled;
                job.vector_word = (job.vector_word + 1) % 4;
                if job.vector_word == 0 {
                    job.x = u32::from(job.vector[0]) << 8;
                    job.y = u32::from(job.vector[1]) << 8;
                    job.phase = Phase::Map;
                }
            }
            Phase::Map => {
                job.map = sampled;
                job.phase = Phase::Art;
            }
            Phase::Art => {
                if strict && self.size & 2 != 0 && matches!(job.map & 0x7ff, 1..=3) {
                    return Err(Unknown::StampSample);
                }
                let colour = address.map_or(0, |addr| {
                    let shift = 12 - 4 * ((addr & 1) * 2 + self.art_coords(job).0 % 2);
                    sampled >> shift & 15
                });
                let x = self.offset % 8 + job.dot;
                let shift = 12 - 4 * (x % 4);
                job.packed |= colour << shift;
                job.mask |= 15 << shift;
                job.x = step(job.x, job.vector[2]);
                job.y = step(job.y, job.vector[3]);
                result.dot = true;
                if x % 4 == 3 || job.dot + 1 == self.width {
                    job.phase = Phase::Store;
                } else {
                    job.dot += 1;
                    job.phase = Phase::Map;
                }
            }
            Phase::Store => {
                if strict && pm == 3 {
                    return Err(Unknown::StampSample);
                }
                let last = job.dot + 1 == self.width;
                if strict && last && self.remaining == 1 {
                    return Err(Unknown::GraphicsLatches);
                }
                let mut mask = job.mask;
                for shift in [0, 4, 8, 12] {
                    let nibble = 15 << shift;
                    if pm == 1 && sampled & nibble != 0
                        || pm == 2 && job.packed & nibble == 0
                        || pm == 3
                    {
                        mask &= !nibble;
                    }
                }
                let value = sampled & !mask | job.packed & mask;
                assert!(ram.set16(address.unwrap() as usize, value));
                result.stored = Some(value);
                job.mask = 0;
                job.packed = 0;
                if last {
                    self.remaining -= 1;
                    result.finished = self.remaining == 0;
                    job.trace = (job.trace + 8) & MASK;
                    job.row += 1;
                    job.dot = 0;
                    job.phase = Phase::Vector;
                } else {
                    job.dot += 1;
                    job.phase = Phase::Map;
                }
            }
        }
        self.job = (!result.finished).then_some(job);
        Ok(result)
    }

    const fn map_mask(self) -> u16 {
        [0xff80, 0xffe0, 0x8000, 0xe000][(self.size >> 1) as usize]
    }

    fn side(self) -> u32 {
        if self.size & 2 == 0 { 16 } else { 32 }
    }

    fn art_coords(self, j: Job) -> (u32, u32) {
        let m = self.side() - 1;
        let mut x = j.x >> 11 & m;
        let y = j.y >> 11 & m;
        if j.map & 0x8000 != 0 {
            x = m - x;
        }
        match (j.map >> 13) & 3 {
            0 => (x, y),
            1 => (m - y, x),
            2 => (m - x, m - y),
            _ => (y, m - x),
        }
    }

    fn address(self, j: Job) -> Option<u32> {
        let addr = match j.phase {
            Phase::Vector => j.trace + u32::from(j.vector_word) * 2,
            Phase::Map => {
                let side = self.side();
                let dim = if self.size & 4 == 0 { 256 } else { 4096 };
                let (x, y) = (j.x >> 11, j.y >> 11);
                if self.size & 1 == 0 && (x >= dim || y >= dim) {
                    return None;
                }
                let stamp = (y % dim / side) * (dim / side) + x % dim / side;
                u32::from(self.map_base & self.map_mask()) * 4 + 2 * stamp
            }
            Phase::Art => {
                let side = self.side();
                let number = u32::from(j.map) & if side == 16 { 0x7ff } else { 0x7fc };
                if number == 0 {
                    return None;
                }
                let (x, y) = self.art_coords(j);
                number * 128 + cell_byte(x, y, side / 8)
            }
            Phase::Store => self.image(j.dot, j.row) & !1,
        };
        Some(addr & MASK)
    }

    fn image(self, dot: u16, row: u16) -> u32 {
        u32::from(self.image_base) * 4
            + cell_byte(
                u32::from(self.offset % 8 + dot),
                u32::from(self.offset / 8 + row),
                u32::from(self.cells + 1),
            )
    }

    // Only earlier committed words matter to a live fetch. Each output row
    // writes at most two words in each 32-byte cell.
    fn written(self, j: Job, address: u32) -> bool {
        let dx = u32::from(self.offset % 8);
        let stride = 32 * u32::from(self.cells + 1);
        (0..=j.row).any(|row| {
            let width = if row < j.row {
                self.width
            } else {
                // In Map/Art, dot is the current dot. Its group is pending.
                j.dot.saturating_sub((self.offset % 8 + j.dot) % 4)
            };
            let first = self.image(0, row) & !3;
            let within = (address & !1).wrapping_sub(first) & MASK;
            let x = (within / stride) * 8 + (within % stride) * 2;
            within % stride < 4 && width != 0 && x + 3 >= dx && x < dx + u32::from(width)
        })
    }
}

fn cell_byte(x: u32, y: u32, cells: u32) -> u32 {
    32 * ((x / 8) * cells + y / 8) + 4 * (y % 8) + x % 8 / 2
}

fn step(coordinate: u32, delta: u16) -> u32 {
    coordinate.wrapping_add_signed(i32::from(i16::from_be_bytes(delta.to_be_bytes()))) & 0x00ff_ffff
}

pub(super) const OSCILLATOR: top_time::ClockDef = top_time::ClockDef {
    period: NonZeroU64::MIN,
    ..CLOCK
};

impl CdPlayView<'_> {
    pub(super) fn stamp_deadline(&self) -> Option<u64> {
        self.c
            .gate
            .graphics
            .deadline(self.c.gate.word.main_blocked(), self.config.word)
    }

    pub(super) fn stamp_start<const PAC: bool, X: Exec>(
        &mut self,
        #[allow(unused_variables)] exec: &mut Execution<'_, X>,
        time: &DomainTimebase,
        edge: u64,
    ) -> Result<(), Unknown> {
        if self.stamp_deadline() != Some(edge) || self.c.gate.graphics.occupied_until().is_some() {
            return Ok(());
        }
        let sub = &self.c.cycle;
        let sub_end = sub.pending_effect().filter(|&end| {
            end > edge
                && matches!(
                    crate::mld::sub_address::<PAC>(sub.req().addr),
                    0x80000..=0xbffff
                )
        });
        let main_end = self
            .crossings
            .iter()
            .filter(|c| self.config.boot.word_ram(c.address) && !c.word.main_blocked())
            .filter_map(|c| c.cycle.pending_effect())
            .max()
            .map(|end| time.align_up(&OSCILLATOR, Time::md(end)))
            .filter(|&end| end > edge);
        let holder = sub_end.max(main_end);
        self.c
            .gate
            .graphics
            .grant(edge, holder, self.config.strict)?;
        #[cfg(feature = "serial-measurement")]
        if X::MEASURE && holder.is_some() {
            exec.exec
                .cd_measurement(cd(edge), crate::measurement::CdWork::StampWait);
        }
        Ok(())
    }

    pub(super) fn stamp_effect<X: Exec>(
        &mut self,
        md: &crate::MdMachine,
        exec: &mut Execution<'_, X>,
        edge: u64,
    ) -> Result<(), Unknown> {
        let priority = self.c.gate.word.stamp_priority();
        let before = self.c.gate.graphics;
        let boundary = if X::Obs::MCD_STAMPS {
            before.boundary()
        } else {
            None
        };
        if boundary == Some(false)
            && let Some(obs) = exec.exec.observer()
        {
            obs.mcd_stamp(before.observed_job(false, priority, self.c.word.bytes()));
        }
        let result = self.c.gate.graphics.effect_diagnostic(
            &mut self.c.word,
            priority,
            self.config.strict,
            &mut self.c.diagnostics,
        )?;
        if boundary == Some(true)
            && let Some(obs) = exec.exec.observer()
        {
            obs.mcd_stamp(before.observed_job(true, priority, self.c.word.bytes()));
        }
        if result.finished {
            self.c.gate.stamp_done();
        }
        let mut events = exec.cd_events();
        if result.address.is_some() {
            events.device_beat(MASTER);
        }
        if events.observed()
            && let Some(addr) = result.address
        {
            let req = CycleReq {
                master: MASTER,
                kind: if result.stored.is_some() {
                    top_bus::CycleKind::Write
                } else {
                    top_bus::CycleKind::Read
                },
                addr: 0x80000 + addr,
                size: Size::Word,
                data: u32::from(result.stored.unwrap_or(0)),
                ..CycleReq::default()
            };
            super::observe::<false, _>(
                exec,
                &req,
                cd(edge),
                u32::from(result.sampled),
                crate::Md::master_rank(md, MASTER),
                None,
            );
        }
        #[cfg(feature = "serial-measurement")]
        if X::MEASURE {
            use crate::measurement::CdWork;
            if result.dot {
                exec.exec.cd_measurement(cd(edge), CdWork::StampDot);
            }
            if result.address.is_some() {
                let work = if result.stored.is_some() {
                    CdWork::StampWrite
                } else {
                    CdWork::StampRead
                };
                exec.exec.cd_measurement(cd(edge), work);
            }
        }
        Ok(())
    }
}
