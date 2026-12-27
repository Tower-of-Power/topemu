// SPDX-License-Identifier: MPL-2.0
//! MOS Technology MCS6502 / MCS6507, Ricoh RP2A03 / RP2A07, Atari 6502C SALLY and Mikey 65SC02 — NMOS and CMOS CPU profiles.
//!
//! # Used in
//!
//! Atari VCS / 2600 (6507), Famicom and NTSC NES (2A03), PAL NES (2A07),
//! Atari 5200 and 7800 (6502C SALLY) and Atari Lynx I / II (Mikey 65SC02).
//! The plain NMOS profile is the full-pin reference.
//! \[1]\[3]\[6]\[9]\[16]\[19]\[31]\[32] (official pinouts, consensus
//! high for boards).
//!
//! # Overview
//!
//! An 8-bit processor with a 16-bit program counter, little-endian words,
//! one external transfer per active clock and no isolated I/O space. The
//! 6502 generates two phases from its input clock. One VCS CPU cycle spans
//! three TIA color clocks (135 Md ticks). One Ricoh CPU cycle spans 12 NTSC
//! or 16 PAL master clocks. Boards supply time and resolve read data,
//! including undriven bits. \[1]\[3]\[6]\[9]\[16] (consensus high).
//!
//! # Register / port map
//!
//! ```text
//! Register  Bits       Read / write meaning
//! PC        15..0      next instruction-stream byte, wraps at $FFFF
//! A X Y      7..0      accumulator, X and Y index registers
//! S          7..0      stack offset, page $01, wraps within page
//! P          7..0      N V 1 B D I Z C in a stack image (see §4)
//! Address   15..0 out  logical byte address, package width below
//! Data       7..0 I/O  sampled on reads, driven on writes
//! R/W        1    out  high for read, low for write
//! SYNC       1    out  opcode fetch on full 6502
//! RDY        1    in   low holds a read
//! /HALT      1    in   SALLY only, low takes the whole cycle
//! RES IRQ    1 ea in   active low reset and maskable request
//! NMI SO     1 ea in   falling edges request NMI and set V respectively
//! $FFFA/B    low/high  NMI vector in external memory
//! $FFFC/D    low/high  reset vector
//! $FFFE/F    low/high  IRQ and BRK vector
//! ```
//!
//! Full NMOS view, no CPU-owned memory registers. \[1]\[2]\[3] (official),
//! \[7] (high for stacked P). Internal signals need not be package pins.
//!
//! # Behaviour and quirks
//!
//! ## 1. Board profiles
//!
//! ```text
//! Profile          Address  Decimal  Interrupt inputs   Hold eligibility
//! NMOS 6502        A0–15    yes      IRQ NMI SO         reads
//! Atari 6507       A0–12    yes      none               reads
//! Ricoh 2A03/2A07  A0–15    no       IRQ NMI, no SO     reads (internal RDY)
//! 6502C Sally      A0–15    yes      IRQ NMI, no SO     any cycle boundary (HALT), reads (RDY)
//! Lynx I / II      A0–15    yes      IRQ                any cycle boundary
//! ```
//!
//! On Ricoh 2A03/2A07, a DMA attempt on a write waits for the next eligible
//! read. The board rechecks **would read now** on every proposal. No CPU
//! lookahead is needed. \[12]\[19] (consensus high).
//!
//! SALLY can have even a write withheld for ANTIC (M-A52) or MARIA
//! (M-A78). Its variant below fixes the HALT phases, pins and interrupt
//! sampling. The 7800 clock details belong to #569. \[19] (interface).
//!
//! The first three share sections 3–10 with these overrides. On 6507 retain
//! all 16 bits for arithmetic, PC, stack images and page tests. Present only
//! the low 13 bits on **every** access, including dummies, JAM and reset
//! ($1FFC/$1FFD). No external SYNC, IRQ, NMI or SO. BRK, I and the remaining
//! flags still work. \[1]\[3]\[6]\[9]\[12] (official MOS, consensus high
//! for integration).
//!
//! ### 6502C SALLY variant (M-A52, M-A78)
//!
//! SALLY is Atari's custom NMOS 6502, often called the 6502C, used by
//! the 5200 and the 7800. It is not the CMOS 65C02. It adds `/HALT` (pin 35),
//! which takes a whole CPU cycle away from the processor so that a display
//! processor, ANTIC or MARIA, can use the bus. Registers, decode, cycle
//! sequences, arithmetic and interrupt entry are the NMOS rules of §§3–9
//! with the differences below. A board keeps both of its stop inputs:
//! \[31]–\[34] (official for the pins and board wiring, consensus for the
//! NMOS core).
//!
//! ```text
//! Input  Used for           Stops a write  CPU clock  CPU on the bus
//! /HALT  display DMA        yes            stopped    no, released
//! RDY    WSYNC (5200)       no             running    yes, repeats the read
//! ```
//!
//! **1. Whole-cycle ownership.** `/HALT` is sampled once per CPU cycle, at
//! the boundary where φ2 falls and φ1 rises. Low at that edge loses the whole
//! following cycle: the CPU gets no φ2, makes no transfer, releases the
//! address and data buses and presents R/W as read. Release is sampled at the
//! same edge. The first boundary that sees the pin high runs the pending
//! cycle, with its transfer, from φ1. No cycle is split and none is run
//! twice. The 400/800 builds this from a flip-flop clocked by φ1 that gates
//! the CPU's clock input, disables the address buffers and forces R/W high
//! \[31], and its manual places the bus release in the computer cycle after
//! the request. SALLY integrates the function \[33]. Altirra and Atari800
//! take whole cycles whatever their type \[34]\[35] (official for the
//! discrete circuit, consensus for SALLY; the chip's own sample point is
//! U-1900).
//!
//! In §2 terms the board withholds grant for every proposal whose cycle is
//! halted and passes the line levels to each `hold` call \[19] (project
//! contract). The CPU loses every cycle that starts with `/HALT` low, whether
//! or not the master drives the bus in that cycle. How long before its first
//! fetch the master asserts the pin, and how long after its last it releases,
//! belong to that master (S-A52-ANTIC, #569). MAME instead charges ANTIC's
//! stolen cycles as one lump per line \[36]. It has no per-cycle ownership and
//! is not followed.
//!
//! **2. Writes are deferred.** `/HALT` stops a write as it stops a read.
//! The address and byte appear once, in the first cycle that runs: never
//! early, lost or repeated. This covers stores, both writes of an RMW
//! instruction (DMA may separate them), and every stack push of JSR, PHA,
//! PHP, BRK, IRQ and NMI. Dummy reads cannot overlap DMA either. RDY keeps
//! the NMOS rule of §10: writes complete and the next read is held. Since
//! SALLY declares every proposal hold-eligible, **the board** must apply RDY
//! only when `would_read_now`; `/HALT` applies to any proposal, and wins when
//! both are low. \[31]\[33]–\[35] (official for the gated clock and R/W,
//! consensus for SALLY).
//!
//! **3. WSYNC on the 5200 is RDY, not `/HALT`.** ANTIC has two outputs on two
//! separate nets: pin 9 drives CPU `/HALT` (and GTIA), pin 15 drives CPU RDY
//! (pin 2, with a pull-up). Both the four-port and two-port boards are wired
//! this way \[32] (official). So after a WSYNC write the CPU stays clocked,
//! finishes any further writes, then repeats one read on the bus until RDY
//! rises, while DMA may still halt it. When RDY falls and rises is ANTIC's
//! contract (#450) \[33]\[34] (consensus). The 7800 wiring belongs to #569.
//!
//! **4. Interrupt sampling while halted.** The interrupt pipeline advances
//! only in cycles the CPU runs.
//!
//! - No poll, entry or vector decision happens in a halted cycle. A decision
//!   already taken from a completed cycle stands, and the instruction or
//!   entry sequence resumes where it was.
//! - **NMI.** A high-to-low transition during a hold is latched and counts as
//!   first sampled in the first cycle that runs afterwards. So an edge in a
//!   hold before an instruction's final cycle is too late for that
//!   instruction, and an edge before its penultimate cycle is taken when it
//!   retires (§9 points 2 and 3). A pulse that also ends inside the hold is
//!   still latched (U-1901). Altirra latches on assertion and counts its two
//!   cycle recognition delay in cycles not taken by `/HALT`, including RDY
//!   waits \[34] (single-source (Altirra)).
//! - **IRQ** is a level. Only the samples of running cycles count. A request
//!   raised in a hold and still low is sampled in the first running cycle. One
//!   raised and released inside the hold is never seen. Altirra likewise
//!   stretches the IRQ delay across DMA \[33]\[34] (single-source (Altirra)).
//! - A cycle held by RDY is still clocked. §10 applies unchanged (U-1403).
//!
//! **5. NMI during an IRQ or BRK entry.** Count the CPU cycle of the seven
//! cycle entry in which the edge is first sampled, including edges latched in
//! a hold before that cycle.
//!
//! ```text
//! Cycle         Result
//! 1–4           NMI takes both vector reads; return PC and pushed B unchanged
//! 5 (push P)    the edge is lost: IRQ/BRK vector and no NMI for it, ever
//! 6–7           IRQ/BRK vector; NMI after the first handler instruction
//! ```
//!
//! Rows one and three are §9 point 4. Row two is the SALLY difference: at
//! completion of the status push, discard a pending edge if cycle 4 selected
//! $FFFE. ANTIC's NMIST still reports the event. The manual describes this as
//! an observed loss (an IRQ sequence starting on cycle 4 against ANTIC's edge
//! on cycle 8) and Altirra reproduces it with its NMI blocking option
//! \[33]\[34] (single-source (Altirra)). **Divergence:** Altirra 4.40 ships
//! that option off and then lets an edge as late as the vector read take the
//! entry, and the shared rule of §9 would keep a cycle 5 edge pending
//! \[34] (single-source (Altirra)). The documented hardware behaviour wins, so
//! oracle captures turn the option on.
//! Whether the loss depends on the source's pulse width, and applies to
//! MARIA, is U-1902.
//!
//! **6. Pins.** 16 address bits, IRQ, NMI, RDY, SYNC and `/HALT`. The 5200
//! ties SO (pin 38) to ground and leaves SYNC unconnected \[32] (official),
//! so the profile has no SO input and §9 sets no V from it. The 7800's wiring
//! of these pins belongs to #569.
//!
//! **7. Decimal and unstable operations.** Decimal mode is enabled and
//! follows §7 exactly, including flags and invalid digits \[33]\[34]
//! (consensus). ANE and LXA use $EE as in §8 and the `6502` vectors. Altirra
//! uses $00 \[34], which stays inside U-1400. SHA, SHX, SHY and TAS follow
//! §8's normal and page-carry rules, but **a hold never removes the high-byte
//! mask**: under `/HALT` the CPU is not clocked, and Altirra never drops it
//! \[34] (single-source (Altirra), U-1903). §8's held-dummy pin change does
//! not apply either: the CPU is off the bus.
//!
//! **8. Mandatory witnesses.** These follow from points 1–7 and are not
//! hardware captures. M counts board CPU cycles from the first opcode fetch
//! shown. H is a halted cycle with no CPU transfer. R is any read, including
//! fetches and dummies; F and F! are as in §4. Writes are `W address=byte`.
//! S=$FF and P=$20 unless stated.
//!
//! ```text
//! Store: STA $1234 at $0200, A=$5A, /HALT on M4–M5
//!   M1 R $0200, M2 R $0201, M3 R $0202, M4 H, M5 H, M6 W $1234=$5A
//! RMW: INC $1234 (old $7F), /HALT on M5 and M7
//!   M1–M3 fetch, M4 R $1234, M5 H, M6 W $1234=$7F, M7 H, M8 W $1234=$80
//!   With RDY low on M5–M7 instead: M5 W $7F, M6 W $80, M7 next fetch held
//! BRK at $0200, /HALT on M3, M5 and M7
//!   M1 F, M2 R $0201, M3 H, M4 W $01FF=$02, M5 H, M6 W $01FE=$02,
//!   M7 H, M8 W $01FD=$30, M9 R $FFFE, M10 R $FFFF
//! IRQ: NOP at $0200, IRQ low, /HALT on M5–M9
//!   M1–M2 NOP, M3 F! $0201, M4 R $0201, M5–M9 H, M10 W $01FF=$02,
//!   M11 W $01FE=$01, M12 W $01FD=$20, M13 R $FFFE, M14 R $FFFF
//! NMI in DMA: LDA $1234 at $0200, then NOPs from $0203
//!   edge during /HALT on M3–M4: LDA ends M6, NMI entry F! at M7, PC $0203
//!   edge during /HALT on M4–M5: LDA ends M6, NOP M7–M8, F! at M9, PC $0204
//!   the same two results if the pulse also ends inside the hold
//!   IRQ low only inside either hold: no IRQ entry
//! NMI in IRQ or BRK entry, edge during a hold before entry cycle n
//!   n=3 takes $FFFA; n=5 takes $FFFE and no NMI follows;
//!   n=6 takes $FFFE, one handler instruction, then NMI
//! RDY and /HALT both low over a store: no write until /HALT rises, then
//!   the write runs despite RDY and the following read is held
//! SHX $12FF,Y with X=$0F, Y=1, /HALT before the dummy or the write:
//!   dummy R $1200, W $0300=$03, the same as without a hold
//! ```
//!
//! **9. HALT test suite.** `SingleStepTests` has no stalls, so the suite is
//! ours. A test board takes a program, a register seed, a set of halted
//! cycles, a set of RDY-low cycles and a line script per board cycle. It
//! denies proposals as in points 1 and 2 and logs every transfer with its
//! board cycle.
//!
//! - **Transparency.** Run the `6502` set of §11, with an empty exception
//!   list, once unheld and once with a hold before every CPU cycle, lengths
//!   cycling through 1, 2 and 7. A fixed subset of each opcode file also moves
//!   one hold through every cycle position. Transfers, order, final registers,
//!   flags and RAM must be identical to the unheld run. Elapsed cycles grow by
//!   exactly the hold lengths. No transfer occurs in a halted cycle, and
//!   identity, address and write byte stay constant through it. Include every
//!   unstable store, and JAM as a finite prefix.
//! - **Long and dense patterns.** Halt every other cycle, several cycles in a
//!   row, and a span longer than a scan line.
//! - **Contraction.** For LDA absolute, BRK, IRQ and NMI entry, CLI, SEI, RTI
//!   and both branch crossings, sweep NMI edges and IRQ pulses over every
//!   board cycle with holds at every position. The result must equal the
//!   unheld run whose script moves each NMI edge inside a hold to the first
//!   running cycle and keeps IRQ levels of running cycles only.
//! - The witnesses of point 8, exactly. The RDY variants must show the writes
//!   proceeding.
//! - Stop, save and restore at every halted cycle and on release, as in §2.
//!
//! A board-level oracle against Altirra needs a display processor and belongs
//! to the ANTIC and MARIA specifications. For the implementation, SALLY is a
//! new profile identity inside the §2 interface, unchanged: writes are
//! hold-eligible, and two profile choices cover points 5 and 7.
//!
//! #### Atari 7800 per-access clock (S-A78-SALLY, #569)
//!
//! MARIA supplies SALLY's clock. One MARIA dot is two oscillator master
//! ticks. The board in `top-a7800/src/board.rs` owns the address decode.
//! The 7800 uses the shared SALLY registers and bus signals above.
//! \[37]\[38]\[41] (period document and independent models, high for
//! steady-state rates).
//!
//! ```text
//! CPU bus selection, 7800 mode              Cost              Master ticks
//! MARIA, main RAM, BIOS, cartridge, other   fast (master/8)     8
//! TIA / unlocked INPTCTRL, RIOT I/O or RAM   slow (master/12)  12
//! ```
//!
//! **1. Select the rate for every access.** Decode the address including
//! mirrors, for reads, writes and dummy transfers alike. An access may
//! stretch any instruction cycle, including a fetch. Charge the four
//! extra master ticks to that access. With MARIA disabled, every CPU
//! cycle is slow as specified by the board. \[37]\[38]\[41] (high for
//! the nominal rates and base selects, single-source MiSTer for some
//! mirrors and the disabled case). js7800 accumulates the extra time at
//! instruction completion and excludes the RIOT mirror ranges
//! `$0380–$03FF` and `$0580–$05FF` \[42]. A7800 uses a fixed CPU clock
//! and approximates TIA timing for light guns only, deferring by a whole
//! CPU cycle on every second TIA read or write with a gun attached. Upstream MAME
//! and `ProSystem` run the CPU at a fixed rate for these accesses.
//! \[39]\[40]\[43] (high for the respective model behaviour).
//!
//! **2. Place the edges on the master grid.** In the profile, a grant at
//! `g` starts φ1 at a MARIA dot boundary. φ2 rises at `g+4` (fast) or
//! `g+6` (slow) master ticks and falls at `g+8` or `g+12`, respectively.
//! Use the end of one cycle as the start of the next. The first and last
//! slow accesses each get the full 12 ticks, including a run of one. The
//! first fast access after a run costs 8 ticks. A slow access shifts the
//! following CPU cycle by two dots relative to an all-fast sequence.
//! Neither a speed change nor the 908-master-tick line wrap resets the
//! divider phase. For fast, slow, slow, fast starting at master tick 0,
//! grants are at 0, 8, 20, 32, φ2 rises at 4, 14, 26, 36, and completions
//! are at 8, 20, 32, 40. This is the project's phase convention (low
//! confidence for silicon, U-1800). MiSTer uses the current select for
//! φ2 high and carries it into the following φ2 low. In falling-edge
//! coordinates its first slow cycle and its first returning fast cycle
//! are each 10 ticks, with 12 ticks inside the slow run. Both account
//! for four extra ticks per slow access over the full sequence.
//! \[37]\[38]\[41]\[42] (period and model evidence for the total).
//!
//! **3. Sample INPT at the end of φ2 high.** For the 7800 board, schedule
//! TIA INPT0–5 read capture at `e = g+11`, the last master tick before
//! the slow cycle completes and the second master tick of its final
//! MARIA dot. Advance the TIA input logic, raster and timestamped
//! inputs through `e` before reading. The returned byte uses that
//! sample even if the input changes at `g+12`. The light gun uses the
//! emitted raster at the sample's MARIA dot per `a7800/io.rs`. For
//! example, an INPT read granted on dot 100 captures on dot 105, and
//! retires at the start of dot 106. Use this tick for read capture under
//! §2 (Core bus interface contract, Grant, effect and completion).
//! MOS read setup is relative to φ2 falling \[1] (official for NMOS,
//! inferred for SALLY). The integer tick is a project convention (low
//! confidence for the analog aperture, U-1801). A7800 queries the beam
//! inside its TIA read handler with the coarse timing in point 1.
//! js7800 updates the gun bit around instruction execution, which
//! leaves the subcycle position undefined in that model. \[39]\[42]
//! (high for the model difference).
//!
//! **4. Finish the granted access before DMA takes the bus.** MARIA
//! §6 supplies the dot-28 request and the board's INPTCTRL gate applies.
//! If a CPU access is already in flight, finish its strobe and cycle,
//! even for a slow write, before the logical DMA pass uses the bus.
//! With a request on a cycle boundary, arbitrate before the next grant.
//! A fast overlap can defer the pass by up to 3 MARIA dots, or up to 5
//! for a slow overlap in the profile. A pending write proposal does not
//! defer the pass. There is no write-specific wait of one to three CPU
//! cycles in the profile. The updated guide gives 3/5 MARIA dots for phase
//! alignment \[37]. The published scope trace shows SALLY still driving past
//! assertion and through the following φ2 rising edge. It does not
//! identify a run of writes \[44] (measured for that trace). MiSTer
//! models a fitted two-stage handoff for both directions and both
//! access types. js7800 waits for an entire instruction. A7800 does
//! an atomic pass at its scheduled callback. Use the shared SALLY
//! boundary for the profile (project contract, high, U-1802 for silicon).
//! \[19]\[39]\[41]\[42]
//!
//! **5. Resume on the continuing clock grid.** MARIA §8 sets the
//! charged wait deadline from dot 28, even if an access delays bus
//! ownership. CPU cycles withheld for display DMA have no CPU
//! address to decode. Advance their nominal fast cadence from the
//! handoff boundary in the profile. The first CPU cycle eligible at or
//! after release selects its own rate, subject to WSYNC. MARIA's WSYNC
//! uses RDY, on the same board net as TIA RDY. MARIA §9 owns its
//! next-line release in this profile. MARIA delivers a DLI as NMI at
//! the DMA release deadline, ahead of the first resumed cycle, even
//! with WSYNC still holding the CPU. Apply the shared SALLY interrupt
//! rules above for edges and for any board-routed IRQ level. A7800
//! pulses NMI inside the dot-28 callback after setting the CPU wait,
//! while the period guide places the pulse one MARIA dot after DMA
//! shutdown. \[37]\[39]\[41]\[45] (official for the pin wiring,
//! single-source A7800 for the charged wait, project conventions for
//! timed delivery and resume, U-1803).
//! For a slow write granted at dot 24, a request at dot 28 lets the write
//! finish at dot 30 before the pass uses the bus. If the pass sets a
//! deadline of dot 64, the held boundaries from dot 30 are four dots
//! apart. The first grant after release is at dot 66 without WSYNC.
//!
//! **6. The CPU core keeps no clock.** The board drives §2 unchanged: it
//! reads the proposal, decodes the cost and passes absolute edges to
//! `grant`. A denied boundary is one or more `hold` calls (two when an
//! NMI pulse is delivered in order), and the board alone advances
//! time, by 8 master ticks under HALT and by the decoded cost in an RDY
//! wait. There is no 7800 state or entry point in `top-6502`. The
//! witnesses are `crates/top-vectors/tests/sally_a7800.rs` (project
//! contract, high) \[19].
//!
//! ### 65SC02 variant (M-LYNX)
//!
//! Mikey integrates a CMOS 65C02-family CPU with a full 16-bit address bus,
//! the shared programmer's registers above and a 16 MHz board clock. Four
//! board ticks give the nominal 4 MHz rate. A normal memory cycle takes five
//! ticks. Retail boards deliver maskable IRQ and reset. The period manual's
//! external NMI path is for diagnostic hardware. Keep logical SYNC for the
//! board and debugger, exposed as an internal signal in the retail profile. \[21]\[26]\[28] (official for the integrated core and clock
//! model, single-source (Gearlynx) for the retail interrupt model).
//!
//! | CPU profile | Board selection | Low nibbles $7 and $F | $CB / $DB |
//! |---|---|---|---|
//! | 65SC02 | Lynx I | One-byte reserved NOPs | One-byte reserved NOPs |
//! | 65SC02 with bit instructions | Lynx II | RMB/SMB and BBR/BBS | One-byte reserved NOPs |
//!
//! **1. Identify the fitted CPU.** The pinned reference chooses by explicit
//! board model. Use two CPU identities under §2. The documented evidence
//! supports the Lynx II bit-op profile as the reference default. The
//! production cutoff and coverage across Mikey revisions remain U-2200.
//! To identify a unit, run the four probes in `cpu.lnx` test 7. At zero-page
//! $EA, apply $07 to $FF and $87 to $00. Then test $0F with $FE and $8F with
//! $01, allowing the operand bytes to execute safely on the base profile.
//! Expect the four diagnostics `FF 00 02 02` for the base profile and
//! `FE 01 01 01` for the bit-op profile. Record board and Mikey markings
//! together with the result. Felix and Holani implement the bit operations
//! in a single CPU profile, so they do not establish which boards have them.
//! \[21]–\[24]\[30] (single-source (Gearlynx) for model selection).
//!
//! On the bit-op profile, $07–$77 ending in $7 clear bits 0–7. $87–$F7
//! ending in $7 set bits 0–7. Both use a two-byte, five-cycle zero-page RMW.
//! $0F–$7F ending in $F branch if bits 0–7 are clear. $8F–$FF ending in $F
//! branch if bits 0–7 are set. Bit branches consume three bytes and take
//! five cycles untaken, six taken, and seven taken across a 256-byte CPU
//! page. Neither family changes P. For the branch use F,O,R(z),D(z),O,
//! then D(U) if taken, and another D(U) if taken across a page. U is PC
//! after the displacement byte and the target is U plus signed displacement.
//! The first zero-page read determines the condition. The dummy address
//! and its placement use the WDC trace pending U-2204. Felix uses a second
//! zero-page read after the displacement and charges five cycles irrespective
//! of the outcome. \[21]–\[25]\[27] (consensus for bit effects, single-source
//! (Gearlynx) for branch cycle totals as a Lynx contract).
//!
//! **2. Decode and reserved bytes.** Use the CMOS opcode matrix \[25] with
//! the model overrides above and the complete NOP list below. The CMOS
//! additions shared by both boards include BRA, (zp) addressing, STZ, TSB,
//! TRB, BIT #/zp,X/abs,X, JMP (abs,X), PHX/PHY/PLX/PLY and INC/DEC A. BIT #
//! affects only Z. Apply §4 notation to this table. Here Q is the opcode
//! address, z is the byte read at Q+1, and all address additions wrap at
//! their stated width. D reads discard the byte. All listed bus cycles
//! are reads and the NOPs change only PC and elapsed time.
//!
//! | Bytes (hex) | Profile | Length / cycles | Bus sequence | Can accept IRQ after retirement |
//! |---|---|---|---|---|
//! | EA | Both | 1 / 2 | F, D(Q+1) | Yes |
//! | x3, xB (x = 0–F) | Both | 1 / 1 | F | No |
//! | x7, xF (x = 0–F) | Lynx I | 1 / 1 | F | No |
//! | 02 22 42 62 82 C2 E2 | Both | 2 / 2 | F, D(Q+1) | Yes |
//! | 44 | Both | 2 / 3 | F, D(Q+1), D(z) | Yes |
//! | 54 D4 F4 | Both | 2 / 4 | F, D(Q+1), D(z), D((z+X) & $FF) | Yes |
//! | DC FC | Both | 3 / 4 | F, D(Q+1), D(Q+2), D(Q+2) | Yes |
//! | 5C | Both | 3 / 8 | F, D(Q+1), D(Q+2), D($FF00+z), four D($FFFF) | Yes |
//!
//! $CB and $DB belong to xB. Both retire immediately. The next byte is available for normal execution. Holani and Felix
//! agree on this decode. Mednafen uses WAI/STP and WDC defines two distinct
//! instructions there. \[21]\[23]–\[25]\[28] (consensus for the Lynx reference
//! models, silicon confirmation U-2201). Gearlynx charges the multibyte
//! cycles without explicitly reading the skipped bytes. The table fills
//! those slots using WDC vector addresses, except $5C uses Felix's eight-cycle
//! bus pattern to match the reference length and cost. Holani also charges
//! eight cycles for $5C, with a different address sequence, while the actual
//! pinned WDC vectors have four. Treat the skipped-byte reads as dummy cycles
//! for page timing. U-2202 covers the provisional addresses and real strobes.
//! \[21]\[23]–\[25]\[27]\[30] (consensus for NOP lengths and charged cycles in
//! the reference models, single-source (Felix) for the $5C addresses).
//!
//! **3. Decimal and memory operations.** ADC/SBC with D set take one extra
//! cycle after the operand read. Compute N and Z from the adjusted result.
//! ADC adds the carry input to the low-digit sum. A low sum above 9 gets
//! a +6 correction, with one carry into the upper digit. Take V from the
//! signed overflow of the sum after applying that carry and before upper
//! correction. An upper sum above 9 gets a +6 correction in its own digit.
//! C reports carry out of the corrected byte. SBC starts with the binary
//! difference including input borrow, sets V from that subtraction and
//! sets C when the full difference is nonnegative. Subtract $06 for a
//! low-digit borrow and $60 for a full-byte borrow, retaining the low
//! eight bits. Use these rules for invalid digits as well. Decimal immediate
//! ADC and SBC use D($007F) and D($0000), respectively, for the added cycle.
//! Memory forms repeat the effective-address read and discard its value.
//! These concrete extra-cycle addresses come from WDC, with no Lynx trace
//! of the strobe (U-2203). \[21]\[25]\[27]\[30] (consensus
//! for valid BCD and the extra cycle with Felix \[23], single-source
//! (`SingleStepTests`) for the extra-cycle addresses).
//!
//! Memory RMW ends in R(E), D(E), W(E,new), using the first read as the
//! input. This applies to shifts, rotates, INC, DEC, TSB, TRB and enabled
//! RMB/SMB. TSB/TRB set Z from the old value AND A, then set/clear the bits
//! selected by A. There is only one output write. Gearlynx accounts for
//! the extra modify slot without an explicit read. Felix corroborates the
//! CMOS read/read/write sequence. \[21]\[23]\[25]\[27] (consensus for one
//! write, single-source (Felix) for a Lynx-targeted dummy read, U-2203).
//!
//! Use the WDC vector bus templates for compatible opcodes, including the
//! last-operand dummy on indexed stores and on absolute-indexed INC/DEC.
//! Gearlynx charges a fixed base for indexed reads and absolute-indexed
//! shifts/rotates. Remove the WDC crossing-only dummy in the exact cases
//! below. The arithmetic result, effective address and page-wrap rules
//! still apply. In particular (zp) and (zp),Y read pointer high from
//! (z+1) & $FF. Indexed zero-page operands wrap within zero page. The
//! cross-page rule for ordinary relative branches still adds a cycle.
//! \[21]\[25]\[27] (single-source (Gearlynx) for no indexed crossing
//! penalty, U-2204).
//!
//! JMP ($6C) is F,O,O,R(p),D((p & $FF00) | ((p+1) & $FF)),R(p+1).
//! The last read supplies the high byte, even when p = $xxFF. At that
//! boundary the discard can read $xx00 and the final read uses the next
//! page. JMP (abs,X) is F,O,O,D(Q+1),R(p+X),R(p+X+1). Both take six cycles
//! in Gearlynx. Holani uses five for $6C and reads the corrected address.
//! The six-cycle discard slots use the WDC vectors (U-2204).
//! \[21]\[24]\[25]\[27]\[30] (consensus for the corrected target,
//! single-source (Gearlynx) for the Lynx cycle total).
//!
//! **4. IRQ, BRK and reset.** Provisionally select the level IRQ at the
//! completed opcode fetch using I as it stood before executing the opcode.
//! If selected, enter after the instruction retires, except after the
//! one-cycle reserved NOPs. While executing such NOPs reconsider the level
//! on each fetch and suppress entry on each retirement. With a held IRQ,
//! CLI followed by INC completes INC before entry. SEI and PLP use their
//! old I at selection. RTI can also select an asserted level with the
//! restored I at its completion. A pulse between the samples can be lost.
//! Gearlynx supplies this instruction-level ordering. The actual sample
//! tick, including after a bus hold, remains U-2205. \[21]\[24]\[30]
//! (single-source (Gearlynx) for the sample policy, consensus for common
//! x3/xB suppression).
//!
//! IRQ entry is seven cycles. At the resume PC U use F!, D(U), push PCH,
//! PCL and old P with B=0 and bit 5 set, then read $FFFE low on cycle 6
//! and $FFFF high on cycle 7. Clear live D and set live I after the P push,
//! before the vector reads. BRK uses F, D+ for the signature at Q+1, then
//! the same pushes and vector reads with return PC Q+2 and B=1. RTI
//! restores D from the saved P. The dummy reads refine Gearlynx's charged
//! cycles using Holani and the BRK vectors. \[21]\[24]\[25]\[27]\[30]
//! (consensus for the entry state and vector order, U-2205 for phase).
//! If IRQ selection coincides with the BRK fetch, the reference completes
//! BRK, then enters the selected IRQ with the BRK target as its saved PC
//! and the post-BRK I/D values. An IRQ first asserted after that selection
//! point waits while I is set. Holani can instead replace BRK with IRQ
//! when it selects at that opcode boundary. Test this race separately
//! from the single-instruction BRK vectors (U-2205). \[21]\[24]\[25]
//! (single-source (Gearlynx) for the Lynx collision).
//!
//! Reset clears D, sets I and reads $FFFC/$FFFD low then high. Gearlynx
//! directly initializes the vector and register state. Use the §9
//! seven-cycle reset boundary provisionally, with discarded reads and
//! no stack writes, using deterministic session-seeded initial values
//! for unspecified registers and flags (U-2206). \[21]\[24]–\[26]
//! (consensus for the vector and CMOS flags).
//!
//! **5. Board register and bus timing contract.**
//!
//! | Address | Register | CPU-facing behavior |
//! |---|---|---|
//! | $FFF9 | MAPCTL | Set bit 0, 1, 2 or 3 to select DRAM in place of Suzy ($FC00–$FCFF), Mikey ($FD00–$FDFF), boot ROM ($FE00–$FFF7) or vectors ($FFFA–$FFFF), respectively. Bit 7 clear enables sequential timing. Lynx I reads the stored byte. Lynx II forces bits 4–6 high and inverts bit 7 on read. |
//! | $FC90 | SUZYBUSEN | Write bit 0 to permit Suzy to use the bus when granted. |
//! | $FC91 | SPRGO | Write bit 0 set to start sprite work. |
//! | $FD90 | SDONEACK | Any write clears the latched Suzy completion. |
//! | $FD91 | CPUSLEEP | Write zero to request the CPU-to-Suzy handoff. |
//!
//! \[22]\[26]\[29]\[30] (official register roles, hw-measured MAPCTL
//! readback as reported in the page-mode guide, single-source (Gearlynx)
//! for assigning the observed sleep gates to a zero write).
//!
//! - **Four vs. five ticks.** With sequential mode enabled, shorten
//!   opcode and encoded operand fetches to four ticks if the fetch stream
//!   and its memory row are available and the address low nibble is
//!   nonzero. Charge five ticks for the first fetch and every $xxx0 fetch,
//!   leaving the next byte eligible. Keep the stream across retirement,
//!   including untaken or zero-displacement branches. A taken relative
//!   branch to a different address closes it. Gearlynx keeps the logical
//!   stream open through a direct absolute JMP. Apply the same rule to
//!   its target provisionally (U-2207). Data, stack, vector, pointer and
//!   RMW accesses take the normal cycle and close the stream. Dummy
//!   cycles take five ticks and have the stream effect of their instruction
//!   in the reference timing, so branch penalties and implied-instruction
//!   dummies do not by themselves close it. Skipped NOP bytes have no
//!   fetch discounts. I/O waits are board-owned and can stretch the
//!   cycle with DTACK. Always-available registers and Suzy writes use
//!   five ticks. Period ranges for Suzy reads and Mikey audio RAM are
//!   9–15 and 5–20 ticks respectively. Use the device's access schedule
//!   to resolve the receipt before the transfer effect. The period MAPCTL
//!   reset value is $00. Gearlynx starts with the discount disabled until
//!   MAPCTL changes. Use that pre-write timing provisionally (U-2207).
//!   \[21]\[22]\[26]\[29] (hw-measured for the Lynx II basic fetch pattern
//!   and data interruption, official register cycle ranges, single-source
//!   (Gearlynx) for extrapolation to the other paths).
//! - **Competing masters.** Protect each granted transfer. At the next
//!   eligible boundary withhold grant for display DMA or refresh. Clear
//!   physical row availability when either master takes DRAM. The next
//!   CPU fetch needs a full cycle even if its address is sequential.
//!   Gearlynx's LCD schedule uses eight bytes per burst, ten bursts per
//!   active line with 192 ticks between opportunities and 28 ticks charged
//!   per burst. Its separate refresh budget is four ticks per 256 elapsed
//!   ticks, reset at horizontal blank and coalesced with LCD DMA on active
//!   lines. The reference accounts for elapsed time in instruction batches.
//!   Throttle the CPU with board holds at cycle boundaries, using the
//!   published schedule and provisional grant ordering in U-2208.
//!   \[22]–\[24]\[26]\[29] (official for CPU suspension, hw-measured for
//!   observed DMA cadence, single-source (Gearlynx) for the stall budget).
//! - **Sleep and wake.** Complete the CPUSLEEP write before withholding
//!   subsequent CPU grants. Enter sleep only with pending sprite work,
//!   SUZYBUSEN bit 0 set, the Suzy completion latch clear, and no asserted
//!   Mikey IRQ. CPU I does not gate sleep prevention or wake. Suzy gets
//!   the bus while the CPU sleeps, subject to display/refresh arbitration.
//!   Mikey takes the bus back for display or refresh at a Suzy grant point.
//!   The period upper bound from request to Suzy release is 40 ticks.
//!   Completion latches Suzy-done and permits CPU execution to resume.
//!   An asserted Mikey IRQ permits CPU execution to resume and requests
//!   normal IRQ acceptance, with I still masking vectoring. Under the
//!   reference Mikey wake path the resumed instruction gets the ordinary
//!   opcode-time IRQ check. The wake alone does not latch Suzy-done, so
//!   software may return the bus to the still-busy Suzy with CPUSLEEP.
//!   \[23]\[26]\[29]\[30] (consensus for the IRQ and completion gates,
//!   single-source (Gearlynx) for the provisional wake sequence, U-2209).
//! - **Frozen interface.** The board uses opcode/operand kind and its
//!   own fetch and row state to set cost, effect and line-sample ticks.
//!   Hold either reads or writes before grant, preserve the proposal and
//!   charge no CPU cycles during the hold. Apply the transfer and capture
//!   line levels through the §2 receipt once. Save board ownership, sleep,
//!   row state, grant, due edges and latched IRQ decision for replay.
//!   Current proposals describe a read or a write. If a capture shows an
//!   elapsed CPU cycle without a strobe or preemption after an irreversible
//!   transfer edge, the interface has no direct representation for that
//!   cycle or grant revocation. U-2202/U-2203/U-2208 track those cases.
//!   Board wait before grant and an open timed receipt cover the currently
//!   specified holds and stretches. \[17]\[22]\[26] (interface contract).
//!
//! **6. CPU1 vector set and exceptions.** Use `SingleStepTests` `65x02`
//! `wdc65c02/v1` at \[27] under the §11 flat-memory contract. Pin the 256
//! files in a separate `corpus/singlestep/m65sc02.sha256`. Treat the
//! zero-byte `cb.json` and `db.json` as absent test coverage, with zero
//! cases. The Lynx fixtures below supply both tests.
//!
//! Generate `m65sc02.exceptions.tsv` from the exact list below. Each row
//! uses `<profile>/wdc65c02/v1/<opcode>.json:<ordinal><TAB><reason>`, where
//! profile is `lynx-i` or `lynx-ii` and ordinal is the one-based index in
//! the pinned JSON array. Names can repeat, so ordinals identify individual
//! vectors. Each selector hits once. Pin per-file counts as below. Apply
//! each row as an expected-trace replacement and check the whole resulting
//! case, including unaffected bytes, registers, memory and transfers.
//!
//! | Profiles | Opcode files | Selector and replacement | Reason |
//! |---|---|---|---|
//! | I | Every x7 and xF, x = 0–F | All 10,000 per file. Replace trace by F; final state equals the initial state with PC+1. | Base profile lacks bit instructions (U-2200, \[21]\[30]). |
//! | I, II | 5c | All 10,000. Replace the WDC four reads with the eight-cycle NOP row above. | Lynx reference charges eight cycles (U-2202, \[21]\[23]\[24]). |
//! | I, II | 11 31 51 71 b1 d1 f1 | Select crossing (zp),Y cases. Delete cycle 5, the repeated operand read. | Fixed Lynx reference base timing (U-2204, \[21]). |
//! | I, II | 1d 3c 3d 5d 7d bc bd dd fd 19 39 59 79 b9 be d9 f9 | Select crossing absolute-indexed reads. Delete cycle 4, the repeated high-operand read. | Fixed Lynx reference base timing (U-2204, \[21]). |
//! | I, II | 1e 3e 5e 7e | Select crossing absolute,X shifts and rotates. Delete cycle 4. | Six-cycle Lynx reference base timing (U-2204, \[21]). |
//!
//! Crossing means base low byte plus the unsigned index exceeds $FF. For
//! indirect,Y use the low byte of the fetched pointer. For absolute use
//! the low encoded operand. Use Y for indirect,Y and $19/$39/$59/$79/
//! $B9/$BE/$D9/$F9, X for the remaining rows. Decimal's tail cycle stays.
//! Counts per profile and opcode, in table order for the last three rows:
//!
//! ```text
//! 5023 5011 4969 4920 4885 5022 4942
//! 4965 5003 5005 4961 5060 4999 4941 4998 4933 4905 4907 4965 4941 4929 4960 4933 4921
//! 4966 5006 4912 4968
//! ```
//!
//! The $5C replacement fixture must seed the additional read addresses,
//! even when absent from the source vector's RAM list. Before stepping,
//! initialize any missing read bytes at the replacement addresses to $00;
//! preserve original values at aliases and assert the resulting read data.
//! All other cases require exact WDC agreement under §11. IRQ arrival,
//! holds, enable bits and board timing require separate fixtures.
//!
//! **7. Fixtures and expected observations.** Fetch the external binaries
//! by SHA-1 in `corpus/testroms/lynx.sha1`. See `testroms/lynx/README.md`
//! for their layout and the source-only mailbox build. For Stage 1 oracle
//! recordings use `ConsoleType=1` or `2`, `LegacySpriteRendering=false`,
//! `RunAhead=0`, `SoftPatching=false` and the stock boot ROM from
//! `docs/tools/LYNX-ORACLE.md`. \[21]\[22]\[29]\[30]
//!
//! | Input | Expected observations | Evidence |
//! |---|---|---|
//! | Project `mailbox.lnx` and `mailbox.o` | At $0200 after cart boot or $0400 after RAM load, watch the final write at $0080 and read `54 4F 50 01 42` through $0084. | Project fixture, no hardware capture. |
//! | `cpu.lnx`, run on both models | Diagnostic bytes `00 00 52 06 01 02 80 02 30 BB 03 00`, then the four model bytes above and `00 00`. Timer 6 IRQ waits through the one-cycle reserved NOP block and enters inside the EA control block. The test emits the BRK flag byte $30 as a constant and uses $EA as the signature. Verify the actual stacked P and PC in a synthetic trace. | \[30], author's expectations, no verified capture for this ROM hash. |
//! | `page-mode.lnx`, Timer 6 counts with MAPCTL bit 7 toggled | 200 $03 NOPs yield `35/41`, 200 immediate LDX yield `69/81`, 100 absolute LDA yield `74 or 75/81` (enabled/disabled). Check the first and boundary fetches separately. | \[22]\[29]\[30], Lynx II `DSLogic` corroborates the fetch pattern without a recorded ROM hash. |
//! | `refresh-rate.lnx` at default 158/41/104, then fixed CPU stream with DMA off/on | Capture RAS/CAS and the first CPU fetch after a display burst or refresh, with a five-tick row reopen. Check DMA's ten bursts of eight bytes and phase against Timer 0. | \[22]\[29]\[30], published Lynx II timing capture, exact CPU grant phase pending U-2208. |
//! | `sdoneack.lnx` | Ten diagnostic pairs in display order `0100 0100 0100 0700 0100 0101 0100 0000 0100 0100`. Exercise early IRQ/resleep, pending IRQ with I set, idle sleep, and disabling/re-enabling the Suzy bus. | \[30], author's expectations, no verified capture for this ROM hash. |
//! | `AtariLynx` `tutorial-interrupts.lnx` | Observe repeated IRQ-driven palette changes. | Manifest-listed integration probe, no captured cycle baseline. |
//! | Synthetic flat RAM, both CPU profiles | Test each NOP class with sentinel bytes and one read-side-effect counter per address. Run $CB/$DB with IRQ clear, masked and held, and require fall-through then ordinary IRQ recognition. Sweep IRQ through CLI/SEI/PLP/RTI and BRK; compare stacked PC/P, first handler fetch and no extra stack writes outside the specified race. | \[21]\[23]–\[25]\[27], provisional traces as above. |
//! | Synthetic cycle and board traces | Cover decimal with and without D, invalid digits, changing data on the RMW dummy, JMP ($xxFF), both bit-branch outcomes and a crossing. Sweep page offsets and schedule DMA or refresh immediately before an opcode, operand or write. Retry after hold and restore before/after grant, sample, and effect. | \[17]\[21]–\[27]\[29], CPU and board fixtures with distinct evidence boundaries. |
//!
//! ## 2. Core bus interface contract
//!
//! Project requirements \[16]\[17]\[19], motivated by the observable transfers
//! in \[2]\[4]\[7]\[9]–\[14]. On merge this interface and its test vectors
//! freeze. Changes require agreement from M-A26, M-NES, M-LYNX, M-A52 and
//! M-A78.
//!
//! ### Proposal and hold
//!
//! - Each profile and each revision or sub-profile changing any opcode,
//!   cycle, hold, interrupt, decimal or unstable-opcode table has its own
//!   type or const parameter. Board setup selects among monomorphized cores.
//!   No dynamic dispatch per opcode. Save and validate the exact profile
//!   and sub-profile identity on load. All share the same stop model.
//! - Before arbitration expose a stable request identity, logical and pin
//!   addresses, direction, write byte if any, access kind and logical SYNC
//!   (§4). Report actual bus data at transfer. Never peek ahead for read
//!   data. A dummy can select a VCS bank or touch NES $2002/$2007/$4015–$4017.
//! - The core derives hold eligibility from the selected profile.
//!   **Would read now** means the pending proposal is a read **and** is
//!   eligible for hold. Expose direction and eligibility independently.
//!   A holdable write on Sally or Lynx has eligibility true and would
//!   read now false.
//! - The board requests a hold by withholding grant **before** the access
//!   takes effect. Withholding on an ineligible proposal violates the board
//!   contract (core debug assertion). NMOS 6502, 6507 and Ricoh writes must
//!   proceed even with RDY low. The board retains the line level or pending
//!   DMA request and retries at the next eligible proposal if still asserted.
//!   Thus INC WSYNC completes both writes before a possible halt.
//! - While held, advance board time with no CPU cycles or CPU transfer.
//!   Preserve proposal identity and phase. Board wait strobes are separate
//!   observations (§§8,10). Lynx can wait even on writes for DRAM refetch at
//!   a 16-byte boundary, refresh, display DMA, sleep or Suzy ownership.
//!   NES OAM/DMC arbitration, M2 duty, halt alignment and port clocking
//!   belong to `top-core::nes` (M-NES U-1100..1199).
//!
//! ### Grant, effect and completion
//!
//! The board alone places φ2, line samples and bus effects in board ticks.
//! The core assumes neither a fixed phase offset nor a fixed duration.
//! For a grant at g, the board supplies positive cost c for this access and
//! the sample/effect instant e, `g ≤ e < g+c`. Cost excludes pre-grant
//! holds. VCS and NES return constant costs per board, Lynx can vary them,
//! and 7800 can select master/8 fast or master/12 for TIA/RIOT \[19].
//! The board places the write strobe even within a stretched cycle.
//! A board that has already arbitrated, strobed and sampled a complete
//! cycle inside its current observation boundary can use
//! [`Cpu::complete_uninterrupted`]. This checks the pending request and
//! arbitration pins and produces the same continuation without storing
//! an intermediate receipt. Cuts through a cycle use the staged protocol.
//! SALLY memory runs can take just the identity and pins of [`Cpu::proposal`]
//! via [`Cpu::proposed_pins`]. Fetch, operand, absolute high, implied and
//! branch dummy cycles read the full PC. Other phases use the same address
//! and direction decoding as the full proposal. Reset and occupied cycles
//! suppress both forms.
//!
//! At e the board commits a write once or captures the read byte before
//! applying any read-to-clear effect once. Keep the captured result in the
//! transaction until completion. At `g+c` the core receives the read byte
//! and sampled lines, completes the cycle once and may propose its next
//! access. A cost returned at completion describes elapsed service from g.
//! Never add that cost again or use it to delay an effect retroactively.
//! If timing is open at grant, keep the receipt and occupancy. Resolve
//! timing before the affected phase is due. Synchronize an open-ready
//! update by reissue per ADR-0013 §5 without consuming the result early.
//!
//! With each completed cycle the board reports IRQ and NMI levels at its
//! line sample instant, which need not coincide with e. The core
//! detects NMI edges and polls (§9). During a multi-cycle hold the profile
//! defines additional line samples, edge retention and interrupt acceptance.
//! Supply those samples in order even without CPU completion when required
//! by §10. Other profiles may override §10. No current board drives SO.
//! Its falling-edge function is defined in the full-pin map but its exact
//! sampling and collision timing are unspecified.
//!
//! ### Exclusive cuts and replay
//!
//! At exclusive T, events at T are pending. A posted retry spends nothing.
//! At grant g reissue the same request and install its receipt immediately,
//! charging one start unit per ADR-0013 §5. Keep the next phase and any
//! consumed samples. A ready update alone performs no effect. Stop, save,
//! restore and hash the same continuation at every boundary, even during a
//! hold or mid-instruction. This example uses synthetic board ticks \[17].
//!
//! ```text
//! t0=0 propose, wait until g=2, c=8, effect e=8, completion g+c=10
//! Exclusive cut T    Persisted state
//! 0 < T < 2          held proposal, no grant, charge or effect
//! T = 2              same proposal, arbitration and start still pending
//! 2 < T ≤ 8          receipt installed, bus occupied, effect still owed
//! 8 < T < 10         receipt, applied effect, captured read if any, finish owed
//! T = 10             same, completion and next proposal still pending
//! T > 10             completed once at 10, next access eligible from 10
//! ```
//!
//! Persist registers, opcode, phase, live addresses, data, carry, poll,
//! edge and vector latches, JAM, held history, request identity, grant,
//! cost, ready marker, due edges, captured lines and effect/finish progress
//! across chip and board. Restore before grant, after grant, after sample
//! and after effect. Compare ordered events, ticks, hash and next stop with
//! uninterrupted execution. Never replay a consumed sample or applied effect.
//!
//! ## 3. Opcode index
//!
//! High nibble at left, low nibble across. Each entry gives the operation
//! and mode. The suffix selects the cycle row in §4 or §5, **including**
//! the fetch. A bare mnemonic uses implied mode except for the named special
//! rows. Length is one plus the O count, with BRK also consuming padding.
//! `A` denotes accumulator, `#` immediate, `r` relative, `z` zero page,
//! `a` absolute, appended x/y indexed, `i` (zp,X), `j` (zp),Y and `p` (abs).
//! JAM never retires. \[2] (official documented subset), \[4]\[5]\[8]\[9]
//! (consensus high for decode, unstable semantics in §8).
//!
//! ```text
//!      0     1     2     3     4     5     6     7     8     9     A     B     C     D     E     F
//! 0   BRK   ORAi  JAM   SLOi  NOPz  ORAz  ASLz  SLOz  PHP   ORA#  ASLA  ANC#  NOPa  ORAa  ASLa  SLOa
//! 1   BPLr  ORAj  JAM   SLOj  NOPzx ORAzx ASLzx SLOzx CLC   ORAay NOP   SLOay NOPax ORAax ASLax SLOax
//! 2   JSRa  ANDi  JAM   RLAi  BITz  ANDz  ROLz  RLAz  PLP   AND#  ROLA  ANC#  BITa  ANDa  ROLa  RLAa
//! 3   BMIr  ANDj  JAM   RLAj  NOPzx ANDzx ROLzx RLAzx SEC   ANDay NOP   RLAay NOPax ANDax ROLax RLAax
//! 4   RTI   EORi  JAM   SREi  NOPz  EORz  LSRz  SREz  PHA   EOR#  LSRA  ALR#  JMPa  EORa  LSRa  SREa
//! 5   BVCr  EORj  JAM   SREj  NOPzx EORzx LSRzx SREzx CLI   EORay NOP   SREay NOPax EORax LSRax SREax
//! 6   RTS   ADCi  JAM   RRAi  NOPz  ADCz  RORz  RRAz  PLA   ADC#  RORA  ARR#  JMPp  ADCa  RORa  RRAa
//! 7   BVSr  ADCj  JAM   RRAj  NOPzx ADCzx RORzx RRAzx SEI   ADCay NOP   RRAay NOPax ADCax RORax RRAax
//! 8   NOP#  STAi  NOP#  SAXi  STYz  STAz  STXz  SAXz  DEY   NOP#  TXA   ANE#  STYa  STAa  STXa  SAXa
//! 9   BCCr  STAj  JAM   SHAj  STYzx STAzx STXzy SAXzy TYA   STAay TXS   TASay SHYax STAax SHXay SHAay
//! A   LDY#  LDAi  LDX#  LAXi  LDYz  LDAz  LDXz  LAXz  TAY   LDA#  TAX   LXA#  LDYa  LDAa  LDXa  LAXa
//! B   BCSr  LDAj  JAM   LAXj  LDYzx LDAzx LDXzy LAXzy CLV   LDAay TSX   LASay LDYax LDAax LDXay LAXay
//! C   CPY#  CMPi  NOP#  DCPi  CPYz  CMPz  DECz  DCPz  INY   CMP#  DEX   AXS#  CPYa  CMPa  DECa  DCPa
//! D   BNEr  CMPj  JAM   DCPj  NOPzx CMPzx DECzx DCPzx CLD   CMPay NOP   DCPay NOPax CMPax DECax DCPax
//! E   CPX#  SBCi  NOP#  ISCi  CPXz  SBCz  INCz  ISCz  INX   SBC#  NOP   SBC#  CPXa  SBCa  INCa  ISCa
//! F   BEQr  SBCj  JAM   ISCj  NOPzx SBCzx INCzx ISCzx SED   SBCay NOP   ISCay NOPax SBCax INCax ISCax
//! ```
//!
//! ## 4. Expanding one byte into a bus trace
//!
//! Each access below consumes one cycle. F and F! read at PC.
//! The byte on every read, including
//! a discard, is the board sample at e (§2). K = $0100+S. P(b) writes b
//! at K then decrements S. Logical SYNC denotes an opcode fetch, even one
//! the CPU discards. Only expose a physical SYNC pin where fitted.
//! \[1]\[2] (official), \[4]\[7]–\[10]\[18] (consensus high, SYNC checked
//! against the netlist).
//!
//! ```text
//! Notation       Kind                              R/W   SYNC
//! F              opcode fetch, PC advances          R      1
//! F!             discarded opcode fetch, PC held    R      1
//! O              operand at PC, PC advances         R      0
//! R(a)           data read (includes pointers)      R      0
//! D(a)           dummy read (includes branch D(W))  R      0
//! D+             dummy PC read, advance (BRK 2)     R      0
//! D(K)           dummy stack read                   R      0
//! D(K)-          dummy stack read, decrement S      R      0
//! W(a,v)         data write of v                    W      0
//! R(E) in RMW    data read, RMW input               R      0
//! W(E,old)       dummy write, RMW old value         W      0
//! W(E,new)       data write, RMW result             W      0
//! P(b)           stack push                         W      0
//! L              stack pull (timing in §5)          R      0
//! V(a)           vector fetch                       R      0
//! ```
//!
//! Address alone never determines kind. D(W) may read the next sequential
//! opcode's address but has SYNC low. IRQ, NMI and the seven-cycle RESET
//! sequence all start with F! followed by D(U). Earlier RES-low activity
//! is outside that sequence (§9). \[7]\[18]
//!
//! For the general memory rows append exactly one tail at effective address E.
//!
//! - Read (all other memory operations, including NOP) uses R(E). A memory
//!   NOP discards this data. An immediate uses O alone after F.
//! - Store (STA/STX/STY/SAX/SHA/SHX/SHY/TAS) uses W(E,source) with §8
//!   overrides. No extra read of E beyond the listed prefix.
//! - Memory RMW (ASL/LSR/ROL/ROR/INC/DEC/SLO/SRE/RLA/RRA/DCP/ISC) uses
//!   R(E) → W(E,old) → W(E,new). Both writes strobe even for equal data.
//!   Use the latched byte despite side effects between transfers. Re-decode
//!   every address on the board, including after a bank switch.
//!
//! ```text
//! Mode      Prefix before tail                     E          Read Store RMW
//! implied/A F D(PC)                                no tail      2    -    -
//! #         F O                                    no tail      2    -    -
//! z         F O                                    z            3    3    5
//! zx/zy     F O D(z)                               wrap8(z+I)   4    4    6
//! a         F O O                                  B            4    4    6
//! ax/ay     F O O [D(Q)]                           B+I          4+c  5    7
//! i         F O D(z) R(t) R(wrap8(t+1))            B            6    6    8
//! j         F O R(z) R(wrap8(z+1)) [D(Q)]          B+Y          5+c  6    8
//! ```
//!
//! Only combinations in §3 exist. z is the single zero-page operand,
//! t = wrap8(z+X), I here is the suffix's index register. B is low then
//! high from O O or the pointer pair. E wraps at 16 bits. Q joins B's
//! high byte to E's low byte. c=1 when E and B differ in page, else 0.
//! Include D(Q) on c=1 for reads and **always** for stores and RMW. Thus
//! an indexed RMW without carry reads the same address twice and modifies
//! the second value. Example LDA $12FF,X with X=1 reads $1200 then $1300.
//! STA at that index reads $1200 then writes $1300. \[2]\[4]\[9]\[10]
//! (consensus high).
//!
//! P bit 5 reads as one in a push. B (bit 4) distinguishes PHP/BRK (one)
//! from IRQ/NMI (zero). Neither is a writable latch. PLP and RTI restore
//! only N,V,D,I,Z,C. \[7]\[8] (consensus high).
//!
//! ## 5. Control, stack and exception cycles
//!
//! Let U be the starting PC, H/L suffixes the high/low bytes of a word,
//! B the word from two operand reads and T the word from the low/high
//! pulls, target or vector reads. See §4 for transfer kinds.
//! \[2]\[4]\[7]–\[10]
//! (official instruction effects, consensus high for transfers).
//!
//! ```text
//! Operation   Cycles  Transfers in order                                     Result
//! JMPa          3     F O O                                                  PC=B
//! JMPp          5     F O O R(B) R((B & $FF00) | wrap8(B+1))                 PC=T
//! JSRa          6     F O D(K) P((U+2)H) P((U+2)L) O                         PC=B
//! RTS           6     F D(PC) D(K) L L D(T)                                 PC=T+1
//! RTI           6     F D(PC) D(K) L(status) L L                            PC=T
//! PHA/PHP       3     F D(PC) P(A or P with B=1)
//! PLA/PLP       4     F D(PC) D(K) L(A or status)
//! BRK           7     F D+ P((U+2)H) P((U+2)L) P(status,B=1) V(v) V(v+1)    PC=T
//! IRQ/NMI       7     F! D(U) P(UH) P(UL) P(status,B=0) V(v) V(v+1)         PC=T
//! RESET         7     F! D(U) D(K)- D(K)- D(K)- V($FFFC) V($FFFD)           PC=T
//! ```
//!
//! For pulls, D(K) reads at entry S. Increment S on completion of that
//! dummy and each nonfinal L. L reads at the resulting K. A held dummy
//! or pull leaves S and K unchanged until completion. The final pull
//! leaves S alone, giving a net increment of one per byte. JSR
//! reads its target high **after** both pushes, so stack aliases matter.
//! JMP ($12FF) takes the high byte from $1200. \[4]\[8]\[9]\[10] (high).
//!
//! Relative branches start F O (2 cycles). Test N clear/set for BPL/BMI,
//! V clear/set for BVC/BVS, C clear/set for BCC/BCS and Z clear/set for
//! BNE/BEQ. Let W=U+2 and T=W+signed 8-bit displacement. False leaves
//! PC=W. True adds D(W) (3 cycles) and, if pages differ, D(W high joined
//! to T low) (4 cycles), then PC=T. Applies in both directions including
//! 16-bit wrap. Target fetch belongs to the next sequence. \[2]\[4]\[7]
//! (official and consensus high).
//!
//! ## 6. Register and ALU effects
//!
//! Only named destinations and flags change. Byte results wrap. NZ means
//! N from bit 7 and Z from equality to zero. \[2] (official), \[4]\[9]\[10]
//! (consensus high for stable undocumented combinations).
//!
//! - LDA/LDX/LDY and PLA load the named register, updating NZ. STA/STX/STY
//!   drive that register. TAX/TAY/TXA/TYA/TSX/TXS copy first to second,
//!   updating NZ except TXS. INX/INY/DEX/DEY increment/decrement and set NZ.
//!   CLC/SEC, CLI/SEI, CLD/SED clear/set C,I,D respectively. CLV clears V.
//!   NOP has no register effect irrespective of length.
//! - AND/ORA/EOR combine A with the operand by AND/OR/XOR into A, updating
//!   NZ. BIT sets Z from zero intersection with A and copies operand bits
//!   7,6 to N,V. CMP/CPX/CPY test A/X/Y minus operand without storing,
//!   setting NZ on the difference and C on unsigned greater or equal.
//! - INC/DEC add/subtract one in memory, setting NZ. ASL/ROL shift left,
//!   LSR/ROR right, on A or memory. C receives the displaced bit. The new
//!   bit is old C for rotates, zero for shifts. Update NZ on the result.
//! - ADC adds A, operand and C. SBC ($E9 and $EB) subtracts operand and
//!   (1−C) from A. Binary result goes to A with NZ, C on carry/no borrow
//!   and V on signed overflow. Decimal overrides follow in §7.
//! - LAX loads A and X together, LAS loads A,X,S with memory AND old S,
//!   both set NZ. SAX stores A AND X. ANC ($0B/$2B) performs AND then
//!   copies N to C. ALR performs AND then LSR A. AXS/SBX subtracts the
//!   immediate from (A AND X) into X with compare flags, ignoring C and D.
//! - SLO, RLA, SRE, RRA apply ASL, ROL, LSR, ROR to memory then ORA, AND,
//!   EOR, ADC respectively using the new byte. Preserve shift carry into
//!   the second operation. DCP decrements then compares A, ISC increments
//!   then subtracts with SBC. The second operation supplies final NZ.
//!   RRA and ISC obey §7. No second bus read for the ALU operation.
//!
//! ## 7. Decimal mode, including invalid digits
//!
//! On MOS use decimal arithmetic iff D=1. Ricoh still sets, stacks, pulls
//! and clears D, but always selects binary arithmetic, including ARR, RRA
//! and ISC. No timing change. \[2] (official valid BCD), \[6]\[8]\[10]\[15]
//! (consensus high for NMOS flags and invalid inputs, Ricoh die analysis).
//!
//! Use wide signed intermediates. Split A and operand M into upper and
//! lower **digits** (0..15). For ADC let l be the sum of low digits and
//! carry-in, h the upper sum plus **one** if l≥10. For each of l,h add
//! six if ≥10 then retain its low four bits. Join corrected h:l into A.
//! C is h≥10 before correction. Z uses the low byte of the unadjusted
//! **binary** sum. N uses bit 3 of h before upper correction. V is set
//! when original A and M signs agree and that N differs from A's sign.
//!
//! For SBC subtract lower digits with borrow-in 1−C. Subtract upper digits
//! with a borrow of one iff the lower difference was negative. Subtract
//! six independently from each negative difference and join their low
//! four bits. C,N,V,Z all come from ordinary binary SBC. Never normalize
//! invalid input digits first. \[6]\[8]\[10] (high).
//!
//! ```text
//! A  op M   C-in    A'   N V Z C    D=1, MOS
//! 79 +  00    1     80   1 1 0 0
//! 89 +  76    1     66   0 0 1 1
//! 2F +  4F    0     74   0 0 0 0
//! BA -  1B    0     98   1 0 0 1
//! 00 -  00    0     99   1 0 0 0
//! ```
//!
//! ARR ($6B) forms m=A AND immediate, then rotates m right through C into
//! r. NZ refer to r, V to XOR of r bits 6 and 5. Binary A=r and C=r bit 6.
//! In decimal mode adjust each digit of r separately by adding six modulo
//! 16 when the **corresponding digit of m plus its own low bit** exceeds
//! five. C reports upper adjustment. Keep the pre-adjustment NZV.
//! \[4]\[8]\[10]\[11] (consensus high).
//!
//! ## 8. Unstable operations and JAM
//!
//! These deterministic profile choices may vary on real parts.
//! \[8] contains generated cases. Static source comparison
//! uses normal execution, no debugger traps, random register overrides or
//! developer timing options. The netlist probes below used \[18].
//!
//! - ANE/XAA ($8B) loads A with `(A | k) & X & immediate`. LXA ($AB)
//!   loads A and X with `(A | k) & immediate`. Both set NZ. Use k=$EE for
//!   both on all three profiles, also across holds. Of all 256 masks this
//!   alone fits all 10,000 rows per opcode per set \[8]. Stella agrees.
//!   `Gopher2600` uses zero for LXA, MAME effectively uses zero for ANE and
//!   $FF for LXA, `Mesen2` effectively uses $FF for LXA. The Ricoh contract
//!   follows `nes6502` here. `AccuracyCoin` deliberately tolerates differing
//!   masks. \[9]–\[11]\[13]\[14] (high for corpus, medium for hardware,
//!   U-1400). For LAS follow Stella, `Gopher2600` and `Mesen2` (§6), despite
//!   MAME forcing X=$FF and `ORing` $51 into A.
//! - For SHA/AHX ($93/$9F) and TAS/SHS ($9B) let G=A AND X. TAS also
//!   sets S=G at the final write. For SHX ($9E) G=X and SHY ($9C) G=Y.
//!   No flags change. Use §4's B,E,Q, with H=wrap8(high(B)+1).
//!   In all cases D(Q) precedes the write.
//! - **6502, 6507 and Ricoh** normally drive G AND H. Write to E without
//!   carry. On carry replace E's high byte with G AND H, keeping E's low
//!   byte. Apply the 6507 pin mask last. This agrees with all 50,000 final
//!   writes per set \[8], MAME \[9] and the pinned NMOS netlist \[18].
//!   Stella and `Gopher2600` \[10]\[11] keep E and mask with the adjusted
//!   page plus one. Follow the shared NMOS die and CPU oracle \[3]\[16]\[20]
//!   (high for the model, medium for individual packages, U-1401).
//! - If **that D(Q) was held**, write G unmasked to the same destination.
//!   Latch that fact on the first denied attempt, retain it across stops
//!   through the write and clear it for the next operation. Earlier holds
//!   and longer granted cycles do not qualify. On Ricoh this hold is DMA.
//!   `Mesen2` agrees on the write \[13]. `AccuracyCoin` distinguishes other
//!   SHA/TAS high-byte outcomes including dependence on X alone \[14].
//!   Medium for Ricoh revisions (U-1402). SST has no stalls.
//! - Netlist witness \[18] (die-derived, high). SHX $12FF,Y with X=$0F,
//!   Y=1 reads $1200 then writes $03 to $0300. With RDY low during the
//!   dummy, the first attempt still drives $1200. Subsequent read clocks
//!   through release drive $0300, then the write drives $0F at $0300.
//!   With base $12FE both read and write addresses stay $12FF, data $03
//!   normally or $0F after a hold. In both cases holding the preceding
//!   operand instead must leave the data mask intact.
//! - Keep the original dummy request identity across the hold. Expose the
//!   **current pin address** separately. For these stores use the final
//!   write address on repeated dummy reads through release, without a new
//!   CPU proposal. Boards decide which strobes reach devices or are hidden
//!   by another master (§10). The netlist showed the same pattern for all
//!   five opcodes with G=$0F and index 1. Generalizing to other inputs and
//!   packages remains subject to U-1401/U-1402.
//! - **JAM/KIL** has no finite cycle count. F, D(PC), D($FFFF),
//!   D($FFFE), D($FFFE), then D($FFFF) indefinitely. Preserve PC=U+1
//!   for observation. No retirement, polling or new opcode, even after
//!   IRQ/NMI. Reset escapes. Keep the board running. \[8]\[9]\[18]
//!   (consensus high for halt and bus pattern, PC convention from SST).
//!   Stella's invalid-instruction error, `Gopher2600`'s idle loop and
//!   `Mesen2`'s repeated opcode are host treatments of the halt. Use the
//!   bus oracle for visible reads \[10]\[11]\[13]\[16].
//!
//! ## 9. Interrupt recognition, reset and cold state
//!
//! 1. At each completion use the board's φ2 samples (§2). The core
//!    detects active-low IRQ level and high-to-low NMI transitions from
//!    successive samples. Detector outputs are available the following
//!    φ1. NMI stays pending until taken, needs a high sample before another
//!    fall and wins over IRQ. IRQ is level sensitive and needs I clear.
//!    A winning NMI does not queue a losing IRQ. \[1]\[7]\[13] (consensus high).
//! 2. Normally use the **penultimate** cycle's line sample for the final
//!    cycle's decision, including any page penalty. A hit substitutes the
//!    §5 sequence for the next instruction. CLI, SEI and PLP poll with old
//!    I, so CLI can let one instruction through and SEI can still admit
//!    IRQ. RTI restored P on cycle 4, so the cycle 5 sample uses restored I.
//!    Test both directions of each I change. \[7]\[13] (high).
//! 3. Branches always use cycle 1, never cycle 2. A taken same-page
//!    branch adds no poll. A crossing branch also uses cycle 3 before
//!    fixing the high byte. Keep a hit at either point even if IRQ rises
//!    again. An edge too late for the last poll waits through the target
//!    instruction. Test pulses at each of cycles 1–4. \[7]\[18] (high).
//! 4. Select v after cycle 4. Normally v=$FFFE for IRQ/BRK and $FFFA for
//!    NMI. A pending NMI through cycle 4 of IRQ or BRK hijacks **both**
//!    vector reads without changing return PC or stacked B. Consume that
//!    edge once. A later edge cannot split the vector. A preaccepted IRQ
//!    over a fetched BRK discards the fetch (B=0), whereas IRQ during a
//!    committed BRK cannot redirect its vector. Push old I, set I on
//!    vector low, leave D alone. No ordinary poll during entry. Run at
//!    least one handler instruction before servicing a later edge. Test
//!    NMI on cycles 4 and 5 for both frames. \[1]\[7]\[13] (high).
//! 5. Accepted reset overrides JAM and interrupt dispatch. Discard pending
//!    interrupt decisions. During §5's seven reads S decreases by three,
//!    I becomes one and warm reset preserves A/X/Y and C/Z/D/V/N. Count
//!    from the first reset F! after release. While RES is asserted the
//!    board advances time. Once reset is accepted, issue no
//!    new CPU transfers until that F! and preserve irrevocable effects per
//!    \[17]. Pre-entry pin activity, including any release delay, is board
//!    time. Netlist reads during reset make external strobes an open
//!    question (U-1404).
//!    Stella initializes state and reads the vector directly. For reset
//!    bus traffic follow `Visual6502` and MAME \[7]\[9]\[10]\[18] (high).
//! 6. Do not rely on cold A/X/Y, pre-reset S or PC, or C/Z/D/V/N on
//!    generic MOS or VCS. The session supplies undefined inputs from its
//!    recorded seed **before** the sequence, including the first dummy
//!    address. S=$00 then yields $FD. Power cycles the VCS, Game Reset
//!    is a console input. \[10]\[16] (project policy). For Ricoh use
//!    A=X=Y=S=0 and C=Z=D=V=N=0 before cold entry as the NES-CPU-07
//!    RP2A03G baseline \[7] (hw-measured for that board, medium when
//!    extended to other revisions). Pre-vector PC remains unspecified.
//!
//! ## 10. RDY timing and dedicated test matrix
//!
//! For the 6502, 6507 and Ricoh RDY profiles the board samples RDY during
//! φ2 following a legal change in φ1. Low on a read withholds grant for
//! that attempt. Retain the logical proposal, direction and kind through
//! every low sample. The **first high sample** allows the pending read
//! to proceed with that cycle's data, delivered at completion (§2).
//! A low pulse confined to writes has no delayed effect. If it persists,
//! every consecutive write completes, then the first read holds. \[1]
//! (official), \[4]\[10]\[12] (consensus high).
//!
//! These profiles do not advance the microsequence or take interrupts
//! during holds. Where connected, the board supplies line samples at each
//! held clock's sample instant. Update the NMI detector and retain a pending
//! edge, use live IRQ on resumed polling and preserve decisions already taken
//! (medium, U-1403). On a plain bus the held read remains driven subject to
//! §8's pin change. Board logic owns physical strobes on wait clocks,
//! including Ricoh DMA repeats \[12].
//! For VCS WSYNC use Stella's wait before the next read, without additional
//! device callbacks during the wait. `Gopher2600` checks between instructions,
//! MAME adjusts remaining time at WSYNC. Test the finer read boundary even
//! within an instruction. \[9]–\[11] (single-source (Stella), medium, U-1403).
//!
//! The following are synthetic acceptance vectors derived from §§2–9 and
//! \[1]\[10]\[12]\[17]. Cycle numbers start at F=1. For each read listed,
//! hold separately for 1, 2 and 7 clocks, then release. Vary returned data
//! on each attempt. Compare with the unstalled trace using only release
//! data for the CPU, allowing the explicit §8 held-dummy changes.
//! Assert constant pending identity, zero CPU progress
//! during each wait, exact elapsed board ticks and one completion. Repeat
//! with stop/save/load in every held phase and on release.
//!
//! ```text
//! Probe                                  Expected boundary or invariant
//! LDA #imm, NOP                          hold 1 or 2, no extra PC increment
//! LDA $12FF,X X=1                        4 holds $1200, 5 holds $1300
//! STA $12FF,X X=1                        4 may hold, 5 writes despite low
//! INC $02 (WSYNC), old=$7F               3 read, 4 writes $7F, 5 writes $80
//!   WSYNC asserted by write 4            next F held if still low after 5
//!   release before next F                no deferred hold or lost write
//! ASL $1200,X X=0                        4 dummy, 5 data, 6/7 both write
//! PHA / PLA with S=$00                   push 3 wraps S, pull 3/4 hold separately
//! JSR with RDY low from 4                4 and 5 push, 6 holds target high
//! BRK with RDY low from 3                3–5 push, 6 holds vector low
//! RTI / RTS                              hold 2–6 singly, no repeated S change
//! BNE false / true same / true crossing  hold 1–2 / 1–3 / 1–4, retain poll sites
//! BNE at $12FD, offset +2, Z=0           3 reads $12FF, 4 reads $1201, next F $1301
//! RESET / JAM                            hold each read, resume same sequence
//! SHX example §8                         hold 3 vs 4, check repeat pins and write
//! Lynx synthetic write, hold 2 ticks     §2 grant 2, strobe 8, finish 10
//! ```
//!
//! Also pulse low for exactly each individual write, then span the entire
//! write train and two read attempts. Verify no duplicate push or RMW,
//! no stall in the first case, exactly two wait clocks in the second.
//! Inject NMI and a short IRQ during a held read. Use a held opcode fetch
//! of a two-cycle NOP with I clear. A pulse gone before release must not
//! qualify as a live IRQ. A latched NMI must vector after that instruction.
//! For 6507 ensure both lines have no effect. \[1]\[7]\[12]\[17] (test contract).
//!
//! ## 11. `SingleStepTests` harness and additional oracles
//!
//! Harness contract \[8]\[15]–\[17]. JSON, serde and test memory belong in
//! `crates/top-vectors`, never this crate. Pin both sets in one
//! `corpus/singlestep/m6502.sha256`. Start with `# Source` (URL),
//! `# Commit` (pinned SHA) and `# Licence MIT` comments as in `m68000.sha256`
//! \[8]\[17]. Use SHA-256, two spaces and the relative path per file,
//! `6502/v1/00.json` through `ff.json` and likewise `nes6502/v1`. Verify
//! digests before running. The Lynx variant above defines the CMOS manifest.
//!
//! - Use `6502` for full NMOS and the 6507 execution profile, `nes6502` for
//!   both Ricoh profiles. Supply flat 64 KiB sparse RAM on **logical**
//!   addresses to isolate the CPU. Separately test physical 6507 aliases
//!   (e.g. $1FFF and $FFFF), vectors and absent pins with board decode on.
//! - Start at the supplied PC and registers with lines inactive, RDY high.
//!   Load only initial RAM. Reject missing read data. Writes may introduce
//!   final-only cells. Compare every address, byte and direction in order,
//!   cycle count, final PC/S/A/X/Y, six live P bits and all specified final
//!   RAM. Check stacked P exactly. Detect extra transfers and writes even
//!   to ignored addresses. Stop before next F. For JAM compare the finite
//!   trace as a prefix (11 reads for $02), then require persistent halt
//!   and reset recovery separately. SST has no access kinds or pin changes.
//!   Supplement with §§4–5 and §§8–10 traces.
//! - Require `m6502.exceptions.tsv`, `m6507.exceptions.tsv` and
//!   `rp2a03.exceptions.tsv` (both Ricoh profiles) beside the manifest.
//!   See the Lynx variant above for `m65sc02.exceptions.tsv`. Follow the 68000/Z80
//!   precedent \[17]. Each empty file must exist with just the SPDX
//!   comment and `# selector<TAB>reason` header as written.
//!   Future rows separate selector and cited reason by one literal tab.
//!   Pin exact hit counts per selector and input file in runner tests.
//!   Reject any count mismatch, unknown selector or unlisted difference.
//!   All three start empty. No mask, crossing-store or final RAM waivers.
//!
//! Klaus Dormann suite \[15] (single-source, high as regression tests).
//! For full NMOS in flat RAM, functional image SHA-1
//! `55c9ab5b137c8ced3c666bfdb55c8285782baad9` loads at zero, starts at
//! $0400 and succeeds in the $3469 self-loop. Other traps or timeout fail.
//! Bruce Clark's decimal test in that suite ships as source, SHA-1
//! `cce00e7892ff03ec0c3ecd3c2129436770c4372f` (unmodified file, **not**
//! a binary digest). Start at $0200, stop at DONE before its CMOS stop
//! byte and require ERROR ($000B) zero. Select CPU type 0, allow invalid
//! digits and test both carry inputs. Defaults check A and C only.
//! For the full flag build copy that source to `decimal.a65`, changing
//! only `chk_n`, `chk_v` and `chk_z` from 0 to 1. Keep `cputype=0`,
//! `vld_bcd=0` and A/C checks enabled. Use Frank Kingswood's AS65 1.42
//! from the pinned suite \[15], `as65 -l -z -odecimal.bin decimal.a65`
//! (default NMOS binary output, zero fill). Hash the entire output file
//! with SHA-1, without a load prefix or extra padding. Neither decimal
//! oracle is a Ricoh pass criterion.
//!
//! # Known unknowns
//!
//! - U-1400 — ANE/LXA masks by die and bus history. Use $EE.
//! - U-1401 — 6507 high-byte corruption on crossing stores. Use the shared NMOS rule.
//! - U-1402 — Ricoh SHA/TAS variation and DMA overlap. Use §8.
//! - U-1403 — held-read strobes and pending edges. Use §10.
//! - U-1404 — pre-entry reset bus activity. Use the §9 boundary.
//! - U-1800 — 7800 divider edges at speed transitions. Use the per-access profile.
//! - U-1801 — 7800 INPT aperture. Capture on the final master tick of the slow cycle.
//! - U-1802 — MARIA bus handoff through a SALLY write. Finish the active cycle.
//! - U-1803 — 7800 divider phase during DMA and at release. Use the continuing clock grid.
//! - U-1900 — SALLY `/HALT` sample point. Use the cycle boundary.
//! - U-1901 — NMI pulse wholly inside halted cycles. Latch it.
//! - U-1902 — NMI lost at the IRQ/BRK status push. Drop the edge.
//! - U-1903 — SALLY unstable stores across holds. Keep the mask.
//!
//! - U-2200 — Lynx CPU bit-op fitting and revision boundary.
//! - U-2201 — $CB/$DB decode and wake behavior by revision.
//! - U-2202 — Reserved NOP strobe addresses and timing.
//! - U-2203 — Decimal and RMW extra-cycle strobes.
//! - U-2204 — Indexed timing, indirect JMP and bit-branch strobes.
//! - U-2205 — IRQ phase and BRK collision.
//! - U-2206 — Reset entry and pre-vector bus activity.
//! - U-2207 — Page-stream exceptions and DTACK phase.
//! - U-2208 — DMA/refresh ownership and row reopen phase.
//! - U-2209 — Suzy sleep/wake handoff and wake races.
//!
//! # References
//!
//! 1. MOS Technology, [MCS6500 Hardware Manual, Jan 1976](https://bitsavers.trailing-edge.com/components/mosTechnology/6500-10A_MCS6500hwMan_Jan76.pdf),
//!    §§1.3.1–3, 1.4.1.2.8–10 and 1.4.2, pp. 37–44.
//! 2. MOS Technology, [MCS6500 Programming Manual, Jan 1976](https://bitsavers.trailing-edge.com/components/mosTechnology/6500-50A_MCS6500pgmManJan76.pdf),
//!    chapters 5–6 and appendices A–F, especially E.6–9 (PDF pp. 240–243).
//! 3. MOS Technology, [1982 Data Catalog](https://bitsavers.trailing-edge.com/components/mosTechnology/_dataBooks/1982_MOS_Technology_Data_Catalog.pdf#page=34),
//!    MPS 6500 pin diagrams, PDF pp. 33–34.
//! 4. John West and Marko Mäkelä, [NMOS 65xx instruction notes](https://www.nesdev.org/6502_cpu.txt),
//!    `64doc` rev 1.8, `6502_cpu.txt:61–114,269–355,524–535,560–807,843–1310`.
//! 5. `NESdev`, [CPU unofficial opcodes, Arrangement](https://www.nesdev.org/w/index.php?oldid=23975).
//! 6. `NESdev`, [CPU clock](https://www.nesdev.org/w/index.php?oldid=24046)
//!    and `Visual6502`, [decimal tests and RP2A03G die](https://www.nesdev.org/w/index.php?oldid=19143).
//! 7. `NESdev`, [CPU interrupts](https://www.nesdev.org/w/index.php?oldid=21632),
//!    [power-up measurements](https://www.nesdev.org/w/index.php?oldid=22091)
//!    and Michael Steil, [Visual6502 reset trace](https://www.pagetable.com/?p=410).
//! 8. [SingleStepTests 65x02](https://github.com/SingleStepTests/65x02/tree/2f6980a2d95757486c7bee24355c360e40e2a224),
//!    `README.md:7–20`, `6502/README.md:7–39`, `nes6502/README.md:3–41`.
//!    `LICENSE:1–5` (MIT). Both sets `v1/{02,8b,93,9b,9c,9e,9f,ab}.json` (10,000 cases each),
//!    NMOS `v1/{00,20,28,40,60,69,6b,e9}.json` (examples).
//! 9. [MAME](https://github.com/mamedev/mame/tree/c94e98df8fa5e863db1cd7eca379200a96936d6a),
//!    `src/devices/cpu/m6502/` files `m6507.cpp:7–25`, `m6502.cpp:164–314`,
//!    `om6502.lst:322–353,747–760,1187–1207,1439–1452,1931–2000,2208–2246,2286–2295`.
//!    `src/mame/atari/a2600.cpp:264–269,606–610,639–643`, `src/mame/atari/tia.cpp:976–984`,
//!    `src/devices/bus/vcs/rom.cpp:120–133`.
//! 10. [Stella](https://github.com/stella-emu/stella/tree/d3b63f664e7a9ea77f19bd7d568ac2fef88d0137),
//!     under `src/emucore/` see `M6502.cxx:67–115,151–199,364–372`,
//!     `M6502.m4:64–310,398–490,531–544,625–630,680–704,745–751,882–937,949–973,2179–2210`,
//!     `tia/TIA.cxx:288,629–631,1634–1642`.
//! 11. [Gopher2600](https://github.com/JetSetIlly/Gopher2600/tree/ad4c8d52bc797dff10d2a2c8e95a0de679235fa2),
//!     `hardware/cpu/cpu.go:99–106,151–154,599–618,1489–1497,1520–1607,1693–1747`,
//!     `hardware/tia/tia.go:195–199,293–299`.
//! 12. `NESdev`, [DMA, halt and repeated reads](https://www.nesdev.org/w/index.php?oldid=23450).
//! 13. [Mesen2](https://github.com/SourMesen/Mesen2/tree/b9fa69ddc6d0a331fb103fdb5eef6904305703c2),
//!     `Core/NES/NesCpu.cpp:33–35,178–238,294–320,327–361,571–580`,
//!     `Core/NES/NesCpu.h:432–448,693–700,716–800`.
//! 14. `100thCoin`, [AccuracyCoin](https://github.com/100thCoin/AccuracyCoin/tree/1de8bbccff1487e16a247c1f03627b515823df7d),
//!     `README.md:167–181,813–816`, `AccuracyCoin.asm:5590–5624,5668–5672,5882–5904,6167–6274,6411–6474`.
//!     Image SHA-1 `25d15a6ad784ae4b7ea398f0f2a15d321fc015a0`, author's
//!     expectations only, no hardware run claimed.
//! 15. Klaus Dormann, [functional tests](https://github.com/Klaus2m5/6502_65C02_functional_tests/tree/7954e2dbb49c469ea286070bf46cdd71aeb29e4b),
//!     `bin_files/6502_functional_test.lst:739–740,13376–13377` and Bruce
//!     Clark, `6502_decimal_test.a65:1–37,41–70,104–121,258–307`.
//!     See `readme.txt:13–22` and `as65_142.zip` files `readme.txt:1–5`,
//!     `as65.man:60–70,79–82,90–94,116–124` for AS65 and binary options.
//! 16. `TopEmu`, [M-A26 D1–3, D9–10 and R-6502](https://plans.paulo.dev/p/m-a26-atari-2600-bb8cffbe),
//!     [M-NES #353](https://github.com/Tower-of-Power/topemu/issues/353),
//!     R-6502 shared interface requirements and M-LYNX amendment.
//! 17. `TopEmu`, `docs/adr/0013-debugger-stop-and-replay.md:94–111,215–241,299–316`
//!     and `corpus/singlestep/{m68000,z80}.exceptions.tsv:1–6`,
//!     `corpus/singlestep/m68000.sha256:1–4`.
//! 18. `Visual6502`, [timing states, branches and forever instructions](https://www.nesdev.org/w/index.php?oldid=19269),
//!     Michael Steil, [perfect6502](https://github.com/mist64/perfect6502/tree/09fc542877a84318291aa42dab143a3e2c3db974),
//!     `README.md:1–12`, `perfect6502.c:134–195`, `netlist_6502.h:66,106–107,157–159,177`.
//!     R-6502 probes (2026-12-17) used `clang-repl` with padded host
//!     allocations, unchanged netlist and clock logic. Sample address,
//!     data, R/W and SYNC (node 539) after each rising clock. For §8 start
//!     at $0200 in NOP-filled RAM, set index 1 and source $0F (both A and X
//!     for SHA/TAS), use bases $12FE and $12FF, pointer $80 for $93.
//!     Drive RDY low in φ1 of the dummy for 0, 1 or 2 clocks, also 7 on
//!     SHX. For SYNC compare BRK, taken BEQ at $02FC with displacement +3,
//!     IRQ or NMI after CLI, and reset entry. These are model observations.
//! 19. `TopEmu`, [M-NES timing](https://github.com/Tower-of-Power/topemu/pull/789#issuecomment-7794612977),
//!     [M-A52 and M-A78 interface request](https://github.com/Tower-of-Power/topemu/pull/789#issuecomment-7794618087),
//!     [Sally HALT #447](https://github.com/Tower-of-Power/topemu/issues/447),
//!     [7800 D2](https://github.com/Tower-of-Power/topemu/issues/535)
//!     and [per-access timing #569](https://github.com/Tower-of-Power/topemu/issues/569).
//! 20. Bruce Tomlin, [6507 bonding, 24 October 2004](https://forums.atariage.com/topic/59510-why-the-6507-in-the-2600-in-fact-why-the-6507-at-all/),
//!     and [Conventional Memory, MOS 6507](https://conventionalmemory.io/history/mos-6507/),
//!     secondary evidence for shared CPU logic. See also `docs/process/CLEAN-ROOM.md:82`
//!     for the NMOS CPU oracle.
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]
//! 21. Ignacio Sanchez, [Gearlynx CPU](https://github.com/drhelius/Gearlynx/tree/29d44b8045c45575d1b587188a3d3d2b8dc56ea9/src),
//!     `m6502_functors.cpp:23–34,308–350`, `m6502_timing.h:25–105`,
//!     `m6502.cpp:147–190`, `m6502_inline.h:32–109,125–157,178–241,287–383`,
//!     `m6502_opcodes.cpp:35–45,113–117,270–276,416–426,447–451,495–499,543–547,567–571,591–595,764–768,904–908,1264–1268,1360–1370,1450–1459,1559–1587`,
//!     and `m6502_opcodes_inline.h:27–69,90–118,120–169,254–258,312–364,384–405`.
//! 22. Ignacio Sanchez, [lynx-tests research pin](https://github.com/drhelius/lynx-tests/tree/a920f01164d37edff94939993fbc0551e5b7000b),
//!     `lynx-page-mode.md:7–99,119–182,205–242`,
//!     `lynx-video-timing.md:65–80,184–219`, and `README.md:52–64,123–137`.
//!     The guide's reported hardware observations carry their own evidence.
//!     Agreement between its test source and Gearlynx has one author.
//! 23. [laoo/Felix](https://github.com/laoo/Felix/tree/f5a9cda3d056ac5484fc0a3600dae4d574c62dc9/libFelix),
//!     `CPU.cpp:411–424,441–509,1770–1780,1960–1995,2077–2128`,
//!     `CPUState.cpp:51–112`, `Opcodes.hpp:216–231,263–295`,
//!     `Core.cpp:167–178,219–226,365–424,491–506,559–577`,
//!     and `Mikey.cpp:354–363`.
//! 24. [LLeny/holani](https://github.com/LLeny/holani/tree/7871f5cc6a26cf458f1adaaf54c4ccbd3ab3e338/src)
//!     (Stage 1 only), `mikey/cpu.rs:21–110,114–138,288–368,529–614,638–647,1191–1195,1285–1291,1843–1844,1940–1944,2124–2125`,
//!     `mikey/mod.rs:268–339,365–395,671–683` and `consts.rs:40–46,59`.
//! 25. Western Design Center, [W65C02S datasheet, 16 February 2024](https://www.wdc65xx.com/wdc/documentation/w65c02s.pdf),
//!     §§3.4–3.6, 3.10–3.11, 3.15–3.16, 5 and 7, especially tables
//!     5-2 and 7-1. Official WDC evidence for the comparison CPU.
//! 26. Epyx/Atari, Handy Hardware Specification, [§4 CPU/ROM](https://www.monlynx.de/lynx/lynx4.html)
//!     (CPU cycle timing, ROM and CPU sleep) and [Appendix 2 Hardware Addresses](https://www.monlynx.de/lynx/hardware.html)
//!     (MAPCTL, SUZYBUSEN, SPRGO, SDONEACK and CPUSLEEP).
//! 27. [SingleStepTests 65x02 WDC set](https://github.com/SingleStepTests/65x02/tree/2f6980a2d95757486c7bee24355c360e40e2a224/wdc65c02),
//!     `README.md:1–41`; `v1/00.json` through `v1/ff.json` (array ordinal
//!     for identity, with `cb.json` and `db.json` empty at this pin).
//!     Example traces in `v1/{04,07,0f,1e,44,54,5c,69,6c,7c,dc,e9,ea,fc}.json`.
//! 28. Legacy comparison, [MAME](https://github.com/mamedev/mame/tree/043dda967f580d5d926124c2f866b9e5ce46f663),
//!     `src/mame/atari/lynx.cpp:78–83`, `src/devices/cpu/m6502/g65sc02.cpp:18–31`;
//!     [Mednafen 1.32.1](https://mednafen.github.io/releases/#1.32.1),
//!     `src/lynx/c65c02.cpp:427–431,799–803,862–866`.
//! 29. Ignacio Sanchez, [Gearlynx board model](https://github.com/drhelius/Gearlynx/tree/29d44b8045c45575d1b587188a3d3d2b8dc56ea9/src),
//!     `gearlynx_core_inline.h:31–53`, `bus.h:48–56`,
//!     `memory.cpp:87–102,265–290`, `memory_inline.h:46–79,125–206`,
//!     `mikey.h:285–286`, `mikey.cpp:831–838`,
//!     `mikey_inline.h:457–476,1641–1655,2033–2045`,
//!     `lcd_screen.h:99–101`, `lcd_screen_inline.h:40–49,147–177`,
//!     `suzy_inline.h:85–143,719–730,1592–1621`.
//!     Published `DSLogic` captures at the same pin.
//!     [Lynx II page mode](https://github.com/drhelius/Gearlynx/blob/29d44b8045c45575d1b587188a3d3d2b8dc56ea9/tests/logic-analyzer/lynx2-mikey-page_mode.dsl)
//!     and [Lynx II display 158/41/104](https://github.com/drhelius/Gearlynx/blob/29d44b8045c45575d1b587188a3d3d2b8dc56ea9/tests/logic-analyzer/lynx2-mikey-refresh_rate-158_041_104.dsl).
//! 30. Ignacio Sanchez, [lynx-tests 1.4.9 source](https://github.com/drhelius/lynx-tests/tree/b583dc43d532d3c41563a6fa35420614fbcead89)
//!     and [release](https://github.com/drhelius/lynx-tests/releases/tag/1.4.9),
//!     `cpu/main.c:19–72`, `cpu/tests.s:58–82,144–926`,
//!     `page-mode/main.c:18–26`, `page-mode/tests.s:69–317`,
//!     `sdoneack/main.c:18–44`, `sdoneack/tests.s:458–569`.
//! 31. Atari, [400/800 Field Service Manual, May 1983](https://archive.org/details/atari400800fieldservicemanualmay1983),
//!     text PDF SHA-1 `aa001ece301382265aa6598c4cbd343003b13558`, CPU board
//!     schematic, Figure 2-12, p. 2-17 (PDF p. 55: Z302, Z301, Z303/Z304).
//!     [Updated System Service Manual](http://atariverse.com/files/technical/Atari%20400-800%20Field%20Service%20Manual%20(Updated).pdf),
//!     SHA-1 `0466d964268f20b1e77941feaec1b6e1ab541aac`, pp. 4-6 (RDY) and
//!     4-7 (HALT and ANTIC DMA), and p. 5-26 (Z301, Z302).
//! 32. Atari, [CX5200 Field Service Manual, Rev. 4, July 1983](https://gamingdoc.org/wp-content/uploads/2021/03/atari_cx_5200_field_service_manual.pdf),
//!     SHA-1 `c59bb0c2f0cd46561f7fe753496bf75e7617cabf`, motherboard
//!     schematics Figure 2-2A, p. 2-4 (PDF p. 22, four-port) and Figure 2-9,
//!     p. 2-21 (PDF p. 33, two-port), with the MPU and ANTIC pin lists in
//!     Figures 1-3 and 1-4.
//! 33. Avery Lee, [Altirra Hardware Reference Manual](https://virtualdub.org/downloads/Altirra%20Hardware%20Reference%20Manual.pdf),
//!     2026-01-02 edition, SHA-256
//!     `1909927618a7f4a6771d2dc7ef1785ba9b13453edba57122165f57c1504d1c89`,
//!     PDF pp. 30, 32, 43, 45, 47–48, 51–52, 75–78 and 123.
//! 34. Avery Lee, [Altirra 4.40 source](https://virtualdub.org/altirra.html),
//!     under `src/Altirra/`: `source/simulator.cpp:3344–3356,5492–5494`,
//!     `h/antic.h:396–405,627`,
//!     `source/cpu.cpp:657,1453–1460,1675–1690,1861–1885,2100–2150`,
//!     `source/cpu6502.cpp:20–50`, `h/cpumachine.inl:267–300,499–579,847,875`,
//!     `source/cpu6502ill.cpp:390–393,462–467`, `source/settings.cpp:854`.
//! 35. [Atari800](https://github.com/atari800/atari800/tree/c85992c782f0ba04133e437e7d676b9f409c9936),
//!     `src/antic.c:4039–4078`, `src/cpu.c:374–395,588–620`,
//!     `src/antic.h:54–62`.
//! 36. [MAME](https://github.com/mamedev/mame/tree/83e7f7b5b91124bb5ce351468b944e8415277726),
//!     `src/mame/atari/antic.cpp:1242–1245,1957–1963`,
//!     `src/mame/atari/atari400.cpp:2060,2311`.
//! 37. Atari, [*7800 Software Guide*](https://www.atarihq.com/danb/files/7800%20Software%20Guide.pdf),
//!     PDF pp. 1–3, 21, and [community revision 1355](https://7800.8bitdev.org/index.php?title=7800_Software_Guide&oldid=1355),
//!     Appendix 3 (CPU alignment and DLI).
//! 38. Eagle, [*MARIA chip summary*](https://www.7800tools.com/maria_chip_summary_en.html),
//!     verified blocks table, Control (sheets 18–19) and Clock (sheet 50).
//! 39. [A7800 v5.2](https://github.com/7800-devtools/a7800/tree/4dbf85ea90fb79dbf76cb1e8184f2ac8cd205dd2),
//!     `src/mame/drivers/a7800.cpp:240–260,275–334,335–399,407–425,459–485,503–509,1200–1208`,
//!     `src/mame/video/maria.cpp:314–326,401–444,486–488`.
//! 40. [MAME](https://github.com/mamedev/mame/tree/492ba87b59b1c76884736f05c209c36cf4d59270),
//!     `src/mame/atari/a7800.cpp:1402–1418` (A7800's shared lineage).
//! 41. [Atari7800 MiSTer FPGA core](https://github.com/MiSTer-devel/Atari7800_MiSTer/tree/7bd1fde6a0c17afcbff4c6a22536432bd16d7a29),
//!     `rtl/Maria/control.sv:64–103`, `rtl/Maria/maria.sv:138–150,188–235`,
//!     `rtl/6502/sally.sv:46–88,99–117,132–179`, `rtl/top.sv:299–301,1319–1325`.
//! 42. [js7800](https://github.com/raz0red/js7800/tree/2c1b91468a63dc56b6a2350c5dd3e585ed10dffe),
//!     `src/js/prosystem/Memory.js:134–147,285–316,351–363`,
//!     `src/js/prosystem/ProSystem.js:158–171,215–238,314–350,369–385`.
//! 43. [ProSystem libretro](https://github.com/libretro/prosystem-libretro/tree/8a88014287c7a01cd568067e5a557d0a2b2a051f),
//!     `core/ProSystem.c:79–119`.
//! 44. `TailChao`, [SALLY/MARIA bus handoff scope capture](https://forums.atariage.com/topic/285921-bupsystem/#findComment-4201687),
//!     2019-01-20, and the [7800 development wiki's bankset timing note](https://7800.8bitdev.org/index.php/Bankset_Bankswitching).
//! 45. Atari, [7800 NTSC board schematic](https://atariage.com/7800/archives/schematics_ntsc/Schematic_7800_NTSC_High.html),
//!     SALLY and MARIA pin nets.

mod alu;
mod bus;
mod cpu;
mod decode;

pub use bus::{AccessKind, BusError, Direction, GrantPins, Lines, Proposal, Timing, Transfer};
pub use cpu::{
    Cpu, DebugPokeError, DebugRegister, M65sc02, M65sc02BitOps, M6502, M6507, Profile, Registers,
    Rp2a03, Rp2a07, Sally, Snapshot,
};

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_65sc02;
