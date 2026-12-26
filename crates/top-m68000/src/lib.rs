// SPDX-License-Identifier: MPL-2.0
//! Motorola MC68000 (MC68000 / MC68HC000) — 16/32-bit microprocessor with an
//! external 16-bit data bus, a 24-bit external address space (`A23-A1` plus
//! `/UDS` and `/LDS`), and 32-bit internal registers and address arithmetic.
//! This crate holds the generated micro-program tables (`tables.rs`, generated
//! from `microprogram.json` by the tablegen tool; see the crate README for
//! regeneration) and the hand-written engine and actions that execute them.
//! The hardware behaviour below was written for the Mega Drive main CPU and
//! the Mega CD sub-CPU instantiations; board-specific wiring is called out
//! where it differs.
//!
//! # Used in
//!
//! ## 1. System Integration: Mega Drive Main CPU vs Mega CD Sub-CPU
//!
//! Both the Mega Drive main processor and the Mega CD sub-processor are Motorola MC68000-architecture 16/32-bit microprocessors (external 16-bit data bus, external 24-bit address space via `A23–A1` + `/UDS` + `/LDS`, 32-bit internal registers and address arithmetic). Mega Drive boards ship with discrete NMOS MC68000, CMOS MC68HC000, or an ASIC-integrated 68000 core (e.g., FC1004/FF1004/FJ3002/315-5660/315-5700); Mega CD boards ship with a discrete 12.5 MHz MC68000/MC68HC000 sub-CPU.
//!
//! ### 1.1 Clocking and Bus-Pin Strapping
//!
//! | Property / Pin | Mega Drive Main 68000 | Mega CD Sub-68000 | Confidence |
//! |---|---|---|---|
//! | Master oscillator (`MCLK`) | NTSC: 53.693175 MHz; PAL: 53.203424 MHz | 50.000000 MHz (Mega CD crystal) | `official` |
//! | CPU clock (`CLK`) | `MCLK / 7` (NTSC: 7.670454 MHz; PAL: 7.600489 MHz) | `50 MHz / 4` = 12.500000 MHz | `official` |
//! | E-clock (`E`) | `CLK / 10` (6 clocks low, 4 clocks high; ~767.05 kHz NTSC / ~760.05 kHz PAL) | `CLK / 10` (1.250 MHz) | `official` |
//! | `/IPL2–/IPL0` | `/IPL0` tied HIGH (inactive); only even levels exist: `0` (none), `2` (External/TH), `4` (VDP H-Int), `6` (VDP V-Int). Level 7 (NMI) cannot be triggered on MD main bus. | All three `/IPL2–/IPL0` driven by Gate Array (315-5548): levels `1` (GFX ASIC), `2` (MD INT2), `3` (Timer), `4` (CDD), `5` (CDC), `6` (Subcode). Level 7 unused. | `hw-measured` (MD), `official` (MCD) |
//! | `/VPA` & Interrupt Acknowledge | Arbiter asserts `/VPA` automatically when `/AS = 0` and `FC1 = FC0 = 1` (IACK). All MD interrupts are **autovectored** (vectors 26, 28, 30) and execute a synchronous M6800 E-clock cycle. | Gate Array asserts `/VPA` on IACK; all Sub-CPU interrupts are **autovectored** (vectors 25–30). | `hw-measured` (MD), `consensus` (MCD) |
//! | `/BERR` | Tied HIGH (inactive) on MD main bus. Accessing unmapped/unacknowledged addresses (e.g. VDP/TMSS lockups) never raises Bus Error; CPU stalls indefinitely waiting for `/DTACK`. | Tied HIGH (no bus-error generator on standard MCD bus). | `hw-measured` (MD), `consensus` (MCD) |
//! | `FC2–FC0` | Arbiter decodes only `FC1` and `FC0` (for IACK detection); user vs supervisor address spaces are not memory-protected externally. | Internal CPU distinction (SSP/USP, SSW); external spaces not separated by `FC2`. | `hw-measured` |
//! | `TAS` RMW write-back | **Write-back dropped** on MD1 VA0–VA6, MD2, Genesis 3 VA1, `TeraDrive` (arbiter/VDP fails to latch write strobe while `/AS` stays continuously low). **Works** on Genesis 3 VA2 (see `U-0012` and §7.1). | **Works normally** (standard indivisible RMW completes read and write-back). | `hw-measured` (MD1/MD2/G3), `consensus` (MCD) |
//! | `/BR`, `/BG`, `/BGACK` | Used by VDP DMA (68K→VRAM/CRAM/VSRAM) and Z80 banked access to 68K bus (see `U-0005`). | Used by Gate Array for PRG-RAM / Word RAM arbitration and DMA (see `U-0021`, `U-0023`). | `hw-measured` |
//! | `/RESET` (CPU instruction output) | Wired-AND with board `/RESET` line; does not trigger `/HALT`, so CPU itself is not reset. See §7.2 for peripheral effect divergence across board revisions. | Connected to Gate Array peripheral reset logic (`PRES` / CDD / PCM / CDC reset). | `consensus` / see §7.2 |
//!
//! ## 6.2 Exceptions: Vectors, Priorities, Stacking Order & Timing
//!
//! ### 6.2.1 Exception Vector Table
//!
//! | Vector # | Address | Assignment | Group | Stacked `PC` |
//! |---|---|---|---|---|
//! | 0 | `$000000` | Reset: Initial SSP | 0 | *(not stacked)* |
//! | 1 | `$000004` | Reset: Initial PC | 0 | *(not stacked)* |
//! | 2 | `$000008` | Bus Error | 0 | Internal `PC` at fault (per access, see §6.2.4) |
//! | 3 | `$00000C` | Address Error | 0 | Internal `PC` at fault (see §6.2.4) |
//! | 4 | `$000010` | Illegal Instruction (incl. `$4AFC`) | 1 | Address of illegal instruction (`P`) |
//! | 5 | `$000014` | Zero Divide (`DIVU`/`DIVS`) | 2 | Address of next instruction (`P + instr_len`) |
//! | 6 | `$000018` | `CHK` Instruction | 2 | Address of next instruction (`P + instr_len`) |
//! | 7 | `$00001C` | `TRAPV` Instruction | 2 | Address of next instruction (`P + 2`) |
//! | 8 | `$000020` | Privilege Violation | 1 | Address of privileged instruction (`P`) |
//! | 9 | `$000024` | Trace | 1 | Address of next instruction to be executed |
//! | 10 | `$000028` | Line 1010 Emulator (`$Axxx`) | 1 | Address of Line-A opcode (`P`) |
//! | 11 | `$00002C` | Line 1111 Emulator (`$Fxxx`) | 1 | Address of Line-F opcode (`P`) |
//! | 12–14 | `$000030–$000038` | *(Unassigned, Reserved)* | — | — |
//! | 15 | `$00003C` | Uninitialized Interrupt Vector | 1 | Address of next instruction |
//! | 16–23 | `$000040–$00005C` | *(Unassigned, Reserved)* | — | — |
//! | 24 | `$000060` | Spurious Interrupt (`/BERR` during IACK) | 1 | Address of next instruction |
//! | 25–31 | `$000064–$00007C` | Level 1–7 Autovectored Interrupts (`/VPA`) | 1 | Address of next instruction (MD: 26=EXT, 28=H-Int, 30=V-Int; MCD: 25–30) |
//! | 32–47 | `$000080–$0000BC` | `TRAP #0`–`TRAP #15` | 2 | Address of next instruction (`P + 2`) |
//! | 48–63 | `$0000C0–$0000FC` | *(Unassigned, Reserved)* | — | — |
//! | 64–255 | `$000100–$0003FC` | User Interrupt Vectors (vectored IACK) | 1 | Address of next instruction |
//!
//! # Overview
//!
//! The core is a bus-cycle-exact micro-op engine. Spec sections live in the
//! modules that implement them: registers, reset state and byte lanes in
//! `state.rs` (sections 1.2 and 2); bus-cycle timing, the two-word prefetch
//! queue, exception stacking, interrupt sampling and the Mega Drive / Mega CD
//! platform quirks in `engine.rs` (sections 3, 6.2, 6.3 and 7); addressing
//! modes, the complete opcode and flag map, and the per-instruction bus-cycle
//! sequences in `execute/mod.rs` (sections 4, 5 and 6.1); shared flag
//! equations plus divide, multiply and BCD edge cases in `alu.rs`
//! (sections 5.2.1 and 5.3.1-5.3.3); shift, bit-operation and CLR behaviour
//! in `execute/data.rs` (sections 5.3.5-5.3.7); CHK, MOVEM, LINK/UNLK, STOP
//! and TRAPV in `execute/control.rs` (sections 5.3.4 and 5.3.8-5.3.10); and
//! the Group 0 fault-time state table in `group0.rs` (section 6.2.4). The
//! independent timing reference data file `docs/specs/md/m68000.extract.json`
//! and the fault-path data file `docs/specs/md/m68000-fault-paths.tsv` stay
//! in place: tooling reads them.
//!
//! # Profiles
//!
//! The engine is `Cpu<P>`, generic over a sealed, zero-sized [`Profile`]
//! (`profile.rs`). A profile supplies the generated tables, the actions, the
//! address width, the frame sizes, the phase clocks and the fault capture.
//! [`M68000`] is `Cpu<Mc68000>`, and everything in this header describes it.
//!
//! | Profile | Processor | Status |
//! |---|---|---|
//! | [`Mc68000`] | MC68000, MC68HC000 | complete |
//! | [`Scc68070`] | Philips SCC68070, processor half | in progress; its module header lists the differences that are in |
//!
//! `Cpu<Scc68070>` (`scc68070/`) has generated tables, lock sections and a
//! saved chunk (`SC70`) of its own, and shares the engine and the bodies of most
//! actions. Its design is in `docs/research/cdi/m68000-68070-profile.md`.
//!
//! # Register / port map
//!
//! The architectural register model (D0-D7, A0-A6, USP/SSP, PC, SR) and the
//! SR bit layout are in `state.rs` (sections 2.1-2.3). Addressing-mode
//! encoding and categories are in `execute/mod.rs` (section 4). The exception
//! vector table is below (section 6.2.1).
//!
//! # Behaviour and quirks
//!
//! 1. **Two-word prefetch and self-modifying code.** At instruction start
//!    `IRD` holds the opcode at `P`, `IRC` already holds the word at
//!    `P + 2`, and `AU = P + 4`. Writes to `P + 2` are invisible to the
//!    queued word; writes to `P + 4` depend on exact bus order. Status
//!    writes refill at `P+length` and `P+length+2` and execute the first
//!    refilled word (`consensus` on addresses, `single-source` on the queue
//!    choice, section 3.2 in `engine.rs`) \[5].
//! 2. **Bus termination.** A missed `/DTACK`/`/VPA`/`/BERR` sample at the end
//!    of S4 costs exactly one CPU clock in S4, not a two-clock pair
//!    (`official` \[1] S5.1.1; `consensus` \[3]). On the Mega Drive
//!    `/BERR` is tied high, so an unacknowledged access stalls forever
//!    (section 7.4 in `engine.rs`).
//! 3. **Autovector `/VPA` length.** 9-18 clocks (FX68K/BlastEm) against
//!    10-19 (UM Appendix B) is open; ares' fixed 14 is not adopted. See
//!    divergence 1 below and [U-0085].
//! 4. **Exception frame order.** Frames are not strictly descending:
//!    PC low first, then SR, then PC high; Group 0 continues IRD, address
//!    low, SSW, address high, and `SSW[15:5]` copies `IRD[15:5]`
//!    (`consensus` \[4]\[5]\[6]).
//! 5. **Group 0 clock boundary.** The corpus boundary is 54 clocks after the
//!    logged fault cycle (8 idle clocks before the first stack write);
//!    UM Table 8-14 prints 50(4/7) on a different boundary. Silicon is
//!    `unknown` ([U-0092]).
//! 6. **Group priorities and trace.** Group 0 clears a pending trace;
//!    Group 1 order is Trace > Interrupt > Illegal/Line-A/Line-F/Privilege;
//!    a Group 2 exception keeps `Tpend`, so Trace fires before the Group 2
//!    handler's first instruction (section 6.2.2 in `engine.rs`).
//! 7. **Interrupt sampling.** `/IPL` must match for two consecutive clocks
//!    to be stable; level 7 re-arms through the comparator when the mask
//!    drops below 7. Group 1 samples on the `IRC -> IR` prefetch (class C:
//!    before trailing idles for multiply, shifts and `ADDQ`); the exact
//!    clock within the marked operation is `unknown` ([U-0091],
//!    section 6.3 in `engine.rs`).
//! 8. **TAS write-back.** `TAS <mem>` is a 10(1/1) + `EA_read` indivisible RMW
//!    with `/AS` held low; write-back is dropped on MD1/MD2/G3-VA1 and works
//!    on G3-VA2 and the Mega CD sub-CPU (`hw-measured`), exposed as the
//!    composition's RMW write-back flag (section 7.1 in `engine.rs`).
//! 9. **`RESET` instruction.** 132 clocks total with a 124-clock `/RESET`
//!    pulse inside them, one program read at `P+4`, registers and SR
//!    preserved, PC advanced one word (`official` + `consensus`); the MD
//!    peripheral effect is board-dependent ([U-0086]).
//! 10. **`STOP`.** No prefetch on entry; a pending trace is taken
//!     immediately after the SR update; `STOP #$2700` halts the MD main CPU
//!     until hardware reset because level 7 cannot occur there (sections
//!     5.3.9 in `control.rs`, 7.3 in `engine.rs`).
//! 11. **`MOVEM` trailing read.** The specified order is one extra word read
//!     past the last transferred word; precise-default Moira instead
//!     double-reads the first address. Hardware is `unknown` ([U-0090],
//!     section 5.3.8 in `control.rs`).
//! 12. **Divide.** Overflow deterministically sets V=1, N=1, Z=0, C=0 and
//!     leaves `Dn` unchanged; divide-by-zero updates flags before stacking
//!     SR (section 5.3.1 in `alu.rs`, claims 5-6 and 10 below).
//! 13. **BCD.** `ABCD`/`SBCD` equations cover 262,144 tuples each; `NBCD`
//!     has destination 0, so 1,024 tuples (section 5.3.3 in `alu.rs`).
//! 14. **`TRAPV` taken path.** Dummy supervisor-program read at `P+4`,
//!     stacked PC `P+2`, stacked SR from before `S` was set
//!     (section 5.3.10 in `control.rs`).
//! 15. **Fault-time state.** Address-error PC/SR/register state is given per
//!     instruction form and access ordinal by the fault-path table in
//!     `group0.rs` (section 6.2.4); five FX-vs-SST divergences are recorded
//!     there and FX is preferred where they differ.
//! 16. **UM errata.** Ninth-edition table numbers and corrected figures
//!     (ANDI.L 16 clocks, ADDQ.W to An 8, DIVU/DIVS maxima 136/156, TAS
//!     `10(1/1)+EA_read`, RTR 20(5/0), MOVE to CCR 12(2/0)) are listed in
//!     divergence 7 below.
//!
//!
//! ## 8. Claims, Citations, and Confidence
//!
//! | # | Claim | Citation | Confidence |
//! |---|---|---|---|
//! | 1 | MD main 68K runs at `MCLK / 7` (7.670454 MHz NTSC, 7.600489 MHz PAL); MCD Sub-68K runs at `50 MHz / 4` = 12.5 MHz. | Sega Mega Drive & Mega CD Hardware Manuals; `ref: ares@f14ca4059:ares/md/cpu/cpu.cpp:176`; `ref: blastem@930f80483cee:segacd.c:18` | `official` |
//! | 2 | MD main 68K has `/IPL0` tied HIGH (only levels 2/4/6 exist, no NMI) and `/BERR` tied HIGH (no Bus Error). | `ref: Nuked-MD@594ca2a:md.c:144-148` | `hw-measured` |
//! | 3 | MD bus arbiter asserts `/VPA` automatically on all IACK cycles (`FC1 = FC0 = 1, /AS = 0`), forcing autovectored interrupts synchronized to the 10-clock `E` clock. | `ref: Nuked-MD@594ca2a:arbiter.c:247-251,md.c:139,169-170`; `ref: fx68k@0602ee4:fx68k.sv:468-504` | `hw-measured` |
//! | 4 | Synchronous `/VPA` IACK bus cycle takes 9–18 CPU clocks (FX68K / `BlastEm` measurement) vs 10–19 clocks (MC68000UM Appendix B). | `ref: fx68k@0602ee4:fx68k.sv:468-504,2314-2341`; `ref: blastem@930f80483cee:genesis.c:994-1001`; `MC68000UM Appendix B` | `hw-measured` (9–18) / `official` (10–19) |
//! | 5 | `DIVU` and `DIVS` overflow deterministically sets `V = 1, N = 1, Z = 0, C = 0` (`X` unchanged) and leaves destination register unchanged. | `ref: fx68k@0602ee4:fx68kAlu.sv:315-320`; `ref: mame@460cd42:m68000-sip.cpp`; `ref: Moira@67e7a46:MoiraALU_cpp.h:1161-1212`; `ref: ares@f14ca4059:instructions.cpp:457-460,526-529` | `consensus` |
//! | 6 | `DIVU` divide-by-zero sets `N = bit31(dividend)`, `Z = (dividend[31:16] == 0)`, `V = 0, C = 0` before stacking `SR`; `DIVS` divide-by-zero sets `N = 0, Z = 1, V = 0, C = 0` before stacking `SR`. | `ref: mame@460cd42:m68000-sip.cpp` `divu_w_ds_dd_ip`, `divs_w_ds_dd_ip`; `ref: Moira@67e7a46:MoiraALU_cpp.h:1282-1330,MoiraExec_cpp.h:4458-4470` | `consensus` |
//! | 7 | `ABCD` and `SBCD` follow §5.3.3 on 262,144 `(dst, src, X, Z)` tuples. `NBCD` is the same subtraction with destination 0, so 1,024 `(operand, X, Z)` tuples. | Precise `ref: Moira@67e7a46:MoiraALU_cpp.h:310-393`; `ref: fx68k@0602ee4:fx68kAlu.sv:298,457-488`; `ref: ares@f14ca4059:instructions.cpp:903-936,1154-1187`. `flamewing/68k-bcd-verifier` reports an MD1 and Genesis 3 VA2 sweep; that capture was not re-run here. | `consensus` (equations). Hardware sweep is a citation, not a measurement of this revision. |
//! | 8 | `CHK` computes `bound - Dn` (trapping on `N \|\| V` in `38+EA` clocks), then `Dn & 0xFFFF` (setting `N = (i16)Dn < 0`, `Z = (Dn.W == 0)`, `V = 0, C = 0`), then traps on `N` in `40+EA` clocks (or `10+EA` no-trap). | `ref: mame@460cd42:m68000-sip.cpp` `chk_w_ds_dd_ip`; `ref: fx68k@0602ee4:fx68k.sv:2058`; `ref: ares@f14ca4059:instructions.cpp:340-362`; `ref: Moira@67e7a46:MoiraExec_cpp.h:1748-1785` | `consensus` |
//! | 9 | Register `BCHG`/`BSET` take 6 clocks (`bit<16`) or 8 (`bit>=16`); register `BCLR` takes 8 or 10. `BTST Dn,Dn` is 6. `BTST #imm,Dn` is 10. `BTST Dn,#imm` is **10(2/0)**, not 8. `$083C` is illegal. | `ref: SingleStepTests/m68000@64b2531:v1/BTST.json.bin` (58/58 dynamic-immediate cases, including `$053C` case 371); precise `ref: Moira@67e7a46`; UM Table 8-8 maxima. Moira's approximate table still says 8 for `BTST Dn,#imm`. | `consensus` |
//! | 10 | `MULU` is `38 + 2*popcount(src) + EA_read`. `MULS` uses the same formula on `((src<<1)^src)` and the register endpoints are 38 / 40 / 70 / 68 for `$0000` / `$FFFF` / `$5555` / `$AAAA`. `DIVU` is 10 on early overflow, otherwise 76..136. `DIVS` is 16 or 18 on early overflow, otherwise 120..156. UM Table 8-4 prints 140 and 158. | Precise `ref: Moira@67e7a46` (`DIVU` 0/1 = 136, `DIVS` −1/+2 = 156, `DIVS` 65534/+1 = 120); `ref: SingleStepTests/m68000@64b2531` register-direct divide, 0 formula mismatches; `MC68000UM` Table 8-4 | `consensus` |
//! | 11 | Exception stacking order is `PC_lo` (`SP-2`), \[IACK if interrupt], `SR` (`SP-6`), `PC_hi` (`SP-4`); Group 0 continues `IRD` (`SP-8`), `Addr_lo` (`SP-10`), `SSW` (`SP-14`), `Addr_hi` (`SP-12`); Group 0 `SSW[15:5]` copies `IRD[15:5]`. | `ref: fx68k@0602ee4:fx68k.sv:629-630`; `ref: mame@460cd42:m68000-sip.cpp` `state_bus_error_ip`, `state_interrupt_ip`, `state_trace_ip`; `ref: Moira@67e7a46:MoiraExceptions_cpp.h:9-63` | `consensus` |
//! | 12 | Group 1/2 handler prefetches have 2 idle clocks between them (34-clock frame, 44-clock vectored interrupt). Address error, on the corpus boundary, is **54 clocks after the logged `re`/`we`**, with 8 idle clocks before the first stack write. UM Table 8-14 prints `50(4/7)`. | `ref: SingleStepTests/m68000@64b2531`, 55,606/55,606 address errors; precise `ref: Moira@67e7a46` odd `MOVE.W (A0),D0` = 58 from execution start; `MC68000UM` Table 8-14 | `consensus` for the 54-clock oracle. The silicon boundary is `unknown`. |
//! | 13 | Specified `MOVEM` mem→reg order is one extra word read at `ea + count*size` (at `ea` when the mask is empty). `.W` loads are sign-extended for both `Dn` and `An`. Self-referencing `An` stores the initial `An` on `-(An)` and overwrites a loaded `An` with the post-incremented address on `(An)+`. Precise-default Moira double-reads the first address of a nonempty long mask instead. | `MC68000PRM` p. 4-128; `ref: mame@460cd42:m68000-sip.cpp`; `ref: ares@1875ec6:instructions.cpp:770-792`; `ref: Moira@67e7a46:MoiraExec_cpp.h:3586-3702` | `consensus` for the specified order against MAME and ares. Hardware choice is `unknown`. |
//! | 14 | `MOVE.L <ea>, -(An)`, `MOVEM.L list, -(An)`, and `.L` RMW memory ops write **LSW first, MSW second**; `PEA`, `BSR`, `JSR`, `LINK` push **MSW first, LSW second**. | `ref: mame@460cd42:m68000-sip.cpp` `move_l_ds_paid_ip`, `pea_ais_ip`, `bsr_rel16_ip`, `jsr_ais_ip`, `link_as_imm16_ip`; YACHT lines 182, 426, 684 | `consensus` |
//! | 15 | `TAS <mem>` is `10(1/1) + EA_read` (`14(2/1)` for `(An)`, `16(2/1)` for `-(An)`), with `/AS` held low across the RMW. Write-back is dropped on MD1/MD2/G3-VA1 and works on G3-VA2 and the MCD sub-CPU. | `MC68000UM` §5.1.3 and Table 8-6; precise `ref: Moira@67e7a46` `(An)` = 14; `ref: Nuked-MD@594ca2a:vdp.c:206-210,1692-1702`; `ref: blastem@930f80483cee:systems.cfg:6-83` | `hw-measured` for the MD write-back split. The 14-vs-18 clock point is `consensus` (precise Moira, not its approximate table). |
//! | 16 | `/IPL` must match for two consecutive clocks before it is stable. Group 1 is sampled on the `IRC → IR` prefetch, which for multiply, shift, and `ADDQ` is **before** the trailing idles. A held level 7 does not re-enter while the mask stays 7, and it becomes pending again when the mask drops below 7. | `ref: fx68k@0602ee4:fx68k.sv:413-453,2105-2133`; `ref: Moira@67e7a46` `checkForIrq` and the precise multiply / shift / `ADDQ` order | `consensus` of those two cores. Not `hw-measured`. The full per-opcode sample map is `unknown`. |
//! | 17 | Taken `TRAPV` reads program space at **`P+4`** with supervisor function code, even from user mode, and stacks PC `P+2` plus the original `SR`. | Precise `ref: Moira@67e7a46`; quarantined `TRAPV.json.bin` shows the same addresses and is not a pass/fail oracle | `consensus` |
//! | 18 | `LINK A7, #d16` pushes original `A7` (before `-4`) on MC68000; `UNLK A7` overwrites `A7` with popped value without adding `+4`. | `ref: mame@460cd42:m68000-sip.cpp` `link_as_imm16_ip`; `ref: Moira@67e7a46:MoiraExec_cpp.h:2825-2837,5657` | `consensus` |
//! | 19 | `STOP` does not prefetch. `RESET` preserves `D0–D7`, `A0–A7`, and `SR`, advances one opcode word, reads `P+4`, and is 132 clocks. The documented pin pulse is 124 clocks. | `MC68000UM` §5.5; `ref: SingleStepTests/m68000@64b2531:v1/RESET.json.bin`; precise `ref: Moira@67e7a46` | `official` + `consensus` |
//! | 20 | `MOVE from SR` is unprivileged on MC68000; `BTST Dn, #imm` is legal; brief extension word bits `10:8` are ignored; `CLR` reads `<ea>` before writing `0`. | `MC68000PRM`; `ref: fx68k@0602ee4:fx68k.sv:1858-1883`; `ref: mame@460cd42:m68000.lst:34`, `m68000-sip.cpp` `clr_w_ais_ip` | `official` + `consensus` |
//!
//! ## 9. Divergences Between References
//!
//! **`SingleStepTests` transaction cross-check (X1b).** In the pinned TAS file,
//! 392 register cases match and all 2,108 memory cases represent the 10-clock
//! lock as a 4-clock read, a 2-clock idle and a 4-clock write. Both transfers
//! use the same FC, address and byte lane. The instruction totals agree.
//! Keep the locked event in the extract (§3.1) and the existing corpus
//! exception. All 2,500 TRAPV traces fit the path selected by entry SR.V,
//! including FC on the taken-path dummy read. This timing check leaves the
//! upstream state caveat in §11.1 open. Confidence in these observations is
//! `single-source` (SingleStepTests/m68000@64b2531, MAME lineage).
//!
//! 1. **Autovectored `/VPA` IACK cycle length (9–18 vs 10–19 vs fixed 14 clocks)**:
//!    - **FX68K** (`ref: fx68k@0602ee4:fx68k.sv:468-504,2314-2341`) and **`BlastEm`** (`ref: blastem@930f80483cee:genesis.c:994-1001`, citing real Genesis measurements) produce **9–18 CPU clocks** for the `/VPA` IACK bus cycle (49–58 total interrupt latency).
//!    - **Motorola MC68000UM** Appendix B (Figures B-4/B-5) states **10–19 CPU clocks** (50–59 total).
//!    - **ares** (`ref: ares@f14ca4059:ares/component/processor/m68000/m68000.cpp:63-66`) approximates IACK as a **fixed 14 clocks** (ignoring E-clock phase entirely).
//!    - **Spec choice**: Model the actual modulo-10 E-clock counter (`eCntr` 0..9) per FX68K silicon RTL (`9–18` clocks); verify exact phase alignment against a real-MD self-measuring test ROM (see §10 and New Unknowns).
//!
//! 2. **`/AS` assertion during Address Error bus cycles**:
//!    - **SingleStepTests/m68000 README** (`ref: SingleStepTests/m68000@64b2531:README.md:8`) states: *"On real m68k, they still happen, AS just isn't asserted, so the results aren't committed."*
//!    - **FX68K** (`ref: fx68k@0602ee4:fx68k.sv:2393-2410`) asserts `rAS <= 0` on `S0` and suppresses only `/UDS` and `/LDS` (`!busAddrErr`).
//!    - **MC68000UM** §6.3.10 describes the bus cycle as aborted without specifying whether `/AS` pulses while `/UDS`/`/LDS` stay inactive.
//!    - **Impact**: On Mega Drive, memory/VDP writes require `/UDS` or `/LDS`, so suppressing `/UDS`/`/LDS` (and not committing any bus write) is functionally identical for software; the exact `/AS` pin waveform during Address Error only matters to external logic-analyzer checks (noted under New Unknowns).
//!
//! 3. **`DIVU`/`DIVS` divide-by-zero CCR flags**:
//!    - **MAME microcode** (`ref: mame@460cd42:m68000-sip.cpp`) and **Moira** (`ref: Moira@67e7a46:MoiraExec_cpp.h:4458-4470`) modify `N, Z, V, C` BEFORE stacking `SR` (§5.3.1).
//!    - **ares** (`ref: ares@f14ca4059:instructions.cpp:441-445,519-523`) leaves CCR unmodified on divide-by-zero.
//!    - **Spec choice**: Follow MAME microcode / Moira (direct consequence of Motorola microcode `dvum2`/`dvs03`).
//!
//! 4. **`STOP` instruction prefetch**:
//!    - **FX68K**, **MAME** (`stop_i16u_ip`), **Moira** (`execStop`), and **YACHT** (line 861) do **not** prefetch after updating `SR` in `STOP`.
//!    - **ares** (`ref: ares@f14ca4059:instructions.cpp:1205`) erroneously executes `prefetch()` inside `STOP`.
//!    - **Spec choice**: No prefetch on `STOP` (microcode consensus).
//!
//! 5. **`MOVEM.L` memory-to-register read-ahead vs trailing read**:
//!    - **MAME**, the SST corpus, and **ares** (`instructions.cpp:770-792`) put the extra word at the **end** (`ea + count * size`, or at `ea` when the mask is empty).
//!    - **Precise-default Moira** (`ref: Moira@67e7a46:MoiraExec_cpp.h:3586-3612`) reads the first address twice on a nonempty long mask. A MAME-compatible switch in that core moves the extra read to the end.
//!    - **Spec choice**: the trailing read. Hardware is unmeasured (New unknowns).
//!
//! 6. **`LINK A7, #d16` pushed value**:
//!    - **MAME microcode** (`link_as_imm16_ip`) and **Moira** (`execLink`) push the **original** `A7` (before `-4`).
//!    - **`BlastEm`** (`ref: blastem@930f80483cee:m68k.cpu:2675-2678`) decrements `a7 -= 4` before writing `aregs.R`, pushing the decremented value (68040 behaviour, wrong for 68000).
//!    - **Spec choice**: Push original `A7` (microcode consensus).
//!
//! 7. **Motorola MC68000UM ninth-edition table errata.** Body headings of the Rev. 9.1 text, not the contents list, are the table numbers. Several earlier citations in this spec used the wrong number.
//!
//!    | What | Printed (9th ed.) | Specified |
//!    |---|---|---|
//!    | `ANDI.L #, Dn` | Table **8-5**: `14(3/0)` | `16(3/0)`. `ADDI.L` / `SUBI.L` / `ORI.L` / `EORI.L` already print 16. |
//!    | `ADDQ.W #, An` | Table **8-5**: `4(1/0)*` | `8(1/0)`. **`SUBQ.W #, An` already prints `8(1/0)*` and is not an erratum.** |
//!    | `DIVU` / `DIVS` maxima | Table **8-4** (not 8-5): `140` and `158` | `136` and `156` (§5.3.1). |
//!    | `TAS` memory | Table **8-6** (not 8-7): `14(2/1)+` | `10(1/1) + EA_read`. Adding Table 8-1 on top of the printed `14(2/1)` double-counts the data read. Precise Moira `(An)` is 14; its approximate table says 18. Shifts are Table 8-7. |
//!    | Bit manipulation register forms | Table **8-8** (not 8-9): the starred figures are maxima | 2 clocks less when the bit is below 16 (§5.3.6). Table 8-9 is branches. |
//!    | Indexed `JMP` | Table **8-10**: `14(3/0)` | `14(2/0)`. The two reads are the target, not an extension plus one target word. |
//!    | `MOVE` to CCR | Table **8-12**: `12(1/0)` and `12(1/0)+` | `12(2/0) + EA_read`. |
//!    | `MOVE` to SR | Table **8-12**: **already** `12(2/0)` and `12(2/0)+` | Same as printed. The manual did not forget SR's second read. |
//!    | `RTR` | Table **8-12**: `20(2/0)` | `20(5/0)`. `RTE` already prints `20(5/0)`. |
//!    | Address / bus error | Table **8-14**: `50(4/7)` | Corpus boundary is 54 clocks after the logged fault cycle (§6.2.3). Different boundaries, not the same number. |
//!
//! 8. **Mega Drive `RESET` instruction peripheral effect across Model 1 vs Model 2**:
//!    - **Nuked-MD (FC1004 / Model 2)** (`ref: Nuked-MD@594ca2a:md.c:104-108`, `fc1004.c:87-89`): 68000 `o_reset` does not reset FC1004 internals (VDP/FM/PSG/I/O/Arbiter/TMSS).
//!    - **Model 1 discrete boards**: `/VRES` routes to cartridge/expansion; whether `RESET` resets discrete YM2612/I/O/Z80 on MD1 VA0–VA6 is not verified across revisions (see New Unknowns).
//!
//! 9. **Address-error clock boundary**:
//!    - SST / MAME / precise Moira: 54 clocks after the logged `re`/`we`, 8 idle clocks before the first stack write.
//!    - UM Table 8-14: `50(4/7)`, boundary not defined.
//!    - **Spec choice**: an implementation that is checked against `SingleStepTests` must produce 54. The silicon number is unknown.
//!
//! 10. **Status-register refill data**:
//!    - Bus address and function code agree: reads at `P+length` and `P+length+2`.
//!    - MAME keeps the first of those words in `IRC` and `IR`. Moira's read helper discards it.
//!    - **Spec choice**: execute the replacement fetched at P+length. The eight FX probes in §3.2 discriminate between the two queue outcomes.
//!
//! ## 11. Test Plan
//!
//! ### 11.1 Primary Core Oracle: `SingleStepTests/m68000` (MIT)
//!
//! - **Repository**: `https://github.com/SingleStepTests/m68000` (`@64b2531`, 127 `.json.bin` files under `v1/`, ~2,500 vectors per file = ~317,500 single-instruction vectors; expand with `decode.py`).
//! - **Provenance & Confidence**: Generated from MAME's microcoded MC68000 core (`consensus` — **not** silicon-captured; any MAME microcode bug is inherited).
//! - **Files covered (127 files)**:
//!   - Data movement: `MOVE.b/w/l`, `MOVEA.w/l`, `MOVE.q`, `MOVEM.w/l`, `MOVEP.w/l`, `MOVEfromSR`, `MOVEtoCCR`, `MOVEtoSR`, `MOVEfromUSP`, `MOVEtoUSP`, `LEA`, `PEA`, `LINK`, `UNLINK`, `EXG`, `SWAP`.
//!   - Integer arithmetic: `ADD.b/w/l`, `ADDA.w/l`, `ADDX.b/w/l`, `SUB.b/w/l`, `SUBA.w/l`, `SUBX.b/w/l`, `CMP.b/w/l`, `CMPA.w/l`, `NEG.b/w/l`, `NEGX.b/w/l`, `CLR.b/w/l`, `EXT.w/l`, `MULU`, `MULS`, `DIVU`, `DIVS`, `CHK`.
//!   - BCD: `ABCD`, `SBCD`, `NBCD`.
//!   - Logic & SR/CCR immediate: `AND.b/w/l`, `OR.b/w/l`, `EOR.b/w/l`, `NOT.b/w/l`, `TST.b/w/l`, `ANDItoCCR`, `ANDItoSR`, `ORItoCCR`, `ORItoSR`, `EORItoCCR`, `EORItoSR`.
//!   - Bit manipulation: `BTST`, `BCHG`, `BCLR`, `BSET`.
//!   - Shifts/rotates: `ASL.b/w/l`, `ASR.b/w/l`, `LSL.b/w/l`, `LSR.b/w/l`, `ROL.b/w/l`, `ROR.b/w/l`, `ROXL.b/w/l`, `ROXR.b/w/l`.
//!   - Control flow & exceptions: `Bcc`, `BSR`, `DBcc`, `Scc`, `JMP`, `JSR`, `RTS`, `RTR`, `RTE`, `NOP`, `RESET`, `STOP`, `TRAP`, `TRAPV`, `TAS`, `ILLEGAL_LINEA`, `ILLEGAL_LINEF`.
//! - **Mandatory Harness Rules & Caveats** (from `SingleStepTests/m68000@64b2531:README.md`):
//!   1. **Quarantine `TAS.json.bin` and `TRAPV.json.bin`** until upstream resolves them (do NOT deform the core to match broken vectors):
//!      - `TAS`: MAME does not model the 10-clock indivisible RMW bus lock.
//!      - `TRAPV`: upstream flags an unresolved `S`-bit discrepancy (caused by the Supervisor-space dummy read in `trpv3`, §5.3.10).
//!   2. **`pc` convention**: `initial.pc` and `final.pc` correspond to MAME's `m_au` ("next prefetch address" = opcode address `+ 4`), NOT opcode address `P`. Harness must initialize `IRD = prefetch[0]`, `IRC = prefetch[1]`, `PC/AU = initial.pc`.
//!   3. **16-bit bus words & byte lanes**: Memory entries are 16-bit words; byte reads return the full 16-bit data bus word (e.g., upper-byte read of `$AB` appears as `$AB00` with `UDS=1, LDS=0`).
//!   4. **Address Error transaction types**: Transactions include `re` (read address error) and `we` (write address error) alongside `r`, `w`, `n` (idle), `t` (TAS), with explicit `UDS`/`LDS` and `FC`. Verify every transaction's type, address, `FC`, `UDS`/`LDS` and total `length` in clocks. Compare values on ordinary transactions and `we`. Only the value field of `re` is exempt (§6.2.4). After the logged `re`/`we`, the remaining length is **54 clocks**, with 8 idle clocks before the first stack write (§6.2.3). Do not expect the UM's `50(4/7)` on this corpus.
//!
//! ### 11.2 Hardware-Verified 68000 Test ROMs
//!
//! | Test Suite | Coverage | Confidence | Gate |
//! |---|---|---|---|
//! | **flamewing 68k BCD Verifier** (`https://github.com/flamewing/68k-bcd-verifier`) | Reported sweep of `ABCD`/`SBCD` (262,144 tuples each) and `NBCD` (1,024 tuples: operand, X, Z) on a Model 1 and a Genesis 3 VA2. This revision did not re-run it and does not have the board log. | citation of that project | The headless MD run passed all 525,312 tuples. The ROM expectations are `single-source` pending a published board log. |
//! | **r57shell 68K Opcode Size Test** (`SpritesMind` `t=2227`) | Instruction lengths and prefetch advancement across opcode space. | `single-source` | Regression test (verify provenance). |
//!
//! ### 11.3 What `SingleStepTests/m68000` Does NOT Cover (Required Custom Unit Tests & Self-Measuring Test ROMs)
//!
//! `SingleStepTests/m68000` tests **single isolated instructions** with zero wait states and no external pins. The following behaviours are **NOT covered** and MUST have dedicated Rust unit tests (against this spec) and/or Mega Drive / Mega CD self-measuring hardware test ROMs:
//!
//! 1. **External Interrupts & IACK / Autovector E-Clock Timing**:
//!    - 2-clock `/IPL` synchronizer. Levels 1–6 follow `level > mask`. Level 7: a rising edge sets pending even at mask 7; a held 7 does not re-enter while the mask stays 7; the same held 7 sets pending again when the mask drops below 7 (§6.3).
//!    - `[IPL]` placement from §6.3: Class A (write, then the sampling prefetch), Class B (sample at the start of the final write), Class C (sample on the prefetch, then the idle run). Multiply and shift must not sample on the last idle.
//!    - Exact IACK stacking sequence (`PC_lo` → IACK → `SR` → `PC_hi`) and VDP `/INTAK` clear timing.
//!    - E-clock modulo-10 phase synchronization for `/VPA` autovectors (9–18 vs 10–19 clocks — **needs real-MD self-measuring ROM** using HV counter / loop phase sweep).
//!    - Spurious interrupt (`/BERR` during IACK → vector 24) and vectored IACK (`/DTACK` → `D7–D0` vector).
//! 2. **`STOP` Wake-Up & Trace Interactions**:
//!    - `STOP` waking on unmasked interrupt (direct entry to ISR, returning to `P + 4` on `RTE`), staying stopped on masked interrupt, permanent halt on `STOP #$2700` on MD, and immediate Trace when `T = 1` prior to `STOP`.
//! 3. **Multi-Instruction Prefetch & Self-Modifying Code**:
//!    - Writing to `P + 2` (invisible to the word already in `IRC`). Writing to `P + 4` before vs after the final prefetch (`MOVE.W D0, (A0)` vs `MOVE.W D0, -(An)`). Status writes refill at `P+length` and `P+length+2`. Expect the replacement at P+length to execute (§3.2, §9 item 10).
//! 4. **Exception Priority & Multi-Exception Chains**:
//!    - `Trace + Interrupt` (Trace stacks first, Interrupt preempts before Trace handler's first instruction).
//!    - `Trace + Group 2` (`TRAP`/`CHK`/`DIV0`/`TRAPV` stacks first, Trace preempts before Group 2 handler's first instruction).
//!    - `Trace + Illegal / Privilege` (Trace wins if `Tpend` from prior instruction; Illegal/Privilege suppresses Trace of itself).
//!    - `Trace` enabled vs disabled by `MOVE to SR` / `RTE`.
//!    - **Double Bus Fault → `HALTED`** (odd `SSP` during Group 0/1/2 exception, odd Reset PC, Bus Error during Bus Error/Address Error) and recovery solely via external `/RESET`.
//! 5. **Bus Errors (`/BERR`) & External Wait States (`/DTACK`)**:
//!    - Mid-instruction `/BERR` abort, Group 0 7-word stack frame with `IRD[15:5]` in `SSW[15:5]`, and MD `/BERR = 1` infinite stall on unacknowledged addresses.
//!    - A single-clock `/DTACK` wait (the CPU must accept it; the MD arbiter's usual 2-clock quantum is `U-0005`). `/BR` / `/BG` / `/BGACK` deferral across a normal cycle and across an RMW cycle.
//! 6. **`TAS` Hardware Timing & Mega Drive / Mega CD Quirk**:
//!    - Indivisible 10-clock RMW cycle (`/AS` stays low, `/BG` blocked across read+modify+write).
//!    - MD main CPU (`rmw_writeback_enabled = false`): `TAS <mem>` reads the byte, sets CCR, takes `10(1/1) + EA_read` clocks, and leaves memory unchanged. `TAS Dn` modifies `Dn`.
//!    - MD Genesis 3 VA2 & Mega CD Sub-CPU (`rmw_writeback_enabled = true`): `TAS <mem>` writes bit 7 back to memory.
//! 7. **`RESET` Instruction Hardware Effects**:
//!    - 132 clocks total, one program read at `P+4`, `D0–A7` and `SR` preserved, PC advanced by one word. The 124-clock pin pulse is the UM figure inside that window. MD1 vs MD2 vs Mega CD peripheral effect still needs a hardware ROM.
//! 8. **Illegal Opcode Sweep (`$0000–$FFFF`)**:
//!    - Exhaustive decode table verification of all 65,536 opcodes (every unassigned bit pattern → vector 4, all `$Axxx` → vector 10, all `$Fxxx` → vector 11, all privileged opcodes in user mode → vector 8, `MOVE from SR` legal in user mode, `BTST Dn, #imm` legal, `BTST #imm, #imm` illegal).
//! 9. **`TRAPV` Taken Path**:
//!    - Dedicated unit tests for `TRAPV` with `V = 1` in both user and supervisor mode. The dummy read is at `P+4` with supervisor program function code. The stacked PC is `P+2`. The stacked SR is the SR from before `S` was set. Do not grade this against `TRAPV.json.bin` until that file leaves quarantine; use it only as an address corroboration.
//!
//! ## New unknowns to file
//!
//! 1. VPA autovector length, 9–18 versus 10–19 clocks — [U-0085]
//! 2. MD1 `RESET` peripheral effect — [U-0086]
//! 3. `/AS` during an address error — [U-0087]
//! 4. Address-error fault-time state — [U-0088]
//! 5. Status-refill queue word — [U-0089]
//! 6. `MOVEM.L` extra read on silicon — [U-0090]
//! 7. Per-opcode Group-1 sample edges — [U-0091]
//! 8. E-clock phase when reset is released — [U-0059]
//! 9. Address-error clock boundary on silicon — [U-0092]
//! 10. Predecrement commit visible to an address error — [U-0093]
//! 11. **New** — Where do the startup and synchronizer idle clocks fall among reset's six reads? §1.2 and MC68000UM Table 8-14 constrain the total to 40(6/0). Exact placement of the 16 idle clocks is unknown. This is distinct from the E-clock phase on release in U-0059.
//!
//! # Known unknowns
//!
//! - [U-0005] — MD bus arbiter wait states, DRAM refresh stealing and Z80/VDP DMA interplay (exact per-phase waits).
//! - [U-0012] — Board-revision fingerprint behaviours, including per-revision `TAS` write-back on late ASICs.
//! - [U-0021] — Mega CD Gate Array / Word RAM arbitration timing.
//! - [U-0023] — Mega CD sub-CPU contention and interrupt latency.
//! - [U-0059] — Same-edge grant/reset phase, including the E-clock phase when reset is released.
//! - [U-0085] — `/VPA` autovector length: 9-18 clocks against 10-19, and the E-clock bounds.
//! - [U-0086] — MD1 `RESET` instruction peripheral effect across board revisions.
//! - [U-0087] — `/AS` assertion during an address error.
//! - [U-0088] — Address-error fault-time state per instruction and access (silicon values behind the model table in `group0.rs`).
//! - [U-0089] — What the status-refill queue holds after the first refilled word, on silicon.
//! - [U-0090] — `MOVEM.L` extra read on silicon: trailing read against Moira's first-address double read.
//! - [U-0091] — Per-opcode Group 1 sample edges, the exact clock within each marked operation, and the multiply/shift bus-error flag rule.
//! - [U-0092] — Address-error clock boundary on silicon (corpus 54 against the manual's 50).
//! - [U-0093] — Predecrement commit visible to an address error, per family.
//! - [U-0250] — External `/BERR` fault state for later transfers (the corpus has no injected BERR).
//! - Reset startup placement (no U-id filed): where the 16 idle clocks of the 40(6/0) reset sequence fall among the six supervisor-program reads (8 setup clocks are the `rstp3`-`rstp6` microcode; the other 8 are startup/synchronizer idle). Distinct from the E-clock phase in [U-0059] (`state.rs` section 1.2).
//!
//! # References
//!
//! 1. Motorola, *MC68000 User's Manual* (MC68000UM), ninth edition body tables and Appendix B; *MC68000 Programmer's Reference Manual* (MC68000PRM). Official for the programming model, pin behaviour and printed timings, with the table errata in divergence 7.
//! 2. Sega, Mega Drive Hardware Manual and Mega CD Hardware Manual. Official for board clocking and pin strapping in section 1.1.
//! 3. ijor, [fx68k at 0602ee4](https://github.com/ijor/fx68k/tree/0602ee4627b10f301298f2673d826cdd6baa9327), `fx68k.sv` and `fx68kAlu.sv` (die-derived RTL; `hw-measured`-grade for the rules it alone states, tagged where used).
//! 4. MAME contributors, [m68000-sip.cpp at 460cd42](https://github.com/mamedev/mame/blob/460cd42/src/devices/cpu/m68000/m68000-sip.cpp) and the [same file at 5ff84d2](https://github.com/mamedev/mame/blob/5ff84d249b5071b7c01b06abd24f66b9c83399fb/src/devices/cpu/m68000/m68000-sip.cpp) (microcoded core; source of the `SingleStepTests` corpus lineage).
//! 5. `SingleStepTests` contributors, [m68000 at 64b2531](https://github.com/SingleStepTests/m68000/tree/64b253116a3de04aaac4346c43680960dc9b67e5) (MAME-generated vectors; consensus with itself, not silicon).
//! 6. Moira authors, precise-timing Moira at `67e7a46` (`MoiraExec_cpp.h`, `MoiraALU_cpp.h`, `MoiraExceptions_cpp.h`, `MoiraDataflow_cpp.h`); its approximate timing table is not used where it disagrees with precise execution.
//! 7. ares authors, [ares at 1875ec6ec4](https://github.com/ares-emulator/ares/tree/1875ec6ec4) and the `f14ca4059` revisions cited inline (`ares/component/processor/m68000/`).
//! 8. Michael Pavone, [BlastEm at 930f80483cee](https://www.retrodev.com/repos/blastem/file/930f80483cee/genesis.c) (`genesis.c`, `segacd.c`, `systems.cfg`), including its hardware-measured `/VPA` cycle span.
//! 9. nukeykt, [Nuked-MD at 594ca2a494](https://github.com/nukeykt/Nuked-MD/tree/594ca2a494) (FC1004 system model, arbiter and TAS/RESET wiring).
//! 10. Exodus contributors, `ec00561` (`Devices/M68000/Instructions/TAS.h`), cited inline.
//! 11. YACHT test vectors, cited by line number inline (lines 182, 228-315, 425-435, 684, 861, 1214-1236).
//! 12. flamewing, [68k-bcd-verifier](https://github.com/flamewing/68k-bcd-verifier) (reported Model 1 / Genesis 3 VA2 BCD sweep; a citation, not a re-run measurement here).
//! 13. Tower of Power, data files kept in `docs/specs/md/`: `m68000.extract.json` (independent timing extract the tablegen validator walks) and `m68000-fault-paths.tsv` (the Group 0 fault-path table in `group0.rs`).
//!
//! [U-0059]: archived source
//! [U-0085]: archived source
//! [U-0086]: archived source
//! [U-0087]: archived source
//! [U-0088]: archived source
//! [U-0089]: archived source
//! [U-0090]: archived source
//! [U-0091]: archived source
//! [U-0092]: archived source
//! [U-0093]: archived source
//! [U-0005]: archived source
//! [U-0012]: archived source
//! [U-0021]: archived source
//! [U-0023]: archived source
//! [U-0250]: archived source
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

mod file;
mod group0;
mod profile;
mod scc68070;
mod selectors;
mod tables;
pub use group0::{FaultDivergence, address_error_divergence};
use group0::{FaultPath, FaultPc, FaultSr};

pub use tables::{
    Act, COUNTERS, Cond, DECODE, EDGE_LIST, ENTRIES, EXCEPTIONS, Kind, LOOPS, MICRO_OPS, NODE_EDGES,
};

/// One cycle or internal phase. Its control-flow and fault edges live in `NODE_EDGES`.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct Uop<A = Act> {
    pub kind: Kind,
    pub flags: UopFlags,
    pub act: A,
}

const _: () = assert!(core::mem::size_of::<Uop>() == 4);

/// Prefetch and sample enables from ADR-0004 §3.2.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(transparent)]
pub struct UopFlags(pub u8);

impl UopFlags {
    pub const POLL: u8 = 1;
    pub const ADDR_AU: u8 = 2;
    pub const ADDR_T: u8 = 4;
    pub const SHIFT: u8 = 8;
    pub const LOAD_IRC: u8 = 16;
    pub const ADV: u8 = 32;
    pub const INL: u8 = 64;
    pub const LOAD_IRD: u8 = 128;

    #[must_use]
    pub const fn contains(self, flag: u8) -> bool {
        self.0 & flag == flag
    }
}

/// Nominal transfer shape. Byte strobes select UDS on even addresses and LDS
/// on odd addresses. IACK uses both and returns its vector on D7–D0.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BusShape {
    pub direction: Direction,
    pub size: TransferSize,
    pub strobes: Strobes,
    pub function: FunctionCode,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Direction {
    Read,
    Write,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TransferSize {
    Byte,
    Word,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Strobes {
    ByAddress,
    Both,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FunctionCode {
    CurrentProgram,
    CurrentData,
    SupervisorProgram,
    SupervisorData,
    Cpu,
}

impl Kind {
    /// Elapsed clocks at zero wait. IACK's VPA duration comes from the bus.
    #[must_use]
    pub const fn clocks(self) -> u16 {
        if self.bus().is_some() { 4 } else { 2 }
    }

    #[must_use]
    pub const fn bus(self) -> Option<BusShape> {
        use Direction::{Read, Write};
        use FunctionCode::{Cpu, CurrentData, CurrentProgram, SupervisorData, SupervisorProgram};
        use Strobes::{Both, ByAddress};
        let (direction, strobes, function) = match self {
            Self::Idle | Self::Pin | Self::RmwIdle | Self::StopEnter => {
                return None;
            }
            Self::Fetch | Self::ProgramWord | Self::ProgramHigh | Self::ProgramLow => {
                (Read, Both, CurrentProgram)
            }
            Self::ProgramByte => (Read, ByAddress, CurrentProgram),
            Self::SupervisorFetch | Self::ResetVector => (Read, Both, SupervisorProgram),
            Self::SupervisorReadWord | Self::VectorHigh | Self::VectorLow => {
                (Read, Both, SupervisorData)
            }
            Self::FramePcLow
            | Self::FramePcHigh
            | Self::FrameSr
            | Self::FrameIr
            | Self::FrameAddrLow
            | Self::FrameAddrHigh
            | Self::FrameSsw => (Write, Both, SupervisorData),
            Self::ReadByte | Self::RmwRead => (Read, ByAddress, CurrentData),
            Self::ReadWord | Self::ReadHigh | Self::ReadLow => (Read, Both, CurrentData),
            Self::WriteByte | Self::RmwWrite => (Write, ByAddress, CurrentData),
            Self::WriteWord | Self::WriteHigh | Self::WriteLow => (Write, Both, CurrentData),
            Self::Iack => (Read, Both, Cpu),
        };
        let size = match self {
            Kind::ReadByte
            | Kind::WriteByte
            | Kind::ProgramByte
            | Kind::RmwRead
            | Kind::RmwWrite => TransferSize::Byte,
            Kind::Idle
            | Kind::Pin
            | Kind::StopEnter
            | Kind::Fetch
            | Kind::SupervisorFetch
            | Kind::ReadWord
            | Kind::ReadHigh
            | Kind::ReadLow
            | Kind::WriteWord
            | Kind::WriteHigh
            | Kind::WriteLow
            | Kind::ProgramWord
            | Kind::ProgramHigh
            | Kind::ProgramLow
            | Kind::SupervisorReadWord
            | Kind::FramePcLow
            | Kind::FrameSr
            | Kind::FramePcHigh
            | Kind::FrameIr
            | Kind::FrameAddrLow
            | Kind::FrameSsw
            | Kind::FrameAddrHigh
            | Kind::VectorHigh
            | Kind::VectorLow
            | Kind::ResetVector
            | Kind::Iack
            | Kind::RmwIdle => TransferSize::Word,
        };
        Some(BusShape {
            direction,
            size,
            strobes,
            function,
        })
    }
}

// tablegen: selector
#[derive(Clone, Copy, Debug)]
pub enum Exit {
    /// Reached the next address/execute segment of this form.
    Segment,
    /// Run the instruction-boundary check, including trace before interrupt.
    Boundary,
    /// Run the STOP boundary check, then enter the stopped sampling grid.
    Stop,
    /// Double-fault halt. Only external reset can leave it.
    Halt,
}

// tablegen: selector
#[derive(Clone, Copy, Debug)]
pub enum Target {
    Pc(u16),
    Exit(Exit),
}

#[derive(Clone, Copy, Debug)]
pub struct Edge<C = Cond> {
    pub cond: C,
    pub target: Target,
}

/// Fault edges are independent of the action's success condition.
// tablegen: selector
#[derive(Clone, Copy, Debug)]
pub enum Fault {
    None,
    Bus,
    AddressOrBus,
    DoubleBus,
    DoubleAddressOrBus,
    /// IACK BERR selects vector 24 and follows its success edge.
    Spurious,
}

#[derive(Clone, Copy, Debug)]
pub struct NodeEdges {
    pub success: Span,
    pub fault: Fault,
}

/// A contiguous range in a generated table.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Span {
    pub start: u16,
    pub len: u16,
}

impl Span {
    #[must_use]
    pub const fn pc(self, step: u16) -> Option<u16> {
        if step < self.len {
            self.start.checked_add(step)
        } else {
            None
        }
    }

    #[must_use]
    pub const fn step(self, pc: u16) -> Option<u16> {
        match pc.checked_sub(self.start) {
            Some(step) if step < self.len => Some(step),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Segment {
    Source,
    Destination,
    Execute,
}

// tablegen: data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Size {
    Unsized,
    Byte,
    Word,
    Long,
}

// tablegen: data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Mode {
    Dn,
    An,
    Indirect,
    Postincrement,
    Predecrement,
    Displacement,
    Index,
    AbsoluteWord,
    AbsoluteLong,
    PcDisplacement,
    PcIndex,
    Immediate,
}

#[derive(Clone, Copy, Debug)]
pub struct Entry<A = Act> {
    /// Stable continuation identity. The decode entry index is derived.
    pub id: u16,
    pub continuation: u64,
    /// Source EA, destination EA and execute ranges in `MICRO_OPS`.
    pub segments: [Span; 3],
    /// Execute entry choices in `EDGE_LIST`. EA segments start at step zero.
    pub execute: Span,
    pub select: Option<A>,
    pub privileged: bool,
    pub size: Size,
    pub ea: Option<Mode>,
    pub dst: Option<Mode>,
}

impl<A> Entry<A> {
    /// Address of a saved continuation within this form.
    #[must_use]
    pub const fn pc(&self, segment: Segment, step: u16) -> Option<u16> {
        self.segments[segment as usize].pc(step)
    }

    /// The local step of a PC, interpreted in this caller's form and segment.
    #[must_use]
    pub const fn step(&self, segment: Segment, pc: u16) -> Option<u16> {
        self.segments[segment as usize].step(pc)
    }
}

/// Recover the form of a continuation by its stable id.
#[must_use]
pub fn form(id: u16) -> Option<&'static Entry> {
    let index = ENTRIES.binary_search_by_key(&id, |entry| entry.id).ok()?;
    ENTRIES.get(index)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Loop {
    pub body: Span,
    pub counter: u8,
    pub min: u8,
    pub max: u8,
    /// Iterations already paid before entering this loop, if any.
    pub subtract: u8,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ExceptionEntries {
    pub address_error: u16,
    pub bus_error: u16,
    pub chk_negative: u16,
    pub chk_upper: u16,
    pub divide_zero: u16,
    pub halt: u16,
    pub illegal: u16,
    pub interrupt: u16,
    pub line_a: u16,
    pub line_f: u16,
    pub privilege: u16,
    pub reset: u16,
    pub trace: u16,
    pub trap: u16,
    pub trap_v: u16,
}

impl Entry {
    /// Decode-time replacement for a user-mode privileged instruction.
    #[must_use]
    pub const fn privilege_violation(&self) -> Option<u16> {
        if self.privileged {
            Some(EXCEPTIONS.privilege)
        } else {
            None
        }
    }
}

/// IACK BERR continues the interrupt entry with vector 24.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BusErrorTarget {
    Entry(u16),
    SpuriousVector24,
}

impl Fault {
    #[must_use]
    pub const fn address_error(self, exceptions: &ExceptionEntries) -> Option<u16> {
        match self {
            Self::AddressOrBus => Some(exceptions.address_error),
            Self::DoubleAddressOrBus => Some(exceptions.halt),
            Self::None | Self::Bus | Self::DoubleBus | Self::Spurious => None,
        }
    }

    #[must_use]
    pub const fn bus_error(self, exceptions: &ExceptionEntries) -> Option<BusErrorTarget> {
        match self {
            Self::None => None,
            Self::Bus | Self::AddressOrBus => Some(BusErrorTarget::Entry(exceptions.bus_error)),
            Self::DoubleBus | Self::DoubleAddressOrBus => {
                Some(BusErrorTarget::Entry(exceptions.halt))
            }
            Self::Spurious => Some(BusErrorTarget::SpuriousVector24),
        }
    }
}

/// RESET output pin id in a [`top_bus::CycleKind::Pin`] request.
/// A data value of 1 asserts the signal and 0 releases it.
pub const RESET_PIN: u32 = 0;

mod actions;
mod alu;
mod engine;
mod state;

#[cfg(feature = "fold-coverage")]
pub use engine::CompletionCoverage;
pub use engine::{Cpu, DebugPokeError, DebugPrefetchEdit, DebugRegister, M68000};
pub use profile::{Mc68000, Profile};
pub use scc68070::{Scc68070, Scc68070Scalars};
pub use state::{Config, Inputs, Registers, Scalars};
mod execute;

impl Exit {
    pub(crate) const fn is_stop(self) -> bool {
        match self {
            Exit::Stop => true,
            Exit::Segment | Exit::Boundary | Exit::Halt => false,
        }
    }
}
