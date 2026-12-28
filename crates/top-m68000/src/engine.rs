//! [U-0005]: archived source
//! [U-0012]: archived source
//! [U-0023]: archived source
// SPDX-License-Identifier: MPL-2.0
//! # MC68000 bus engine: cycle timing, prefetch queue, exceptions and platform quirks
//!
//! Spec sections 3, 6.2 (except 6.2.4's fault-time table, in `group0.rs`),
//! 6.3 and 7. The fault-time state table itself is in `group0.rs`.
//! ## 3. Bus Cycle Timing & Two-Word Prefetch Queue
//!
//! ### 3.1 Bus Cycle Primitives (CPU Clock Periods)
//!
//! One MC68000 internal microcycle equals **2 CPU clock cycles** (`T1–T4`, where each `T` is one half-clock phase `Phi1`/`Phi2`). All timing numbers below are in **CPU clock cycles** (`CLK`, 7.67 MHz on MD / 12.5 MHz on MCD).
//!
//! 1. **Standard Asynchronous Read / Write Cycle (0 wait states)**: **4 clocks** (`8` half-clock states `S0–S7`).
//!    - `S0` (clock 0, high): `FC2–FC0` driven; `R/W` high (read) or remains high until `S2` (write).
//!    - `S1` (clock 0, low): `A23–A1` driven.
//!    - `S2` (clock 1, high): `/AS` asserted; on read, `/UDS`/`/LDS` asserted; on write, `R/W` driven low.
//!    - `S3` (clock 1, low): on write, `D15–D0` driven.
//!    - `S4` (clock 2, high): on write, `/UDS`/`/LDS` asserted; the slave may assert `/DTACK`, `/BERR`, or `/VPA`.
//!    - End of `S4`: the CPU samples the synchronized termination. If none of `/DTACK`, `/VPA`, or `/BERR` has ended the cycle, the bus **stays in S4 for one more CPU clock** and samples again (`official`, `MC68000UM §5.1.1` State 4 and `§6.1`; `consensus`, `ref: fx68k@0602ee4:fx68k.sv:2314-2340`). Each missed sample is **one clock**, not a two-clock pair. A slave that answers on a single clock is a legal wait. Mega Drive arbitration often delays `/DTACK` by an even number of clocks; that quantum belongs to the arbiter (`U-0005`), not to the CPU. If `/DTACK` never arrives and `/BERR` stays inactive, the cycle waits in S4 forever (§7.4).
//!    - `S5` (clock 2, low, only after the cycle has been terminated): the machine leaves the wait loop.
//!    - `S6` (clock 3, high): read data valid on `D15–D0`.
//!    - `S7` (clock 3, low): read data latched into `DBIN` or `IRC`; `/AS`, `/UDS`, `/LDS` negated.
//! 2. **Internal Idle Microcycle (`n`)**: **2 clocks** (no external bus activity; `/AS` high).
//! 3. **Read-Modify-Write Cycle (`TAS <mem>`)**: **10 clocks** (`S0–S19`, zero wait states) (`MC68000UM §5.1.3`; `ref: fx68k@0602ee4:fx68k.sv:2328-2414`):
//!    - `S0–S7` (4 clocks): Byte read cycle (`/AS` low, `R/W` high, `/UDS` or `/LDS` low; `/UDS`/`/LDS` negate at `S7`, **but `/AS` remains asserted low**).
//!    - `S8–S11` (2 clocks): Internal ALU test & set bit 7 (`n` microcycle; `/AS` remains low; `/BG` bus grant is blocked).
//!    - `S12–S19` (4 clocks): Byte write-back cycle to the same address (`R/W` goes low, `D15–D0` driven, `/UDS` or `/LDS` asserted, waits for `/DTACK`, then `/AS` and `/UDS`/`/LDS` negate at `S19`).
//! 4. **Synchronous M6800 Peripheral / Autovector Cycle (`/VPA`)**:
//!    - Triggered when `/VPA` is asserted low (and `/DTACK` remains high) during `S4` (`FC = 111` for IACK on Mega Drive and Mega CD, or any peripheral asserting `/VPA`).
//!    - Free-running E-clock counter `eCntr` cycles `0 → 1 → … → 9 → 0` (`E = 0` during `0..5`, `E = 1` during `6..9`).
//!    - Once `/VPA` is sampled low with address outputs enabled, the CPU waits until `eCntr == 3` (`Phi2`) to assert `/VMA` low, then holds the cycle until `E` falls (`eCntr == 9` `Phi2`), completing the bus cycle (`S6–S7`) as `E` falls and negating `/VMA` on `eCntr == 0` (`Phi1`) (`ref: fx68k@0602ee4:fx68k.sv:468-504`).
//!    - **Duration**: Because the cycle starts at an arbitrary `eCntr` phase `0..9`, the bus cycle takes **9 to 18 CPU clocks** (per FX68K silicon model and `BlastEm` hardware measurements, `ref: blastem@930f80483cee:genesis.c:994-1001`) — or **10 to 19 clocks** per Motorola UM Appendix B (see §9 Divergences). This adds **5 to 14** (or 6 to 15) wait clocks compared to a 4-clock `/DTACK` cycle.
//! 5. **Bus Arbitration (`/BR`, `/BG`, `/BGACK`)**:
//!    - External master asserts `/BR`; CPU asserts `/BG` after current bus cycle (blocked during `S0` and across the entire RMW `/AS`-low interval). External master waits for `/AS`, `/DTACK`, `/BGACK` high, asserts `/BGACK`, negates `/BR`. CPU floats address/data/control pins while `/BGACK` is low and stalls any pending bus cycle (`S0` cannot start) until `/BGACK` negates. On Mega Drive, VDP DMA and Z80 68K-bank accesses hold `/BR`/`/BGACK` (exact MD arbiter timings: `U-0005`).
//!
//! ### 3.2 Two-Word Prefetch Queue and Self-Modifying Code
//!
//! The MC68000 maintains a **two-word prefetch pipeline** (`IRC` and `IR`/`IRD`):
//!
//! - **Steady-state invariant**: When an instruction at address `P` begins executing:
//!   - `IRD` holds the opcode word fetched from `P`.
//!   - `IRC` **already holds** the next word fetched from `P + 2` (either the first extension word of the current instruction, or the opcode of the next instruction for 1-word instructions).
//!   - The internal next-prefetch address (`AU`) is `P + 4`.
//! - **Single-word sequential step (`prefetch` / `np`)**: Transfers `IRC → IR` and issues one 4-clock program read at `AU` into `IRC`, then advances `AU` by `+2`. `IR → IRD` happens when the next instruction begins, not in the middle of the idle clocks that may follow this read.
//! - **Refill is a queue operation, not a promise of two back-to-back reads.** A control transfer (`taken Bcc` / `BRA` / `BSR` / `DBcc`, `JMP`, `JSR`, `RTS`, `RTR`, `RTE`, exceptions) discards the stale `IRC` and sets `AU` to the target. It then performs two program reads, at `target` and `target + 2`, leaving `AU = target + 4`. Other bus cycles may sit between those two reads:
//!   - `JSR (An)` reads the target, writes the return address high word, writes the return address low word, then reads `target + 2` (`consensus`: `ref: Moira@67e7a46` precise `JSR (A0)`, 16 clocks; the §6.1 row).
//!   - Exception entry reads the handler, waits **2 clocks**, then reads `handler + 2` (§6.2.3).
//! - **Intervening write (self-modifying code) semantics** (`consensus`; `ref: fx68k@0602ee4:fx68k.sv:318-325`; `ref: mame@460cd42:src/devices/cpu/m68000/m68000-sip.cpp`; `ref: Moira@67e7a46:Moira/MoiraDataflow_cpp.h`):
//!   - Suppose instruction `I0` at address `P` writes to memory at address `W`:
//!     - If `I0` is a 1-word instruction (`MOVE.W D0, (A0)` at `P`), `IRC` **already contains** the old word at `P + 2` before `I0` executes! Writing to `W = P + 2` **does NOT change `IRC`**, so the CPU will execute the **old** instruction word at `P + 2`.
//!     - For `W = P + 4`: whether `I0`'s write is visible to the fetch of `P + 4` depends on the **exact bus-cycle order** of `I0`!
//!       - If `I0` writes **before** its final prefetch (e.g., `MOVE.W D0, (A0)` has order `nw np`): the write to `P + 4` completes BEFORE `np` reads `P + 4`, so the **new** word at `P + 4` IS loaded into `IRC`.
//!       - If `I0` prefetches **before** its final write (e.g., `MOVE.W D0, -(A0)` has order `np nw`, or `ADD.W D0, (A0)` has order `nr np nw`): `np` reads `P + 4` **BEFORE** `nw` writes `P + 4`, so `IRC` captures the **old** word at `P + 4`! (A write to `P + 6` would be seen by the following instruction's prefetch.)
//!   - An instruction that writes `SR` or `CCR` (`MOVE to SR`, `MOVE to CCR`, `ANDI` / `ORI` / `EORI` to `SR` or `CCR`) does **not** refill at a fixed `P + 2` and `P + 4`. After the status write, the two program reads are at **`P + length`** and **`P + length + 2`**, where `length` is the byte length of the retiring instruction including its immediate or extension (`consensus` on the addresses: `ref: SingleStepTests/m68000@64b2531` status-update files, review sample 1,685 cases; precise `ref: Moira@67e7a46` — `MOVE Dn,SR` and `MOVE Dn,CCR` read `P+2` then `P+4`; `MOVE #imm,SR` reads `P+4` then `P+6`).
//!   - **Execute the first refilled word.** If the earlier prefetch saw an old opcode and the read at `P+length` sees a replacement, the replacement becomes IR/IRD. The read at `P+length+2` fills IRC. FQ supplied `MOVEQ #1,D1` on the earlier fetch and `MOVEQ #2,D1` on the reread. FX executed the latter (D1=2) after each of MOVE, ANDI, ORI and EORI to each of SR and CCR. MOVE used a Dn source. The immediate forms placed the discriminating word at P+4. Confidence in the hardware choice is `single-source` given the divergent Moira helper; evidence is fx68k@0602ee4 (FQ simulation, queue strobes at fx68k.sv:318–325) and MAME@5ff84d2 (m68000-sip.cpp, status-write completion).
//!
//! ---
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
//! ### 6.2.2 Group 0 / 1 / 2 Priorities & Interactions
//!
//! Priority order from highest to lowest (`official`, `MC68000UM Table 6-3`; `ref: fx68k@0602ee4:fx68k.sv:2137-2165`):
//!
//! 1. **Group 0** (aborts current instruction immediately mid-bus-cycle):
//!    - **Reset** (highest) > **Address Error** / **Bus Error** (mutually exclusive on a given bus cycle; Address Error suppresses `/UDS`/`/LDS` before external bus responds).
//!    - Clears `Tpend` (any pending Trace is discarded).
//! 2. **Group 1** (recognized at the instruction boundary, on the `[IPL]` microcycle in §6.3, which is not the `IR → IRD` transfer and is not always the last cycle):
//!    - **Trace** (`Tpend == 1`) > **Interrupt** (`intPend == 1`) > **Illegal / Line-A / Line-F / Privilege Violation** (mutually exclusive for a single opcode).
//!    - **Trace + Interrupt**: If both `Tpend` and `intPend` are set at the end of an instruction, **Trace wins**! Trace enters Supervisor mode, clears `SR.T`, and pushes the exception frame; then at the end of the Trace handler's entry prefetch (before the Trace handler's first instruction executes), `intPend` is still asserted, so the **Interrupt** fires immediately before the Trace handler's first instruction, pushing the Trace handler's entry PC! When the Interrupt handler returns (`RTE`), execution resumes at the first instruction of the Trace handler.
//!    - **Trace + Illegal / Privilege**: If `Tpend == 1` from the previous instruction and the next prefetched opcode is Illegal or Privileged, **Trace wins** (the Illegal/Privilege opcode is not executed until after the Trace handler `RTE`s). Conversely, if `SR.T == 1` when an Illegal or Privileged instruction *itself* is decoded, the Illegal/Privilege exception clears `Tpend` and `SR.T`, so **no Trace occurs** for the illegal/privileged instruction (`official`, `MC68000UM §6.3.5`).
//!    - **Trace + Group 2 (`TRAP`/`TRAPV`/`CHK`/`DIV0`)**: When `SR.T == 1` at the start of an instruction that raises a Group 2 exception, the Group 2 exception executes first, pushing the old `SR` (with `T = 1`) and clearing `SR.T = 0`, **WITHOUT clearing `Tpend`**! Consequently, after vectoring to the Group 2 handler, `Tpend` is STILL set, so a **Trace exception is taken immediately before the first instruction of the Group 2 handler**! (`hw-measured` / microcode: `ref: fx68k@0602ee4:fx68k.sv:577-580`; `ref: mame@460cd42:m68000-sip.cpp` — notice `state_illegal_ip` clears `m_next_state == S_TRACE`, whereas `trap1`–`trap9` in `TRAP`/`CHK`/`DIV0`/`TRAPV` do NOT clear `S_TRACE`!).
//!    - **Trace + `MOVE to SR` / `RTE` / `ANDI/ORI/EORI to SR`**: `Tpend` is latched at the **start** of the instruction (`updTpend` from `SR.T` before the instruction modifies `SR`). Therefore, an instruction that *enables* `SR.T` (`0 → 1`) is **not** traced itself (tracing begins on the next instruction); an instruction that *disables* `SR.T` (`1 → 0`) **is** traced!
//! 3. **Group 2** (raised during instruction execution):
//!    - `TRAP`, `TRAPV`, `CHK`, Divide by Zero (mutually exclusive).
//!
//! ### 6.2.3 Exact Exception Stacking Order & Timing
//!
//! **Critical hardware quirk**: The MC68000 does **NOT** write exception stack frames in strictly descending address order! Both Group 1/2 and Group 0 write `PC low` first, skip down to write `SR`, then step UP to write `PC high` (`consensus` / silicon microcode: `ref: mame@460cd42:m68000-sip.cpp` `state_bus_error_ip`, `state_interrupt_ip`, `state_trace_ip`; `ref: Moira@67e7a46:MoiraExceptions_cpp.h:9-63`).
//!
//! #### Group 1 & Group 2 (6-byte / 3-word frame)
//!
//! Final stack layout at `SSP_new = SSP_old - 6`:
//! - `SSP_new + 0`: Saved `SR` (16-bit)
//! - `SSP_new + 2`: Saved `PC[31:16]` (high word)
//! - `SSP_new + 4`: Saved `PC[15:0]` (low word)
//!
//! **Exact bus-cycle sequence — Trace / Illegal / Line-A / Line-F / Privilege / `TRAP`** (`34(4/3)` clocks):
//! 1. `nn` (4 clocks): Save original `SR` to `FTU`; set `SR.S = 1`, `SR.T = 0` (swapping `USP ↔ SSP` if `S` was `0`); compute `SSP - 2`.
//! 2. `ns` (4 clocks): Write **`PC[15:0]`** to `SSP - 2` (`FC = 101`).
//! 3. `nS` (4 clocks): Write **original `SR`** to `SSP - 6` (`FC = 101`); commit `SSP ← SSP - 6`.
//! 4. `ns` (4 clocks): Write **`PC[31:16]`** to `SSP - 4` (`FC = 101`).
//! 5. `nV` (4 clocks): Read vector high word at `vector * 4` (`FC = 101`).
//! 6. `nv` (4 clocks): Read vector low word at `vector * 4 + 2` (`FC = 101`).
//! 7. `np` (4 clocks): Prefetch handler word 1 at `handler_pc` → `IRC` (`FC = 110`).
//! 8. `n` (2 clocks): Internal idle (`11c trap9` — the 2 clocks missing in YACHT!).
//! 9. `[IPL]np` (4 clocks): Transfer `IRC → IR → IRD`, latch Group 1 exceptions, prefetch handler word 2 at `handler_pc + 2` → `IRC` (`FC = 110`).
//!
//! *(Total: `4 + 12 + 8 + 4 + 2 + 4 = 34` clocks. For `CHK` trap: `+4` clocks before step 1 for upper-bound trap = `38`, or `+6` for `Dn < 0` = `40`. For `DIV0`: `+4` clocks before step 1 = `38`. For `TRAPV` trap: replaces step 1's `nn` with the 4-clock supervisor dummy read `np(sup)` = `34(5/3)` clocks.)*
//!
//! **Exact bus-cycle sequence — Interrupt** (`44(5/3)` clocks vectored, **`49–58` or `50–59` clocks autovectored on MD/MCD**):
//! 1. `nnn` (6 clocks): Save original `SR`; set `SR.S = 1`, `SR.T = 0`, **`SR.I ← latched_level`**; prepare IACK address `$FFFFF0 | (level << 1)` (`A23–A4 = 1`, `A3–A1 = level`, `A0` not driven; note `A19–A4 = 1` on 24-bit bus).
//! 2. `ns` (4 clocks): Write **`PC[15:0]`** to `SSP - 2` (`FC = 101`).
//! 3. `ni` (**IACK bus cycle**, `FC = 111`, `R/W = 1`, `/LDS = 0` on odd byte or word read):
//!    - Vectored (`/DTACK`): **4 clocks**; reads 8-bit vector number from `D7–D0`.
//!    - **Autovectored (`/VPA` — Mega Drive & Mega CD)**: **9–18 clocks** (FX68K/BlastEm) or **10–19 clocks** (MC68000UM) synchronized to E-clock (§3.1); vector number = `24 + level`.
//!    - Spurious (`/BERR`): **4 clocks** (+ debounce); vector number = `24` (Spurious Interrupt).
//! 4. `nn` (4 clocks): Internal vector justification (`itlx6`, `itlx7`).
//! 5. `nS` (4 clocks): Write **original `SR`** to `SSP - 6` (`FC = 101`); commit `SSP ← SSP - 6`.
//! 6. `ns` (4 clocks): Write **`PC[31:16]`** to `SSP - 4` (`FC = 101`).
//! 7. `nV`, `nv` (8 clocks): Read vector address from `vector * 4` and `vector * 4 + 2` (`FC = 101`).
//! 8. `np`, `n`, `[IPL]np` (10 clocks): Prefetch handler word 1, 2-clock `trap9` idle, prefetch handler word 2 (`FC = 110`).
//!
//! *(Check: `6 + 4 + 4(vectored) + 4 + 8 + 8 + 10 = 44` clocks! With autovector IACK of `9–18` clocks: `49–58` clocks; with `10–19` clocks: `50–59` clocks. Notice the IACK cycle occurs **AFTER** `PC[15:0]` is pushed and **BEFORE** `SR` and `PC[31:16]` are pushed — this is when the Mega Drive VDP clears its pending interrupt flag upon seeing `/INTAK`!)*
//!
//! #### Group 0 — Address Error & Bus Error (14-byte / 7-word frame)
//!
//! Final stack layout at `SSP_new = SSP_old - 14`:
//! - `SSP_new + 0`: **Special Status Word (SSW)** (16-bit):
//!   - Bits `15:5`: **Copied from `IRD[15:5]`** (undocumented silicon behaviour confirmed in `fx68k@0602ee4:fx68k.sv:629-630`, `mame@460cd42:m68000-sip.cpp` `bser6`, `Moira`).
//!   - Bit `4`: `R/W` (`1` = Read, `0` = Write).
//!   - Bit `3`: `I/N` (`0` = Instruction execution, `1` = Not instruction — i.e., latched exception selection, including the advanced-IRD case in §6.2.4).
//!   - Bits `2:0`: `FC2–FC0` of the faulting bus cycle (`001` User Data, `010` User Prog, `101` Sup Data, `110` Sup Prog, `111` CPU/IACK).
//! - `SSP_new + 2`: Faulting Access Address `[31:16]` (bits `23:16` valid; upper byte from internal `AOB`).
//! - `SSP_new + 4`: Faulting Access Address `[15:0]` (includes odd bit 0 for Address Error!).
//! - `SSP_new + 6`: Instruction Register (`IRD`).
//! - `SSP_new + 8`: Original `SR`.
//! - `SSP_new + 10`: Saved `PC[31:16]`.
//! - `SSP_new + 12`: Saved `PC[15:0]`.
//!
//! **Two different totals. Do not add them.**
//!
//! - **Oracle boundary** (what `SingleStepTests/m68000` and precise Moira produce): **54 CPU clocks after the end of the logged 4-clock `re` or `we`**. The faulting cycle itself is those 4 clocks and is not part of the 54. An odd `MOVE.W (A0),D0` with no earlier bus cycle is 58 clocks from the start of execution (4 + 54). Every one of the **55,606** address-error records in `ref: SingleStepTests/m68000@64b2531` has 54 clocks after the fault transaction, **8 idle clocks** before the first stack write, and **2 idle clocks** between the last two reads. The review's 6,948-record sample was the same shape.
//! - **Manual boundary**: UM Table 8-14 prints address error and bus error as **`50(4/7)`**. That is 4 clocks shorter. The manual does not say which 4 clocks it omits. Silicon was not measured. Matching the test corpus means producing 54, not 50.
//!
//! Stacking order after the fault transaction (`ref: mame@460cd42:m68000-sip.cpp` `state_bus_error_ip`; precise `ref: Moira@67e7a46` with address errors enabled):
//!
//! 1. `nnnn` (**8 clocks**): Latch SSW and faulting address; save original `SR`; set `SR.S = 1`, `SR.T = 0`; clear `Tpend`; set `in_group0_exception = true`. The previous draft's 4-clock `nn` is the difference between 50 and 54.
//! 2. `ns` (4): Write **`PC[15:0]`** at the frame's `+12` slot (`SSP_entry - 2` only when nothing has already moved `SSP`).
//! 3. `ns` (4): Write original **`SR`** at `+8`.
//! 4. `nS` (4): Write **`PC[31:16]`** at `+10`.
//! 5. `ns` (4): Write **`IRD`** at `+6`.
//! 6. `ns` (4): Write **access address `[15:0]`** at `+4` (bit 0 set on an address error).
//! 7. `ns` (4): Write **`SSW`** at `+0` and commit `SSP` to the frame base.
//! 8. `nS` (4): Write **access address `[31:16]`** at `+2`.
//! 9. `nV`, `nv` (8): Read vector 2 (`$000008`, bus error) or vector 3 (`$00000C`, address error), supervisor data.
//! 10. `np`, `n`, `[IPL]np` (10): Handler prefetch, **2 idle clocks**, second handler prefetch. Clear `in_group0_exception` when that second prefetch completes.
//!
//! `8 + 28 + 8 + 10 = 54`. The seven writes are still `PC` low, `SR`, `PC` high, `IRD`, address low, `SSW`, address high. Their offsets match the finished frame in all 55,606 records. In **2,718** of those records the finished frame base is not `SSP` at instruction entry minus 14, because the instruction had already changed SSP. Use the register columns in §6.2.4.
//!
//! ### 6.2.4 Address Error Details & Double Bus Fault Halt
//!
//! - **Address Error bus signals**: When a word or longword bus cycle starts with `AOB[0] == 1`, the CPU **suppresses `/UDS` and `/LDS`** so no memory write commits (`ref: fx68k@0602ee4:fx68k.sv:2402-2410`; `SingleStepTests/m68000` logs these as `re` / `we` cycles). *(See §9 Divergences regarding `/AS` assertion during Address Error.)*
//! - **Double Bus Fault → `HALTED` state** (`official`, `MC68000UM §5.4.3`; `ref: fx68k@0602ee4:fx68k.sv:392,1973-1974`):
//!   - Occurs if a **Bus Error** or **Address Error** happens while `in_group0_exception == true` — specifically during Reset, Bus Error, or Address Error exception processing (e.g., an **odd `SSP`** when entering Address Error/Bus Error, or an odd handler PC in vector 0/1/2/3!).
//!   - Note: An odd `SSP` when entering a **Group 1 or Group 2** exception (e.g. `TRAP`, Interrupt, Illegal, Privilege, Trace, `CHK`, `DIV0`, `TRAPV`) causes an Address Error on the first stack write (`SSP - 2`), which then tries to stack the Address Error frame onto the *same* odd `SSP` — causing a second Address Error inside Group 0 processing, which immediately triggers a **Double Bus Fault**!
//!   - In `HALTED` state: the CPU stops executing instructions and bus cycles, floats the address/data buses, asserts `/HALT` low as an output, and **can ONLY exit via external `/RESET`**.
//!
//! ## 6.3 Interrupt Sampling Point Relative to Instruction End
//!
//! Interrupt recognition has two stages (`consensus` of `ref: fx68k@0602ee4:fx68k.sv:413-453,2105-2133` and `ref: Moira@67e7a46` `checkForIrq`; not a Mega Drive measurement):
//!
//! 1. **Synchronizer and `intPend`.** The `/IPL` pins are sampled on one clock and compared with the previous sample on the next. The level is stable only when those two samples match. On a stable sample the set term is evaluated before the clear term, and the set wins if both would fire:
//!    - **Set** when `(level == 7 and this sample is a rising edge into 7)` or `(level > mask)`.
//!    - **Otherwise clear** on a level-7 acknowledge, or when the stable level is not 7 and is not greater than the mask.
//!    - Levels 1–6 are therefore level-triggered: pending tracks `level > mask`.
//!    - Level 7 is both. A rising edge sets pending even when the mask is already 7. While the level stays 7 and the mask stays 7, the edge term is false after that first stable sample and the compare term is false, so it does not re-enter. Acknowledging that interrupt clears pending.
//!    - If the mask later falls below 7 while the level is still stably 7, the compare term sets pending again. Acknowledge does not retire a level that is still present and now exceeds the mask.
//!    - The Mega Drive main CPU ties `/IPL0` high, so it never sees level 7. The Mega CD sub-CPU does not use level 7 either. The rule is still part of this CPU.
//!    - `inl`, the level copied into the acknowledge cycle, is latched on the `IRC → IR` strobe. That enable is not the same clock edge as the Group-1 decision latches, which also require the `IRC → IR` microcode bit and are a different enable from `IR → IRD` (`ref: fx68k@0602ee4:fx68k.sv:318-324,2105-2133`).
//! 2. **Where `[IPL]` sits.** FX68K arms the Group-1 latches only on a microcycle whose `IRC → IR` bit is set, and that enable is separate from `IR → IRD` and from the `inl` latch. The transaction corpus cannot see the edge. The rows in §6.1 are the specified positions. Two of them are pinned down; the rest of the map is not.
//!    - **Class A** — `[IPL]` is on a prefetch that follows the write (`MOVE` to `(An)`, `(An)+`, displacement, or absolute). The write completes before the sample. A VDP interrupt raised by that write usually misses this instruction and is taken after the next one, because the VDP's delay plus the 2-clock synchronizer does not fit in the gap. `MOVE` to `SR` and `ANDI` to `SR` update the mask several clocks before their last prefetch, so an interrupt that was already asserted is taken at the end of that instruction.
//!    - **Class B** — the row puts `[IPL]` at the start of the final write, after an earlier prefetch (`MOVE` to `-(An)`, `CLR`, arithmetic and bit operations to memory: `np [IPL]nw`). The sample is before that write's strobes. An `/IPL` change caused by the write is not visible until a later instruction.
//!    - **Class C** — `MULU` / `MULS`, register and immediate shifts, `ADD.L` / `SUB.L` to `Dn`, register `ABCD` / `SBCD` / `NBCD`, `ADDQ` / `SUBQ`, and register bit operations. `[IPL]` is the prefetch **before** the trailing idle run. The register result is written after the idles. An IPL change during those idles is not sampled by this instruction. Precise Moira polls during that prefetch and idles afterwards (`ref: Moira@67e7a46`). The earlier draft put this sample on the last idle for multiply and shift, which contradicted the `ADD.L Dn` row and those two cores. Whether any other opcode samples again after its last prefetch is **unknown**.
//!
//! **Clock within each marked operation.** For every `[IPL]` in §6.1 and
//! §6.2.3 the offset in CPU clocks is **unknown**. The marker identifies the
//! operation. Neither the transaction traces (§11.1) nor the FX68K/Moira
//! comparison above establish a silicon edge relative to its start. ADR-0004
//! §3.4 uses the first edge as a scheduling placeholder. STOP has no marker
//! during entry and checks once per clock while stopped. The RESET instruction
//! marks its final prefetch (ADR-0004 §3.5). See [U-0091].
//!
//! ---
//!
//! ## 7. Mega Drive & Mega CD Platform Quirks
//!
//! ### 7.1 `TAS <mem>` Write-Back Failure on Mega Drive
//!
//! - **Hardware mechanism** (`hw-measured`, `consensus`: `ref: Nuked-MD@594ca2a:vdp.c:206-210,1692-1702`; `ref: blastem@930f80483cee:genesis.c:3181-3183,systems.cfg:6-83`; `ref: ares@f14ca4059:ares/md/cpu/cpu.hpp:10`, `instructions.cpp:1309-1320`; `ref: exodus@ec00561:Devices/M68000/Instructions/TAS.h`):
//!   - On `TAS <mem>`, the MC68000 executes a 10-clock Read-Modify-Write cycle holding `/AS` continuously LOW across both the read (`S0–S7`) and write-back (`S12–S19`) phases (§3.1).
//!   - On Mega Drive Model 1 (VA0–VA6), Model 2 (VA1–VA4), `TeraDrive`, and Genesis 3 VA1, the VDP/bus arbiter latches bus cycle direction and generates Work RAM write strobes (`/UWR`, `/LWR`) from `/AS` falling-edge transitions. Because `/AS` never negates between the read and write phases, the write-back cycle **does not commit to memory** (memory remains unmodified!), while the read phase, CCR flags (`N`, `Z` from the read byte, `V = 0`, `C = 0`), and the full **`10(1/1) + EA_read`** duration execute normally. `(An)` is `14(2/1)`. `-(An)` is `16(2/1)`.
//!   - **`TAS Dn`** (data register direct) does NOT perform a bus RMW cycle and **always sets bit 7 of `Dn`** on every Mega Drive revision.
//!   - **Software dependence**: Commercial titles (*Gargoyles*, *Ex-Mutants*) rely on `TAS <mem>` NOT writing bit 7 back to RAM; they break on boards where `TAS` works (such as Majesco Genesis 3 VA2).
//!   - **Mega CD Sub-CPU**: The Mega CD Gate Array supports standard MC68000 RMW cycles; `TAS <mem>` **completes its write-back normally** on the Sub-CPU (`consensus`: `BlastEm` `segacd.c`, ares `MCD`).
//!   - **Board-revision configurability**: The emulator core must expose a bus-level flag (e.g., `rmw_writeback_enabled: bool`, defaulting to `false` on MD1/MD2/G3-VA1 and `true` on Genesis 3 VA2 and Mega CD Sub-CPU). Per-revision TAS edge cases across late ASICs are tracked in [U-0012].
//!
//! ### 7.2 `RESET` Instruction on Mega Drive and Mega CD
//!
//! - **CPU behaviour** (`official`, `MC68000PRM p. 4-156`; `ref: mame@460cd42:m68000-sip.cpp` `reset_ip`; `ref: Moira@67e7a46:MoiraExec_cpp.h:4884-4905`):
//!   - Privileged (`SR.S == 0` → vector 8).
//!   - Asserts external `/RESET` low for **124 CPU clocks** without asserting `/HALT` (`official`, `MC68000UM §5.5`). An external reset that arrives during this pulse is ignored, so an external reset meant to be seen should last at least 132 clocks. Total instruction time: **132(1/0)**.
//!   - `D0–D7`, `A0–A7`, and `SR` are preserved. The PC is **not** left unchanged: the instruction is one word, the next instruction begins at `P + 2`, and there is one program read at `P + 4` (`consensus`: `ref: SingleStepTests/m68000@64b2531:v1/RESET.json.bin` supervisor cases, length 132, pattern `n128 r4`, SR unchanged; precise `ref: Moira@67e7a46`). The trace is 128 idle clocks plus that 4-clock read. The 124-clock figure is the documented pin pulse inside that window, not a second measurement of the idle run.
//! - **Mega Drive peripheral effect (Divergence / Board-dependent)**:
//!   - In **FC1004 / Model 2** (`ref: Nuked-MD@594ca2a:md.c:104-108,142,178`, `fc1004.c:87-89,233,263,310,321,345`), the 68000 `/RESET` pin is wired-AND with the ASIC's `o_reset` output only; the internal VDP, PSG, YM3438, I/O, Arbiter, and TMSS are reset by the separate `i_sres` pin, NOT by the 68000's `o_reset`. Thus executing `RESET` on FC1004 acts as a 132-clock delay with no internal ASIC reset!
//!   - On **Model 1 discrete boards**, external `/VRES` is connected to the cartridge slot (`B27`) and expansion port (`Mega CD`), while `/MRES` resets VDP/YM2612/I/O/Z80 — whether `RESET` resets discrete YM2612/I/O/cartridge hardware on specific MD1 VA revisions is **unverified across all board revisions** (see `New unknowns to file` below). Neither `BlastEm` (`genesis.c` passes `reset_handler = NULL`) nor ares (`ares/md/cpu/cpu.cpp`) resets MD peripherals on the `RESET` instruction.
//! - **Mega CD Sub-CPU**: Executing `RESET` on the Sub-CPU asserts the Sub-CPU `/RESET` pin connected to the Gate Array peripheral reset circuit (resetting CDD/CDC/PCM peripherals for the peripheral-reset window, `single-source` / `consensus` across `BlastEm` `segacd.c` and Sega CD Hardware Manual).
//!
//! ### 7.3 `STOP` Instruction on Mega Drive
//!
//! - `STOP #$2700` (with `I = 7` and `T = 0`) permanently stalls the Mega Drive main 68000 until hardware reset because `/IPL0` is tied high (no Level 7 NMI exists on MD).
//! - `STOP #$2000` (or `#$2300`/`#$2500`) suspends instruction fetches until an unmasked VDP/External interrupt arrives (level 2, 4, or 6 > `I`). While stopped, VDP DMA and Z80 bus requests still obtain the bus via `/BR`/`/BG`/`/BGACK`.
//! - **Emulator caveat**: `ares` erroneously performs a prefetch inside `STOP`; real hardware (FX68K, MAME, Moira, YACHT) does NOT prefetch on `STOP` (§5.3.9).
//!
//! ### 7.4 Unmapped Addresses, Wait States, and Refresh Stealing
//!
//! - **No Bus Error on MD**: Because `/BERR` is tied high (`ref: Nuked-MD@594ca2a:md.c:148`), any 68000 access to an address that never asserts `/DTACK` (e.g., `$A14000` on non-TMSS consoles, `$C00020–$C000FF` VDP lockup range, or VDP access when TMSS lockout is active) stalls the 68000 bus cycle in `S4/S5` **forever** until hardware reset (interrupts cannot be serviced while stalled mid-bus-cycle!).
//! - **Wait states and DRAM refresh**: The CPU accepts a wait of **one clock** per missed `/DTACK` sample (§3.1). Board logic may still insert waits two clocks at a time. Exact MD arbiter wait and refresh rules are [U-0005]. Mega CD sub-CPU contention and IRQ latency are [U-0023].
//!
//! ---
//!
//! [U-0091]: archived source
#![allow(clippy::cast_possible_truncation)]

use core::marker::PhantomData;

use top_bus::observe::DecodeEvent;
use top_bus::{
    Access, Bus, CycleKind, CycleReq, CycleStatus, Finish, InputKind, Limit, Master, ProbeEvent,
    Received, SampleAt, SampleState, Sampled, Size as BusSize, Stop,
};
use top_state::{MemBlock, StateError, Stateful};
use top_time::Time;

use crate::profile::Condition;
use crate::state::{
    Completed, INACTIVE_COND, Position, RunState, SR_MASK, SUPERVISOR, Store, TRACE,
};
use crate::{
    Act, BusErrorTarget, Config, Entry, Exit, FunctionCode, Inputs, Kind, MICRO_OPS, Mc68000,
    Profile, Registers, Scalars, Span, Target, TransferSize, Uop, UopFlags,
};

/// One architectural register a debugger poke may name (§4.1). `Ird`,
/// `Irc` and `Au` are named only so they can be refused.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DebugRegister {
    D(u8),
    A(u8),
    Usp,
    Ssp,
    A7,
    Sr,
    Pc,
    Ird,
    Irc,
    Au,
}

/// Why `debug_validate_registers` refused a poke batch (§4.1).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DebugPokeError {
    /// Non-boundary cut, `InReset`, or PC outside `Boundary` x `Running`.
    Unavailable,
    /// Direct poke to an internal prefetch register.
    Refused,
    /// Out-of-range register index (`D(>=8)` or `A(>=7)`).
    InvalidTarget,
}

#[derive(Clone, Copy)]
pub enum AddrSource {
    Latch,
    Au,
    Target,
    Pin,
}

#[derive(Clone, Copy)]
pub struct RequestTemplate {
    kind: CycleKind,
    size: BusSize,
    fc: [u8; 2],
    addr: AddrSource,
    data_mask: u16,
}

impl RequestTemplate {
    pub(crate) const fn new<A: Copy>(uop: Uop<A>) -> Option<Self> {
        if uop.kind.is_pin() {
            return Some(Self {
                kind: CycleKind::Pin,
                size: BusSize::Byte,
                fc: [0; 2],
                addr: AddrSource::Pin,
                data_mask: u16::MAX,
            });
        }
        let Some(shape) = uop.kind.bus() else {
            return None;
        };
        let fc = match shape.function {
            FunctionCode::CurrentProgram => [2, 6],
            FunctionCode::CurrentData => [1, 5],
            FunctionCode::SupervisorProgram => [6; 2],
            FunctionCode::SupervisorData => [5; 2],
            FunctionCode::Cpu => [7; 2],
        };
        let kind = match uop.kind {
            Kind::Fetch | Kind::SupervisorFetch => CycleKind::Fetch,
            Kind::Iack => CycleKind::Iack,
            Kind::RmwRead => CycleKind::RmwRead,
            Kind::RmwWrite => CycleKind::RmwWrite,
            Kind::Idle
            | Kind::Pin
            | Kind::StopEnter
            | Kind::ReadByte
            | Kind::ReadWord
            | Kind::ReadHigh
            | Kind::ReadLow
            | Kind::WriteByte
            | Kind::WriteWord
            | Kind::WriteHigh
            | Kind::WriteLow
            | Kind::ProgramByte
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
            | Kind::RmwIdle => match shape.direction {
                crate::Direction::Read => CycleKind::Read,
                crate::Direction::Write => CycleKind::Write,
            },
        };
        let size = match shape.size {
            TransferSize::Byte => BusSize::Byte,
            TransferSize::Word => BusSize::Word,
        };

        let addr = if uop.flags.contains(UopFlags::ADDR_AU) {
            AddrSource::Au
        } else if uop.flags.contains(UopFlags::ADDR_T) {
            AddrSource::Target
        } else {
            AddrSource::Latch
        };
        let data_mask = if kind.is_write() {
            match size {
                BusSize::Byte => 0xff,
                _ => 0xffff,
            }
        } else {
            0
        };
        Some(Self {
            kind,
            size,
            fc,
            addr,
            data_mask,
        })
    }
}

// Derived from the sealed micro-program. This table carries only request
// fields that are independent of the current registers and continuation.
pub(crate) static REQUESTS: [Option<RequestTemplate>; MICRO_OPS.len()] = {
    let mut list = [None; MICRO_OPS.len()];
    let mut i = 0;
    while i < list.len() {
        list[i] = RequestTemplate::new(MICRO_OPS[i]);
        i += 1;
    }
    list
};

/// Coverage for request construction and retirement in unobserved Play.
#[cfg(feature = "fold-coverage")]
#[derive(Clone, Copy, Default)]
pub struct CompletionCoverage {
    pub requests: u64,
    pub plain_done: u64,
    pub first_edges: u64,
}

/// One processor of the family, independent of the bus composition.
pub struct Cpu<P: Profile> {
    pub(crate) st: Scalars,
    pub(crate) cfg: Config,
    profile: PhantomData<P>,
    #[cfg(feature = "fold-coverage")]
    folded_starts: u64,
    #[cfg(feature = "fold-coverage")]
    completion_coverage: CompletionCoverage,
}

/// One MC68000.
pub type M68000 = Cpu<Mc68000>;

/// A debugger edit validated against this CPU at the current cut.
/// Keep the candidate private until the board has validated all aliases.
pub struct DebugPrefetchEdit(Scalars);

impl M68000 {
    // These execute directly, without an EA phase. Their first action only
    // stages count, result_reg and result_flags. An outstanding fetch alone
    // is insufficient proof: other actions may already have changed An.
    fn staged_fetch(opcode: u16) -> Option<(u16, u16)> {
        use crate::profile::Tables;
        // Compare decoded forms so register fields and MOVEQ immediates
        // can vary. Only the Dn source forms of MULU and MULS qualify.
        let forms = [0x4e71, 0x7000, 0xc0c0, 0xc1c0].map(Mc68000::decode);
        let index = Mc68000::decode(opcode);
        if !forms.contains(&index) {
            return None;
        }
        let entry = Mc68000::entry(index);
        let [source, destination, execute] = entry.segments;
        if source.len != 0 || destination.len != 0 || entry.select.is_some() || entry.privileged {
            return None;
        }
        let pc = execute.pc(0)?;
        Mc68000::uop(pc).kind.is_fetch().then_some((index, pc))
    }

    fn has_staged_fetch(&self) -> bool {
        let s = &self.st;
        s.run_state == RunState::Running
            && s.retiring
            && !s.exception
            && s.accesses == 0
            && s.completed.is_none()
            && matches!(
                s.pos,
                Position::Start | Position::InCycle | Position::Finish
            )
            && s.ir == s.ird
            && Self::staged_fetch(s.ir) == Some((s.entry, s.upc))
    }

    /// Plan a debugger memory edit before the board writes any storage.
    /// Resolve aliases through `changed` and read untouched boundary bytes
    /// through `peek`. During a first fetch keep untouched bytes as latched.
    ///
    /// # Errors
    /// Returns `Unavailable` for an unreadable boundary window or an
    /// active opcode that cannot reuse the issued cycle.
    pub fn debug_prefetch_edit(
        &self,
        mut changed: impl FnMut(u32) -> Option<u8>,
        mut peek: impl FnMut(u32) -> Option<u8>,
    ) -> Result<Option<DebugPrefetchEdit>, DebugPokeError> {
        let boundary = self.debug_boundary_running_pc();
        // Resolve the opcode even for a non-replaceable instruction. Filtering
        // by eligibility here would let a write silently miss this execution.
        let Some(pc) = boundary.or_else(|| self.debug_instruction_pc()) else {
            return Ok(None);
        };
        if boundary.is_none() && !self.has_staged_fetch() {
            // The original IRC may already be an operand or have shifted
            // into IR. Keep guarding it after the first access. Sequential
            // refills can also have consumed further extension words. Each
            // completed access advances AU by at most one word unless the
            // instruction redirected the fetch stream.
            let advance = self.st.au.wrapping_sub(self.st.instr_pc);
            let bytes = if (4..=4 + 2 * u32::from(self.st.accesses)).contains(&advance) {
                advance
            } else {
                4
            };
            if (0..bytes).any(|i| changed(pc.wrapping_add(i) & 0xff_ffff).is_some()) {
                return Err(DebugPokeError::Unavailable);
            }
            return Ok(None);
        }
        let window = [0, 1, 2, 3].map(|i| pc.wrapping_add(i) & 0xff_ffff);
        let edits = window.map(&mut changed);
        if edits.iter().all(Option::is_none) {
            return Ok(None);
        }
        let [op_hi, op_lo] = self.st.ir.to_be_bytes();
        let [next_hi, next_lo] = self.st.irc.to_be_bytes();
        let mut bytes = [op_hi, op_lo, next_hi, next_lo];
        for (i, edit) in edits.into_iter().enumerate() {
            if let Some(value) = edit {
                bytes[i] = value;
            } else if boundary.is_some() {
                bytes[i] = peek(window[i]).ok_or(DebugPokeError::Unavailable)?;
            }
        }
        let [a, b, c, d] = bytes;
        let opcode = u16::from_be_bytes([a, b]);
        let mut next = Self { ..*self };
        next.debug_refill_prefetch(opcode, u16::from_be_bytes([c, d]));
        if boundary.is_none() {
            next.restage_fetch(opcode)?;
        }
        Ok(Some(DebugPrefetchEdit(next.st)))
    }

    // Work on a private candidate. Even the request comparison must finish
    // before the board writes a byte or updates a peer CPU.
    fn restage_fetch(&mut self, opcode: u16) -> Result<(), DebugPokeError> {
        use crate::profile::Tables;
        let (index, pc) = Self::staged_fetch(opcode).ok_or(DebugPokeError::Unavailable)?;
        let op = *Mc68000::uop(pc);
        if op.flags != Mc68000::uop(self.st.upc).flags {
            return Err(DebugPokeError::Unavailable);
        }
        let request = self.request().ok_or(DebugPokeError::Unavailable)?;
        self.st.entry = index;
        self.st.upc = pc;
        self.st.count = 0;
        self.st.result_reg = None;
        self.st.result_flags = None;
        self.st.cond = self.st.dispatch(op.act, Mc68000::entry(index), op).raw();
        if self.request() != Some(request) {
            return Err(DebugPokeError::Unavailable);
        }
        Ok(())
    }

    /// Install this CPU's validated edit at the same cut, without reissuing
    /// a request or resampling IPL.
    pub fn debug_apply_prefetch_edit(&mut self, edit: &DebugPrefetchEdit) {
        self.st = edit.0;
    }
}

// tablegen: selector
#[derive(Clone, Copy)]
pub enum ResetPulseAction {
    Asserted,
    Fetch,
}

pub(crate) fn reset_pulse_action(act: Act) -> Option<ResetPulseAction> {
    [
        (Act::ResetWaitIdle, ResetPulseAction::Asserted),
        (Act::ResetStep64Pin, ResetPulseAction::Asserted),
        (Act::ResetStep65Fetch, ResetPulseAction::Fetch),
    ]
    .into_iter()
    .find_map(|(key, phase)| (key.raw() == act.raw()).then_some(phase))
}

impl<P: Profile> Cpu<P> {
    /// Clock after a dormant span, without materializing the CPU state.
    /// Uses the same arithmetic and eligibility as `Master::skip_to`.
    #[must_use]
    pub fn skipped_now(&self, edge: u64) -> u64 {
        if self.st.run_state == RunState::Running {
            self.st.now
        } else {
            let period = self.cfg.clock.period.get();
            self.st.now + edge.saturating_sub(self.st.now) / period * period
        }
    }

    /// Delay uncommitted execution for an external bus owner's budget.
    /// The composition must first retire any live bus receipt. A buffered
    /// result keeps its sample edge and resumes at the delayed end.
    pub fn delay_execution(&mut self, clocks: u32) {
        let period = self.cfg.clock.period.get();
        let phase = self.cfg.clock.phase;
        let ticks = u64::from(clocks).checked_mul(period);
        let delayed = |edge: u64| {
            ticks
                .and_then(|n| edge.checked_add(n))
                .unwrap_or_else(|| u64::MAX - (u64::MAX - phase) % period)
        };
        if let Some(result) = &mut self.st.completed {
            result.end = delayed(result.end);
        } else {
            self.st.now = delayed(self.st.now);
        }
    }

    /// Start at a prefilled instruction boundary. The caller supplies an edge on the clock grid.
    #[must_use]
    pub fn from_registers(cfg: Config, regs: Registers, now: u64) -> Self {
        Self {
            st: Scalars::new(regs, now),
            cfg,
            profile: PhantomData,
            #[cfg(feature = "fold-coverage")]
            folded_starts: 0,
            #[cfg(feature = "fold-coverage")]
            completion_coverage: CompletionCoverage::default(),
        }
    }

    /// Number of Pre phases that continued directly to Start in this rig.
    #[cfg(feature = "fold-coverage")]
    #[must_use]
    pub fn folded_starts(&self) -> u64 {
        self.folded_starts
    }

    #[cfg(feature = "fold-coverage")]
    #[must_use]
    pub fn completion_coverage(&self) -> CompletionCoverage {
        self.completion_coverage
    }

    /// Construct the scalar codec's seed for this initial state.
    #[must_use]
    pub fn scalar_seed(regs: Registers, now: u64) -> Scalars {
        Scalars::new(regs, now)
    }

    /// Start with explicit power-on contents and execute the reset sequence.
    #[must_use]
    pub fn power_on(cfg: Config, regs: Registers, now: u64) -> Self {
        let mut cpu = Self::from_registers(cfg, regs, now);
        cpu.enter(P::EXCEPTIONS.reset);
        cpu
    }

    /// Power on with RESET already asserted, before any vector fetch.
    #[must_use]
    pub fn power_on_held(cfg: Config, regs: Registers, now: u64) -> Self {
        let mut cpu = Self::from_registers(cfg, regs, now);
        cpu.st.run_state = RunState::InReset;
        cpu
    }

    #[must_use]
    pub const fn held_in_reset(&self) -> bool {
        matches!(self.st.run_state, RunState::InReset)
    }

    #[must_use]
    pub const fn debug_location(&self, retirement_owed: bool) -> Option<u32> {
        if retirement_owed {
            Some(self.st.instr_pc)
        } else if self.held_in_reset()
            || (self.st.exception && self.st.entry == P::EXCEPTIONS.reset)
        {
            None
        } else {
            Some(self.debug_pc())
        }
    }

    #[must_use]
    pub const fn debug_pc(&self) -> u32 {
        if matches!(self.st.pos, Position::Boundary) {
            self.st.au.wrapping_sub(4)
        } else {
            self.st.instr_pc
        }
    }

    /// Originating opcode of the instruction whose microprogram is active.
    #[must_use]
    pub const fn debug_instruction_pc(&self) -> Option<u32> {
        if self.st.retiring {
            Some(self.st.instr_pc & P::ADDRESS_MASK)
        } else {
            None
        }
    }

    /// True during the asynchronous interrupt microprogram.
    #[must_use]
    pub const fn debug_interrupt_pending(&self) -> bool {
        self.st.exception && self.st.entry == P::EXCEPTIONS.interrupt
    }

    /// The running boundary PC (`au - 4`, 24-bit) when the engine stands
    /// at a prefilled `Boundary` x `Running` cut, for debugger prefetch
    /// re-derivation. Never called during Play.
    #[must_use]
    pub const fn debug_boundary_running_pc(&self) -> Option<u32> {
        if matches!(self.st.pos, Position::Boundary)
            && matches!(self.st.run_state, RunState::Running)
        {
            Some(self.st.au.wrapping_sub(4) & P::ADDRESS_MASK)
        } else {
            None
        }
    }

    /// Advance one CPU clock at a quiescent BRA.S -2 boundary for an
    /// opt-in board shortcut. The caller must attest that the program
    /// window is immutable and wake the CPU before any external change
    /// can go unobserved. Skipping branch bus cycles changes contention.
    pub fn skip_idle_branch_clock(
        &mut self,
        at: u64,
        inputs: &Inputs,
        immutable_branch: impl FnOnce(u32) -> bool,
    ) -> bool {
        let s = &mut self.st;
        if s.now != at
            || s.pos != Position::Boundary
            || s.run_state != RunState::Running
            || s.stop_pending
            || s.retiring
            || s.trace
            || s.sr & TRACE != 0
            || s.pending != 0
            || s.reset_seen != inputs.reset.edge_id
            || inputs.reset.level != 0
            || inputs.ipl.level != 0
            || s.ir != 0x60fe
        {
            return false;
        }
        let Some(next) = at.checked_add(self.cfg.clock.period.get()) else {
            return false;
        };
        let pc = s.au.wrapping_sub(4) & P::ADDRESS_MASK;
        if next == u64::MAX || pc & 1 != 0 || !immutable_branch(pc) {
            return false;
        }
        s.now = next;
        true
    }

    /// Refill the prefetch triple from already-validated words. `au`,
    /// `instr_pc` and every other scalar stay untouched. Debug-only;
    /// never called during Play.
    pub const fn debug_refill_prefetch(&mut self, ir_ird: u16, irc: u16) {
        self.st.ir = ir_ird;
        self.st.ird = ir_ird;
        self.st.irc = irc;
    }

    /// Validate a debugger register-poke batch against the §4.1
    /// admissibility table without changing state. Direct internal
    /// prefetch-register pokes are refused at every position.
    ///
    /// # Errors
    /// `Refused` for `IRD`/`IRC`/`AU`; `InvalidTarget` for out-of-range
    /// register indices (`D(>=8)` or `A(>=7)`); `Unavailable` for a
    /// non-boundary cut, `InReset`, or a PC poke outside `Boundary` x
    /// `Running`.
    pub fn debug_validate_registers(&self, regs: &[DebugRegister]) -> Result<(), DebugPokeError> {
        if regs.iter().any(|r| {
            matches!(
                r,
                DebugRegister::Ird | DebugRegister::Irc | DebugRegister::Au
            )
        }) {
            return Err(DebugPokeError::Refused);
        }
        if regs
            .iter()
            .any(|r| matches!(r, DebugRegister::D(8..) | DebugRegister::A(7..)))
        {
            return Err(DebugPokeError::InvalidTarget);
        }
        let has_pc = regs.contains(&DebugRegister::Pc);
        match (self.st.pos, self.st.run_state) {
            (Position::Boundary, RunState::Running) => Ok(()),
            (Position::Boundary, RunState::Stopped | RunState::Halted) => {
                if has_pc {
                    Err(DebugPokeError::Unavailable)
                } else {
                    Ok(())
                }
            }
            _ => Err(DebugPokeError::Unavailable),
        }
    }

    /// Apply a validated debugger register-poke batch in the pinned
    /// §4.1 order: `D0..D7`, `A0..A6`, `SR` (via `set_sr`, so a supervisor
    /// toggle swaps the stack pointers), `USP`, `SSP`, `A7`, then the PC
    /// refill. `pc_refill` carries the already-validated `(pc, word(pc),
    /// word(pc+2))`; it is applied only when the batch pokes PC. The trace
    /// latch is never rewritten here.
    pub fn debug_apply_registers(
        &mut self,
        regs: &[(DebugRegister, u32)],
        pc_refill: Option<(u32, u16, u16)>,
    ) {
        let s = &mut self.st;
        for (reg, value) in regs {
            match *reg {
                DebugRegister::D(i) if i < 8 => s.d[usize::from(i)] = *value,
                DebugRegister::A(i) if i < 7 => s.a[usize::from(i)] = *value,
                _ => {}
            }
        }
        for (reg, value) in regs {
            if *reg == DebugRegister::Sr {
                s.set_sr(*value as u16);
            }
        }
        for (reg, value) in regs {
            match *reg {
                DebugRegister::Usp => {
                    if s.sr & SUPERVISOR != 0 {
                        s.inactive_sp = *value;
                    } else {
                        s.a[7] = *value;
                    }
                }
                DebugRegister::Ssp => {
                    if s.sr & SUPERVISOR != 0 {
                        s.a[7] = *value;
                    } else {
                        s.inactive_sp = *value;
                    }
                }
                _ => {}
            }
        }
        for (reg, value) in regs {
            if *reg == DebugRegister::A7 {
                s.a[7] = *value;
            }
        }
        if regs.iter().any(|(r, _)| *r == DebugRegister::Pc)
            && let Some((pc, ir_ird, irc)) = pc_refill
        {
            s.au = pc.wrapping_add(4);
            s.instr_pc = pc;
            s.ir = ir_ird;
            s.ird = ir_ird;
            s.irc = irc;
        }
    }

    #[must_use]
    pub fn registers(&self) -> Registers {
        let s = &self.st;
        let (usp, ssp) = if s.sr & SUPERVISOR != 0 {
            (s.inactive_sp, s.a[7])
        } else {
            (s.a[7], s.inactive_sp)
        };
        let [a0, a1, a2, a3, a4, a5, a6, _] = s.a;
        Registers {
            d: s.d,
            a: [a0, a1, a2, a3, a4, a5, a6],
            usp,
            ssp,
            sr: s.sr,
            au: s.au,
            ird: if s.pos == Position::Boundary
                && s.run_state == RunState::Running
                && !s.stop_pending
            {
                s.ir
            } else {
                s.ird
            },
            irc: s.irc,
        }
    }

    /// Exception currently being entered, for a debugger at a canonical cut.
    #[must_use]
    pub const fn exception_vector(&self) -> Option<u8> {
        let s = &self.st;
        if !s.exception || s.entry == P::EXCEPTIONS.interrupt || s.entry == P::EXCEPTIONS.reset {
            return None;
        }
        // An odd access can charge clocks before the first frame action
        // latches its vector. The selected exception entry is already known.
        Some(if s.entry == P::EXCEPTIONS.address_error {
            3
        } else if s.entry == P::EXCEPTIONS.bus_error {
            2
        } else if s.entry == P::EXCEPTIONS.privilege {
            8
        } else if s.entry == P::EXCEPTIONS.trace {
            9
        } else {
            s.vector
        })
    }

    fn entry(&self) -> &'static Entry<P::Act> {
        P::entry(self.st.entry)
    }

    fn allowed(&self, bus: &impl Bus, limit: Limit) -> bool {
        self.now() < limit.until.min(bus.until())
    }

    fn poll(&mut self, ipl: Received) {
        self.st.polled_ipl = ipl;
        let level = ipl.level & 7;
        let mask = ((self.st.sr >> 8) & 7) as u8;
        let nmi = level == 7
            && (ipl.edge_id != self.st.accepted
                || (self.st.mask_raised > ipl.since && self.st.mask_raised > self.st.acknowledged));
        self.st.pending = if level > mask || nmi { level } else { 0 };
    }

    fn accept_interrupt<B: Bus>(&mut self, bus: &mut B, during_stop: bool) {
        let s = &mut self.st;
        s.inl = s.pending;
        s.pending = 0;
        if s.inl == 7 {
            s.accepted = s.polled_ipl.edge_id;
            s.acknowledged = s.now;
        }
        s.frame_pc = if during_stop {
            s.au
        } else {
            s.au.wrapping_sub(4)
        };
        self.enter(P::EXCEPTIONS.interrupt);
        bus.interrupt_accepted(self.st.now, self.st.inl);
        if B::OBSERVED {
            bus.probe(&ProbeEvent::Accept {
                master: self.cfg.master,
                kind: InputKind::Interrupt,
                at: self.st.now,
            });
        }
    }

    fn decide_reset<B: Bus>(&mut self, bus: &mut B, inputs: Inputs, bound: u64) -> bool {
        let reset = inputs.reset;
        if self.st.reset_pulse {
            return false;
        }
        let mut now = self.now();
        if self.st.pos == Position::Finish
            && P::uop(self.st.upc).kind.is_pin()
            && let Some(effect) = self.st.finish_at
        {
            if reset.since >= effect {
                // The routed effect commits before a start on the same edge.
                return false;
            }
            // Unlike bus occupancy, an unapplied pin transaction is revocable.
            now = self.st.now;
        }
        let at = now.max(reset.since);
        if at >= bound {
            return false;
        }
        // Only a capture deferred by the CPU's own pulse is dismissible.
        // A short external pulse at any other stop point is accepted.
        if self.after_reset_pulse()
            && reset.since < at
            && reset.released.is_some_and(|edge| edge <= at)
        {
            bus.dismiss(self.cfg.master, at);
            self.st.reset_seen = reset.edge_id;
        } else {
            let free = bus.abandon(self.cfg.master, at);
            let seq = self.st.seq.wrapping_add(1);
            self.st = Scalars::new(self.registers(), free);
            self.st.seq = seq;
            self.st.reset_seen = reset.edge_id;
            self.st.accepted = inputs.ipl.edge_id;
            self.st.run_state = RunState::InReset;
            bus.interrupt_at(None);
            if B::OBSERVED {
                bus.probe_reset(self.cfg.master, at, free);
            }
        }
        true
    }

    fn after_reset_pulse(&self) -> bool {
        self.st.pos == Position::Pre
            && match P::reset_pulse(P::uop(self.st.upc).act) {
                Some(ResetPulseAction::Fetch) => true,
                Some(ResetPulseAction::Asserted) | None => false,
            }
    }

    fn request(&self) -> Option<CycleReq> {
        let s = &self.st;
        let t = (*P::request(s.upc)?)?;
        let addr = match t.addr {
            AddrSource::Au => s.au & P::ADDRESS_MASK,
            AddrSource::Target => s.target & P::ADDRESS_MASK,
            AddrSource::Latch => s.addr & P::ADDRESS_MASK,
            AddrSource::Pin => crate::RESET_PIN,
        };
        let (data, extra_clocks) = if t.kind == CycleKind::Pin {
            (s.out, Kind::Pin.clocks())
        } else {
            (s.out & u32::from(t.data_mask), P::extra_clocks(s.upc))
        };
        Some(CycleReq {
            master: self.cfg.master,
            seq: s.seq,
            kind: t.kind,
            addr,
            size: t.size,
            data,
            request: Time {
                domain: self.cfg.clock.domain,
                edge: s.now,
            },
            fc: t.fc[usize::from(s.sr & SUPERVISOR != 0)],
            refresh: None,
            extra_clocks,
        })
    }

    fn charge(&mut self, bus: &mut impl Bus, clocks: u16) {
        // A charge can reach the terminal timestamp. A delayed execution
        // must remain resumable on a clock edge (see delay_execution).
        let edges = u64::from(bus.charge(clocks)).saturating_mul(self.cfg.clock.period.get());
        self.st.now = self.st.now.saturating_add(edges);
    }

    fn clear_phase(&mut self) {
        let s = &mut self.st;
        s.pre = Sampled::default();
        s.inside = Sampled::default();
        s.sample_edge_known = false;
        s.grant_at = 0;
        s.finish_at = None;
        s.completed = None;
        s.commit_reg = None;
        s.commit_flags = None;
        s.store = Store::None.raw();
        s.announced = false;
    }

    fn begin(&mut self, entry: u16) {
        self.clear_phase();
        let s = &mut self.st;
        s.entry = entry;
        s.accesses = 0;
        s.run_state = RunState::Running;
        s.result_reg = None;
        s.result_flags = None;
        s.count = 0;
        s.mask = 0;
        s.seg = 0;
        s.temp = 0;
        s.operand = 0;
        s.ea = 0;
        s.target = 0;
        self.segment();
    }

    fn enter(&mut self, entry: u16) {
        self.st.trace = false;
        self.st.exception = true;
        self.st.group0 = [
            P::EXCEPTIONS.reset,
            P::EXCEPTIONS.bus_error,
            P::EXCEPTIONS.address_error,
        ]
        .contains(&entry);
        self.begin(entry);
    }

    fn segment(&mut self) {
        let entry = self.entry();
        while self.st.seg < 2 {
            if let Some(pc) = entry.segments[usize::from(self.st.seg)].pc(0) {
                self.st.upc = pc;
                self.st.pos = Position::Pre;
                return;
            }
            self.st.seg += 1;
        }
        let cond = entry.select.map_or(INACTIVE_COND, |act| {
            P::dispatch(
                &mut self.st,
                act,
                entry,
                Uop {
                    kind: Kind::Idle,
                    flags: UopFlags(0),
                    act,
                },
            )
            .raw()
        });
        self.follow(entry.execute, cond);
    }

    fn follow(&mut self, span: Span, cond: u8) -> Option<Exit> {
        let start = usize::from(span.start);
        let target = P::edges()[start..start + usize::from(span.len)]
            .iter()
            .find(|edge| edge.cond.raw() == cond)
            .map_or(Target::Exit(Exit::Halt), |edge| edge.target);
        match target {
            Target::Pc(pc) => {
                self.st.upc = pc;
                self.st.pos = Position::Pre;
                None
            }
            Target::Exit(exit) => Some(exit),
        }
    }

    fn stack_boundary(&self) -> top_bus::observe::StackBoundary {
        use top_bus::observe::{StackBoundary, StackFlow, StackLevel};
        let s = &self.st;
        let level = StackLevel {
            sp: s.a[7],
            supervisor: s.sr & SUPERVISOR != 0,
        };
        let mut interrupt_frame = None;
        let flow = if s.exception {
            let supervisor = s.frame_sr & SUPERVISOR != 0;
            let sp = if supervisor {
                level.sp.wrapping_add(if s.group0 {
                    P::GROUP0_FRAME_BYTES
                } else {
                    P::FRAME_BYTES
                })
            } else {
                s.inactive_sp
            };
            let return_pc = s.frame_pc & P::ADDRESS_MASK;
            let caller = StackLevel { sp, supervisor };
            if s.entry == P::EXCEPTIONS.interrupt {
                interrupt_frame = Some((return_pc, caller));
                StackFlow::Interrupt
            } else {
                StackFlow::Exception {
                    vector: s.vector,
                    return_pc,
                    caller,
                }
            }
        } else if s.ird & 0xff00 == 0x6100 || s.ird & 0xffc0 == 0x4e80 {
            // BSR and JSR use the same return addresses as branch/control_ea.
            let return_pc = if s.ird & 0xff00 == 0x6100 {
                s.temp
            } else {
                s.instr_pc
                    .wrapping_add(2 + 2 * u32::from(Scalars::ext_count(self.entry().ea)))
            };
            StackFlow::Call {
                return_pc: return_pc & P::ADDRESS_MASK,
                caller: StackLevel {
                    sp: level.sp.wrapping_add(4),
                    ..level
                },
            }
        } else if matches!(s.ird, 0x4e73 | 0x4e75 | 0x4e77) {
            let popped = if s.ird == 0x4e73 && !level.supervisor {
                StackLevel {
                    sp: s.inactive_sp,
                    supervisor: true,
                }
            } else {
                level
            };
            StackFlow::Return { popped }
        } else {
            StackFlow::Ordinary
        };
        StackBoundary {
            at: s.now,
            pc: s.au.wrapping_sub(4) & P::ADDRESS_MASK,
            level,
            flow,
            interrupt_frame,
        }
    }

    fn boundary<B: Bus>(&mut self, bus: &mut B, limit: Limit) {
        let stopped = core::mem::take(&mut self.st.stop_pending);
        if self.st.trace {
            self.st.frame_pc = if stopped {
                self.st.au
            } else {
                self.st.au.wrapping_sub(4)
            };
            self.enter(P::EXCEPTIONS.trace);
            return;
        }
        if self.st.pending != 0 {
            self.accept_interrupt(bus, stopped);
            return;
        }
        let pc = self.st.au.wrapping_sub(4);
        if !self.st.announced {
            self.st.announced = true;
            if B::OBSERVED {
                if B::RULE_REGISTERS && bus.wants_pc_registers(self.cfg.master, pc) {
                    bus.pc_registers(self.registers().sample(Some(pc & P::ADDRESS_MASK)));
                }
                bus.probe(&ProbeEvent::Insn {
                    master: self.cfg.master,
                    pc,
                    at: self.st.now,
                });
                if B::DECODE_EVIDENCE && bus.wants_decode_evidence() {
                    bus.decode_evidence(
                        self.cfg.master,
                        self.st.now,
                        DecodeEvent::M68kOpcode { word: self.st.ir },
                    );
                }
                if B::INSTRUCTION_BYTES {
                    bus.instruction_bytes(pc, &self.st.ir.to_be_bytes());
                }
            }
        }
        if !self.allowed(bus, limit) {
            return;
        }
        let st = &mut self.st;
        st.retiring = true;
        st.instr_pc = pc;
        st.trace = st.sr & TRACE != 0;
        let entry = P::decode(st.ir);
        if st.sr & SUPERVISOR == 0 && P::entry(entry).privileged {
            st.ird = st.ir;
            self.enter(P::EXCEPTIONS.privilege);
        } else {
            self.begin(entry);
        }
    }

    fn fault<B: Bus>(
        &mut self,
        bus: &mut B,
        entry: u16,
        req: CycleReq,
        uop: Uop<P::Act>,
        data: u32,
    ) {
        let s = &mut self.st;
        if entry == P::EXCEPTIONS.halt {
            self.halt(bus);
            return;
        }
        s.fault_addr = if uop.flags.contains(UopFlags::ADDR_T) {
            s.target
        } else if uop.flags.contains(UopFlags::ADDR_AU) {
            s.au
        } else {
            s.addr
        };
        P::capture_fault(s, req, uop, entry == P::EXCEPTIONS.address_error, data);
        self.enter(entry);
    }

    fn halt<B: Bus>(&mut self, bus: &mut B) {
        self.clear_phase();
        self.st.pos = Position::Boundary;
        self.st.run_state = RunState::Halted;
        if B::OBSERVED {
            bus.probe(&ProbeEvent::Accept {
                master: self.cfg.master,
                kind: InputKind::Halted,
                at: self.st.now,
            });
        }
    }

    fn timing(&mut self, timing: top_bus::Timing) {
        let s = &mut self.st;
        s.grant_at = timing.grant;
        s.finish_at = timing.effect;
        if s.inside.state != SampleState::Taken {
            match timing.sample {
                SampleAt::None => {}
                SampleAt::At(edge) => {
                    s.inside.edge = edge;
                    s.inside.state = SampleState::Due;
                    s.sample_edge_known = true;
                }
                SampleAt::Open => s.inside.state = SampleState::Due,
            }
        }
        s.pos = if timing.result_first() {
            Position::Finish
        } else {
            Position::InCycle
        };
    }

    fn sample_due_here(&self) -> bool {
        self.st.inside.state == SampleState::Due && self.st.sample_edge_known
    }

    fn access<B: Bus>(&mut self, bus: &mut B, req: CycleReq, uop: Uop<P::Act>) -> bool {
        match bus.cycle(&req) {
            Access::Posted => false,
            Access::Granted(timing) => {
                let first_receipt = self.st.pos == Position::Start;
                self.timing(timing);
                first_receipt || self.st.pos == Position::Finish || self.sample_due_here()
            }
            Access::Done(cycle) => {
                // Ordinary inline results have no outstanding sample or special
                // pin/IACK work. Commit in the same step as the general path.
                if !B::OBSERVED
                    && !B::COUNT_STEPS
                    && cycle.status == CycleStatus::Ok
                    && cycle.sample == SampleAt::None
                    && !matches!(req.kind, CycleKind::Pin | CycleKind::Iack)
                {
                    #[cfg(feature = "fold-coverage")]
                    {
                        self.completion_coverage.plain_done += 1;
                    }
                    self.st.now = cycle.end;
                    self.st.seq = self.st.seq.wrapping_add(1);
                    self.st.accesses = self.st.accesses.saturating_add(1);
                    self.st.data = cycle.data;
                    self.commit_latches(uop, cycle.data, false);
                    // Unobserved only: `take_result` passes 0 here too.
                    self.advance(bus, 0);
                } else {
                    self.take_result(bus, uop, req, cycle);
                }
                true
            }
        }
    }

    fn finish<B: Bus>(&mut self, bus: &mut B, uop: Uop<P::Act>) -> bool {
        let Some(req) = self.request() else {
            return false;
        };
        let Finish::Done(cycle) = bus.finish(self.cfg.master, self.st.seq) else {
            if self.st.finish_at.is_none() {
                self.st.pos = Position::InCycle;
            }
            return false;
        };
        self.take_result(bus, uop, req, cycle);
        true
    }

    fn take_result<B: Bus>(
        &mut self,
        bus: &mut B,
        uop: Uop<P::Act>,
        req: CycleReq,
        cycle: top_bus::Cycle,
    ) {
        if B::ACCESS_PROBES {
            let event = ProbeEvent::After {
                master: self.cfg.master,
                addr: req.addr,
                size: req.size,
                pc: self.st.retiring.then_some(self.st.instr_pc),
                data: if req.kind.is_write() {
                    req.data
                } else {
                    cycle.data
                },
                kind: req.kind,
                at: cycle.effect,
            };
            if B::ACCESS_PROBE_STATUS {
                bus.completed_probe(event, cycle.status);
            } else {
                bus.probe(&event);
            }
        }
        let result = Completed {
            end: cycle.end,
            effect: cycle.effect,
            data: cycle.data,
            status: cycle.status,
        };
        match cycle.sample {
            SampleAt::At(edge) => {
                debug_assert!(cycle.effect <= edge && self.st.inside.state != SampleState::Taken);
                self.st.completed = Some(result);
                self.st.grant_at = cycle.grant;
                self.st.finish_at = Some(cycle.effect);
                self.st.inside.edge = edge;
                self.st.inside.state = SampleState::Due;
                self.st.sample_edge_known = true;
                self.st.pos = Position::InCycle;
            }
            SampleAt::None => self.complete(bus, uop, req, result),
            SampleAt::Open => unreachable!("a completed cycle has fixed timing"),
        }
    }

    fn complete<B: Bus>(
        &mut self,
        bus: &mut B,
        uop: Uop<P::Act>,
        req: CycleReq,
        result: Completed,
    ) {
        let commit = if B::OBSERVED {
            result.effect.max(self.st.inside.edge)
        } else {
            0
        };
        self.st.now = result.end;
        self.st.seq = self.st.seq.wrapping_add(1);
        if uop.kind.is_iack() && self.st.inl == 7 {
            self.st.acknowledged = result.effect;
        }
        if result.status == CycleStatus::BusError && req.kind != CycleKind::Pin {
            if B::OBSERVED {
                bus.committed(commit);
            }
            // A Pin has no decode and no /BERR (ADR-0007 §7.3 b). Halting on
            // one would leave the pulse mask set and the core unresettable.
            match P::node(self.st.upc).fault.bus_error(&P::EXCEPTIONS) {
                Some(BusErrorTarget::Entry(entry)) => self.fault(bus, entry, req, uop, result.data),
                Some(BusErrorTarget::SpuriousVector24) => {
                    self.st.vector = 24;
                    self.advance(bus, commit);
                }
                None => self.halt(bus),
            }
        } else {
            if req.kind == CycleKind::Pin {
                self.st.reset_pulse = req.data != 0;
            } else {
                self.st.accesses = self.st.accesses.saturating_add(1);
            }
            if B::OBSERVED
                && B::DECODE_EVIDENCE
                && uop.flags.contains(UopFlags::LOAD_IRC)
                && bus.wants_decode_evidence()
            {
                bus.decode_evidence(
                    req.master,
                    commit,
                    DecodeEvent::M68kLoad {
                        seq: req.seq,
                        shift: uop.flags.contains(UopFlags::SHIFT),
                    },
                );
            }
            self.commit(uop, result.data);
            self.advance(bus, commit);
        }
    }

    fn commit(&mut self, uop: Uop<P::Act>, data: u32) {
        let s = &mut self.st;
        if uop.kind.bus().is_some() {
            s.data = data;
        }
        self.commit_latches(uop, data, uop.kind.is_iack());
    }

    fn commit_latches(&mut self, uop: Uop<P::Act>, data: u32, iack: bool) {
        let s = &mut self.st;
        if uop.flags.contains(UopFlags::SHIFT) {
            s.ir = s.irc;
        }
        if uop.flags.contains(UopFlags::LOAD_IRC) {
            s.irc = data as u16;
        }
        if uop.flags.contains(UopFlags::ADV) {
            s.au = if uop.flags.contains(UopFlags::ADDR_T) {
                s.target
            } else {
                s.au
            }
            .wrapping_add(2);
        }
        if iack {
            s.vector = data as u8;
        }
        let store = Store::from_raw(s.store).expect("validated 68000 commit destination");
        match store {
            Store::None => {}
            Store::Operand => s.operand = data,
            Store::OperandHigh => s.operand = data << 16,
            Store::OperandLow => s.operand |= data,
            Store::TargetHigh => s.target = data << 16,
            Store::TargetLow => s.target |= data,
            Store::MovepByte => s.operand = (s.operand << 8) | data,
            Store::MovemWord => s.write_reg(
                (s.mask.trailing_zeros() & 15) as u8,
                crate::alu::sign_word(data as u16),
            ),
            Store::MovemHigh => {
                let reg = (s.mask.trailing_zeros() & 15) as u8;
                s.write_reg(reg, (data << 16) | (s.reg(reg) & 0xffff));
            }
            Store::MovemLow => {
                let reg = (s.mask.trailing_zeros() & 15) as u8;
                s.write_reg(reg, (s.reg(reg) & 0xffff_0000) | data);
            }
            Store::SspLow => s.a[7] = s.operand | data,
        }
        if store.completes_movem_register() {
            s.mask &= s.mask.wrapping_sub(1);
        }
        if let Some(write) = s.commit_reg {
            s.write_reg(write.reg, write.value);
        }
        if let Some(sr) = s.commit_flags {
            s.set_sr(sr);
        }
    }

    // With the first-edge test and the inline-commit call site, LLVM
    // otherwise outlines the `Play` copy: a call per bus cycle.
    #[allow(clippy::inline_always)] // Measured: −0.006 to −0.019 G/s on `full`.
    #[inline(always)]
    fn advance<B: Bus>(&mut self, bus: &mut B, commit: u64) {
        if B::OBSERVED {
            bus.committed(commit);
        }
        let span = P::node(self.st.upc).success;
        self.st.pos = Position::Pre;
        let exit = if ((!B::OBSERVED && !B::COUNT_STEPS) || bus.fold_start())
            && span.len != 0
            && let Some(first) = P::edges().get(usize::from(span.start))
            && first.cond.raw() == self.st.cond
        {
            #[cfg(feature = "fold-coverage")]
            {
                self.completion_coverage.first_edges += 1;
            }
            match first.target {
                Target::Pc(pc) => {
                    self.st.upc = pc;
                    None
                }
                Target::Exit(exit) => Some(exit),
            }
        } else {
            match P::Cond::from_raw(self.st.cond) {
                Some(cond) => self.follow(span, cond.raw()),
                None => Some(Exit::Halt),
            }
        };
        self.clear_phase();
        match exit {
            None => {}
            Some(Exit::Segment) => {
                self.st.seg += 1;
                self.segment();
            }
            Some(Exit::Boundary | Exit::Stop) => {
                let stop = exit.is_some_and(Exit::is_stop);
                if let Some(write) = self.st.result_reg.take() {
                    self.st.write_reg(write.reg, write.value);
                }
                if let Some(sr) = self.st.result_flags.take() {
                    self.st.set_sr(sr);
                }
                self.st.pos = Position::Boundary;
                if B::STACK_BOUNDARIES && self.st.entry != P::EXCEPTIONS.reset {
                    bus.stack_boundary(self.stack_boundary());
                }
                self.st.group0 = false;
                self.st.exception = false;
                self.st.stop_pending = stop;
                let retired = core::mem::take(&mut self.st.retiring);
                if retired {
                    bus.instruction_retired(self.st.now);
                }
                if retired && (B::OBSERVED || self.st.now > bus.boundary_horizon()) {
                    bus.boundary(self.cfg.master, self.st.now, None, commit);
                }
                if self.st.entry == P::EXCEPTIONS.interrupt
                    && (B::OBSERVED || self.st.now > bus.boundary_horizon())
                {
                    bus.boundary(
                        self.cfg.master,
                        self.st.now,
                        Some(self.st.au.wrapping_sub(4)),
                        commit,
                    );
                }
                if stop && !self.st.trace && self.st.pending == 0 {
                    self.st.stop_pending = false;
                    self.st.run_state = RunState::Stopped;
                    if B::OBSERVED {
                        bus.probe(&ProbeEvent::Accept {
                            master: self.cfg.master,
                            kind: InputKind::Dormant,
                            at: self.st.now,
                        });
                    }
                }
            }
            Some(Exit::Halt) => self.halt(bus),
        }
    }

    fn start<B: Bus>(&mut self, bus: &mut B, limit: Limit, uop: Uop<P::Act>) -> Stop {
        let Some(req) = self.request() else {
            let commit = if B::OBSERVED { self.st.now } else { 0 };
            let clocks = P::clocks(self.st.upc, uop);
            // A bus makes at least one clock of any charge.
            if !P::UNTIMED_IDLES || clocks != 0 {
                self.charge(bus, clocks);
            }
            self.commit(uop, 0);
            self.advance(bus, commit);
            return Stop::Bound;
        };
        #[cfg(feature = "fold-coverage")]
        if !B::OBSERVED && !B::COUNT_STEPS {
            self.completion_coverage.requests += 1;
        }
        if req.size == BusSize::Word
            && req.addr & 1 != 0
            && let Some(entry) = P::node(self.st.upc).fault.address_error(&P::EXCEPTIONS)
        {
            // An aborted read has no returned bus value.
            if B::ACCESS_PROBES {
                bus.probe(&ProbeEvent::AddressError {
                    attempted: req,
                    clocks: P::clocks(self.st.upc, uop),
                });
            }
            self.charge(bus, P::clocks(self.st.upc, uop));
            self.fault(bus, entry, req, uop, 0);
            return Stop::Bound;
        }
        if !self.st.announced {
            self.st.announced = true;
            if B::ACCESS_PROBES {
                bus.probe(&ProbeEvent::Before {
                    master: req.master,
                    addr: req.addr,
                    kind: req.kind,
                    at: req.request.edge,
                });
            }
        }
        if (B::ACCESS_PROBES && !self.allowed(bus, limit)) || self.access(bus, req, uop) {
            Stop::Bound
        } else {
            Stop::Blocked
        }
    }

    fn dormant<B: Bus>(&mut self, bus: &mut B, inputs: Inputs, bound: u64) -> bool {
        let s = &mut self.st;
        match s.run_state {
            RunState::Running => true,
            RunState::InReset if inputs.reset.level == 0 => {
                let exit = s.now.max(inputs.reset.released.unwrap_or(0));
                if exit >= bound {
                    return false;
                }
                bus.exit_reset(self.cfg.master, exit);
                s.now = exit;
                s.accepted = inputs.ipl.edge_id;
                s.acknowledged = s.now;
                s.pending = 0;
                s.inl = 0;
                if B::OBSERVED {
                    bus.probe(&ProbeEvent::Accept {
                        master: self.cfg.master,
                        kind: InputKind::Wake,
                        at: exit,
                    });
                }
                self.enter(P::EXCEPTIONS.reset);
                true
            }
            RunState::Stopped => {
                self.poll(inputs.ipl);
                if self.st.pending == 0 {
                    return false;
                }
                self.st.pre = Sampled {
                    state: SampleState::Taken,
                    edge: self.st.now,
                    seen: inputs.ipl,
                };
                self.accept_interrupt(bus, true);
                true
            }
            RunState::Halted | RunState::InReset => false,
        }
    }
}

impl<P: Profile> Cpu<P> {
    /// Run a Play budget with stable inputs. A repeated backward boundary
    /// with the same CPU state and bus stamp can retire whole iterations.
    /// Reads must be side-effect-free while a stamp is available. The stamp
    /// must change across writes and omit periods with variable costs or data.
    pub fn run_polling<B: Bus, T: Copy + Eq>(
        &mut self,
        bus: &mut B,
        inputs: &Inputs,
        limit: Limit,
        stamp: impl Fn(&B, u64) -> Option<T>,
    ) -> Stop {
        debug_assert!(!B::OBSERVED && !B::COUNT_STEPS && limit.steps == u32::MAX);
        self.run_inner::<B, T, true>(bus, inputs, limit, stamp)
    }

    #[allow(clippy::too_many_lines)] // One exhaustive, ordered phase dispatch.
    fn run_inner<B: Bus, T: Copy + Eq, const REPEAT: bool>(
        &mut self,
        bus: &mut B,
        inputs: &Inputs,
        limit: Limit,
        stamp: impl Fn(&B, u64) -> Option<T>,
    ) -> Stop {
        let mut repeat: Option<(Scalars, T)> = None;
        let mut steps = 0..limit.steps;
        while steps.next().is_some() {
            #[cfg(feature = "phase-measurement")]
            let phase_edge = self.now();
            let bound = limit.until.min(bus.until());
            let mut open_refusal = false;
            if inputs.reset.edge_id != self.st.reset_seen {
                let awaiting_grant =
                    self.st.pos == Position::Start && bus.granted(self.cfg.master, self.st.seq);
                if awaiting_grant
                    || (self.st.pos == Position::InCycle
                        && self.st.finish_at.is_none()
                        && self.st.completed.is_none())
                {
                    let uop = *P::uop(self.st.upc);
                    if let Some(req) = self.request() {
                        self.access(bus, req, uop);
                        if awaiting_grant || self.st.finish_at.is_some() {
                            #[cfg(feature = "phase-measurement")]
                            bus.phase_step(phase_edge);
                            if B::COUNT_STEPS {
                                bus.step();
                            }
                            continue; // Take the receipt before qualifying the capture.
                        }
                        open_refusal = !self.sample_due_here();
                    }
                }
                if self.decide_reset(bus, *inputs, bound) {
                    #[cfg(feature = "phase-measurement")]
                    bus.phase_step(phase_edge);
                    if B::COUNT_STEPS {
                        bus.step();
                    }
                    continue;
                }
            }
            let early = self.now() >= bound;
            if early
                && (self.st.pos != Position::Finish
                    || self.st.finish_at.is_none()
                    || inputs.reset.edge_id != self.st.reset_seen)
            {
                break;
            }
            if open_refusal {
                return Stop::Blocked;
            }
            if self.st.run_state != RunState::Running {
                if !self.dormant(bus, *inputs, bound) {
                    return Stop::Dormant;
                }
                #[cfg(feature = "phase-measurement")]
                bus.phase_step(phase_edge);
                if B::COUNT_STEPS {
                    bus.step();
                }
                continue;
            }
            if self.st.pos == Position::Boundary {
                if REPEAT
                    && self.st.au.wrapping_sub(4) <= self.st.instr_pc
                    && self.st.pending == 0
                    && !self.st.trace
                    && !self.st.stop_pending
                    && let Some(token) = stamp(bus, self.st.now)
                {
                    let s = &mut self.st;
                    if let Some((mut head, before)) = repeat
                        && before == token
                        && head.now < s.now
                    {
                        let clocks = s.now - head.now;
                        let sequence = s.seq.wrapping_sub(head.seq);
                        head.now = s.now;
                        head.seq = s.seq;
                        if head == *s {
                            let iterations = (bound - s.now) / clocks;
                            s.now += iterations * clocks;
                            let bytes = iterations.to_le_bytes();
                            let count =
                                u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
                            s.seq = s.seq.wrapping_add(sequence.wrapping_mul(count));
                            if s.now == bound {
                                return Stop::Bound;
                            }
                        }
                    }
                    repeat = Some((*s, token));
                }
                self.boundary(bus, limit);
                #[cfg(feature = "phase-measurement")]
                bus.phase_step(phase_edge);
                if B::COUNT_STEPS {
                    bus.step();
                }
                continue;
            }
            let uop = *P::uop(self.st.upc);
            match self.st.pos {
                Position::Boundary => {}
                Position::Pre | Position::Start => {
                    if self.st.pos == Position::Pre {
                        if uop.flags.contains(UopFlags::LOAD_IRD) {
                            self.st.ird = self.st.ir;
                        }
                        if uop.flags.contains(UopFlags::POLL) {
                            self.poll(inputs.ipl);
                            self.st.pre = Sampled {
                                state: SampleState::Taken,
                                edge: self.st.now,
                                seen: inputs.ipl,
                            };
                        }
                        if uop.flags.contains(UopFlags::INL) && self.st.pending != 0 {
                            self.st.inl = self.st.pending;
                        }
                        // The dispatch consumes operands from IRC, including an
                        // interleaved absolute-long low word on the write phase.
                        // Report the latched stream position; the issuing opcode's
                        // length excludes lookahead into the following instruction.
                        if B::OBSERVED
                            && (B::INSTRUCTION_BYTES || B::DECODE_EVIDENCE)
                            && self.st.retiring
                            && !self.st.exception
                        {
                            let address = self.st.au.wrapping_sub(2);
                            if B::INSTRUCTION_BYTES {
                                bus.instruction_bytes(address, &self.st.irc.to_be_bytes());
                            }
                            if B::DECODE_EVIDENCE && bus.wants_decode_evidence() {
                                bus.decode_evidence(
                                    self.cfg.master,
                                    self.st.now,
                                    DecodeEvent::M68kIrc {
                                        address,
                                        word: self.st.irc,
                                    },
                                );
                            }
                        }
                        let entry = self.entry();
                        self.st.cond = P::dispatch(&mut self.st, uop.act, entry, uop).raw();
                        self.st.pos = Position::Start;
                        // The action neither calls the bus nor moves time. Start has
                        // the same bound and inputs. A pending reset must still
                        // qualify against the new position before taking a receipt.
                        #[cfg(feature = "phase-measurement")]
                        bus.phase_step(phase_edge);
                        if B::COUNT_STEPS {
                            bus.step();
                        }
                        if ((B::OBSERVED || B::COUNT_STEPS) && !bus.fold_start())
                            || inputs.reset.edge_id != self.st.reset_seen
                        {
                            continue;
                        }
                        if steps.next().is_none() {
                            break;
                        }
                        #[cfg(feature = "fold-coverage")]
                        {
                            self.folded_starts += 1;
                        }
                    }
                    if self.start(bus, limit, uop) == Stop::Blocked {
                        return Stop::Blocked;
                    }
                }
                Position::InCycle if !self.sample_due_here() => {
                    if self.request().is_none_or(|req| !self.access(bus, req, uop)) {
                        return Stop::Blocked;
                    }
                }
                Position::InCycle => {
                    self.st.inside.state = SampleState::Taken;
                    self.st.inside.seen = inputs.ipl;
                    if let Some(completed) = self.st.completed
                        && let Some(req) = self.request()
                    {
                        self.complete(bus, uop, req, completed);
                    } else {
                        self.st.pos = Position::Finish;
                    }
                }
                Position::Finish => {
                    if !self.finish(bus, uop) {
                        return if early { Stop::Bound } else { Stop::Blocked };
                    }
                }
            }
            #[cfg(feature = "phase-measurement")]
            bus.phase_step(phase_edge);
            if B::COUNT_STEPS {
                bus.step();
            }
        }
        Stop::Bound
    }
}

impl<P: Profile> Master for Cpu<P> {
    type Inputs = Inputs;

    fn now(&self) -> u64 {
        match self.st.pos {
            Position::InCycle if self.sample_due_here() => self.st.inside.edge,
            Position::InCycle => self.st.grant_at,
            Position::Finish => self.st.finish_at.unwrap_or(self.st.grant_at),
            Position::Boundary | Position::Pre | Position::Start => self.st.now,
        }
    }

    fn run<B: Bus>(&mut self, bus: &mut B, inputs: &Inputs, limit: Limit) -> Stop {
        self.run_inner::<B, (), false>(bus, inputs, limit, |_, _| None)
    }

    fn skip_to(&mut self, edge: u64) {
        if self.st.run_state != RunState::Running {
            let period = self.cfg.clock.period.get();
            let elapsed = edge.saturating_sub(self.st.now);
            self.st.now += elapsed / period * period;
        }
    }
}

impl Stateful for M68000 {
    type Scalars = Scalars;
    type Config = Config;

    const CHUNK: [u8; 4] = *b"M68K";
    const VERSION: u16 = 4;

    fn config(&self) -> &Config {
        &self.cfg
    }
    fn save_scalars(&self, out: &mut Scalars) {
        *out = self.st;
        if !out.has_selected_form() {
            out.clear_inactive_form();
        }
    }
    fn load_scalars(&mut self, src: &Scalars) {
        self.st = *src;
    }

    fn validate(s: &Scalars, cfg: &Config) -> Result<(), StateError> {
        Self::validate_scalars(s, cfg)
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, _f: F) {}
    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, _f: F) {}
}

impl<P: Profile> Cpu<P> {
    /// The checks of `Stateful::validate` that every profile shares.
    pub(crate) fn validate_scalars(s: &Scalars, cfg: &Config) -> Result<(), StateError> {
        let form_valid = if s.has_selected_form() {
            match s.run_state {
                RunState::Running => P::find_entry(s.entry)
                    .and_then(|entry| entry.segments.get(usize::from(s.seg)))
                    .is_some_and(|span| span.step(s.upc).is_some()),
                RunState::Stopped | RunState::Halted | RunState::InReset => false,
            }
        } else {
            (s.entry, s.upc, s.seg, s.cond) == (0, 0, 0, INACTIVE_COND)
        };
        if !form_valid || Store::from_raw(s.store).is_none() || P::Cond::from_raw(s.cond).is_none()
        {
            return Err(StateError::InvalidScalar);
        }
        if s.sr & !SR_MASK != 0
            || s.now % cfg.clock.period.get() != cfg.clock.phase
            || (s.pos == Position::InCycle
                && s.finish_at.is_some()
                && !(s.inside.state == SampleState::Due && s.sample_edge_known))
            || (s.pos == Position::Finish
                && (s.completed.is_some()
                    || s.finish_at.is_none() && s.inside.state != SampleState::Taken
                    || s.inside.state == SampleState::Due
                        && (!s.sample_edge_known
                            || s.finish_at.is_none_or(|effect| effect > s.inside.edge))))
            || s.reset_pulse != Self::in_reset_pulse(s)
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    /// Check the composition's receipt against an already decoded continuation.
    /// `decided` is the reset capture the composition last settled with this
    /// CPU. The CPU records a capture as seen in the step that calls
    /// `abandon` or `dismiss`, where the composition settles it, so the two
    /// agree at every cut.
    /// Returns the CPU's next phase edge for scheduling at the restored cut.
    ///
    /// # Errors
    /// The CPU and board disagree on the request, on who holds its result,
    /// or on the last reset capture they settled.
    pub fn validate_transaction(
        s: &Scalars,
        cfg: Config,
        record: &top_bus::Transaction,
        decided: u64,
    ) -> Result<u64, StateError> {
        use top_bus::RecordPhase;
        if s.reset_seen != decided {
            return Err(StateError::InvalidScalar);
        }
        let cpu = Self {
            st: *s,
            cfg,
            profile: PhantomData,
            #[cfg(feature = "fold-coverage")]
            folded_starts: 0,
            #[cfg(feature = "fold-coverage")]
            completion_coverage: CompletionCoverage::default(),
        };
        let retry = matches!(
            s.pos,
            Position::Start | Position::InCycle | Position::Finish
        );
        let receipt = matches!(s.pos, Position::InCycle | Position::Finish);
        let live = record.phase() != RecordPhase::Idle && !record.is_abandoned();
        if live {
            let req = cpu.request();
            let timing = record.timing();
            if !retry
                || receipt == (record.phase() == RecordPhase::Posted)
                || req.as_ref() != Some(record.req())
                || s.completed.is_some()
                || receipt
                    && (s.grant_at != timing.grant
                        || s.finish_at.is_some() && s.finish_at != timing.effect
                        || s.inside.state == SampleState::Due
                            && s.sample_edge_known
                            && timing.sample != SampleAt::At(s.inside.edge))
            {
                return Err(StateError::InvalidScalar);
            }
        } else if receipt
            && (s.completed.is_none() || !cpu.sample_due_here() || cpu.request().is_none())
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(cpu.now())
    }

    /// Whether the CPU holds the bus lock of a read-modify-write: from the
    /// grant of its `RmwRead` to the grant of its `RmwWrite`. `record` is
    /// its transaction record. A step before its receipt is granted once
    /// the record says so; a receipt with no live record was granted and
    /// retired at once.
    #[must_use]
    pub fn holds_bus_lock(s: &Scalars, record: &top_bus::Transaction) -> bool {
        use top_bus::RecordPhase;
        if s.run_state != RunState::Running || s.pos == Position::Boundary {
            return false;
        }
        let Some(uop) = P::find_uop(s.upc) else {
            return false;
        };
        let granted = if record.phase() != RecordPhase::Idle && !record.is_abandoned() {
            matches!(record.phase(), RecordPhase::Granted | RecordPhase::Effected)
        } else {
            matches!(s.pos, Position::InCycle | Position::Finish)
        };
        let kind = uop.kind;
        if kind.is_rmw_read() {
            granted
        } else if kind.is_rmw_write() {
            !granted
        } else {
            kind.is_rmw_idle()
        }
    }

    /// The positions from the commit of `RESET`'s first `Pin` to the commit
    /// of its second, where the own-pulse mask holds (ADR-0007 §5).
    fn in_reset_pulse(s: &Scalars) -> bool {
        s.run_state == RunState::Running
            && s.pos != Position::Boundary
            && P::find_uop(s.upc).is_some_and(|uop| match P::reset_pulse(uop.act) {
                Some(ResetPulseAction::Asserted) => true,
                Some(ResetPulseAction::Fetch) | None => false,
            })
    }
}

impl crate::Scalars {
    /// Whether the CPU is held in reset, waiting for the release.
    #[must_use]
    pub const fn in_reset(&self) -> bool {
        matches!(self.run_state, RunState::InReset)
    }

    /// Whether the CPU executes instructions. While it does not (after `STOP`,
    /// halted by a double fault, or held in reset) its next step may lie
    /// before the cut: only an input or `skip_to` moves it.
    #[must_use]
    pub const fn is_running(&self) -> bool {
        matches!(self.run_state, RunState::Running)
    }

    /// Restore a resolved address in the File decoder's scratch image.
    pub(crate) fn restore_file_indices(&mut self, entry: u16, pc: u16) {
        self.entry = entry;
        self.upc = pc;
    }
}

#[cfg(test)]
mod tests {
    use core::num::NonZeroU64;

    use top_state::Stateful;
    use top_time::{ClockDef, DomainId, Ratio};

    use super::{Act, M68000, MICRO_OPS, Position};
    use crate::{Config, DECODE, Registers};

    fn fixture() -> (Config, Registers) {
        let cfg = Config {
            master: 0,
            clock: ClockDef {
                domain: DomainId::Md,
                period: NonZeroU64::MIN,
                phase: 0,
                cost: Ratio::IDENTITY,
            },
        };
        let regs = Registers {
            d: [0; 8],
            a: [0; 7],
            usp: 0,
            ssp: 0x8000,
            sr: 0x2700,
            au: 0x1004,
            ird: 0x4e70,
            irc: 0x4e71,
        };
        (cfg, regs)
    }

    #[test]
    fn debug_boundary_pc_and_prefetch_refill() {
        let (cfg, regs) = fixture();
        let mut cpu = M68000::from_registers(cfg, regs, 0);
        assert_eq!(cpu.debug_boundary_running_pc(), Some(0x1000));
        cpu.debug_refill_prefetch(0x7001, 0x60fe);
        let out = cpu.registers();
        assert_eq!(out.ird, 0x7001);
        assert_eq!(out.irc, 0x60fe);
        assert_eq!(out.au, 0x1004, "au untouched by the refill");
        cpu.st.pos = Position::Pre;
        assert_eq!(cpu.debug_boundary_running_pc(), None);
    }

    #[test]
    fn debug_poke_admissibility_table() {
        use crate::engine::{DebugPokeError, DebugRegister};
        use crate::state::RunState;
        let (cfg, regs) = fixture();
        let plain = [DebugRegister::D(0)];
        let pc = [DebugRegister::Pc];
        let internal = [DebugRegister::Ird];
        for pos in [
            Position::Pre,
            Position::Start,
            Position::InCycle,
            Position::Finish,
        ] {
            let mut cpu = M68000::from_registers(cfg, regs, 0);
            cpu.st.pos = pos;
            assert_eq!(
                cpu.debug_validate_registers(&plain),
                Err(DebugPokeError::Unavailable),
                "{pos:?}"
            );
            cpu.st.run_state = RunState::Stopped;
            assert_eq!(
                cpu.debug_validate_registers(&plain),
                Err(DebugPokeError::Unavailable)
            );
        }
        let mut cpu = M68000::from_registers(cfg, regs, 0);
        cpu.st.run_state = RunState::InReset;
        assert_eq!(
            cpu.debug_validate_registers(&plain),
            Err(DebugPokeError::Unavailable)
        );
        assert_eq!(
            cpu.debug_validate_registers(&pc),
            Err(DebugPokeError::Unavailable)
        );
        for state in [RunState::Stopped, RunState::Halted] {
            let mut cpu = M68000::from_registers(cfg, regs, 0);
            cpu.st.run_state = state;
            assert_eq!(cpu.debug_validate_registers(&plain), Ok(()), "{state:?}");
            assert_eq!(
                cpu.debug_validate_registers(&pc),
                Err(DebugPokeError::Unavailable)
            );
            assert_eq!(
                cpu.debug_validate_registers(&internal),
                Err(DebugPokeError::Refused)
            );
        }
        let cpu = M68000::from_registers(cfg, regs, 0);
        assert_eq!(cpu.debug_validate_registers(&plain), Ok(()));
        assert_eq!(cpu.debug_validate_registers(&pc), Ok(()));
        for internal in [DebugRegister::Ird, DebugRegister::Irc, DebugRegister::Au] {
            assert_eq!(
                cpu.debug_validate_registers(&[internal]),
                Err(DebugPokeError::Refused),
                "{internal:?}"
            );
        }
        assert_eq!(
            cpu.debug_validate_registers(&[DebugRegister::D(8)]),
            Err(DebugPokeError::InvalidTarget)
        );
        assert_eq!(
            cpu.debug_validate_registers(&[DebugRegister::A(7)]),
            Err(DebugPokeError::InvalidTarget)
        );
    }

    #[test]
    fn debug_poke_sr_swap_pinned_order_and_pc_refill_wrap() {
        use crate::engine::DebugRegister;
        let (cfg, mut regs) = fixture();
        // Supervisor (SR 0x2700): SSP active = 0x8000, USP = 0.
        regs.usp = 0x1111;
        regs.ssp = 0x8000;
        let mut cpu = M68000::from_registers(cfg, regs, 0);
        // Flip to user mode, poke USP/SSP/A7: SR applies first, so USP
        // names the (post-flip) active slot and A7, applied last, wins it.
        cpu.debug_apply_registers(
            &[
                (DebugRegister::A7, 0x2222),
                (DebugRegister::Usp, 0x3333),
                (DebugRegister::Sr, 0x0700),
                (DebugRegister::Ssp, 0x4444),
            ],
            None,
        );
        let out = cpu.registers();
        assert_eq!(out.sr & 0x2000, 0, "user mode after the flip");
        assert_eq!(out.usp, 0x2222, "A7 last wins the active (user) slot");
        assert_eq!(out.ssp, 0x4444, "SSP names the inactive slot directly");
        // SR masking: bits outside 0xa71f are discarded by set_sr.
        cpu.debug_apply_registers(&[(DebugRegister::Sr, 0xffff)], None);
        let out = cpu.registers();
        assert_eq!(out.sr, 0xa71f);
        assert_eq!(out.ssp, 0x4444, "flip back: SSP value becomes active again");
        assert_eq!(out.usp, 0x2222);
        // PC refill at the 24-bit wrap: au = pc + 4 unmasked.
        cpu.debug_apply_registers(
            &[(DebugRegister::Pc, 0x00ff_fffe)],
            Some((0x00ff_fffe, 0x7001, 0x60fe)),
        );
        assert_eq!(cpu.st.au, 0x0100_0002);
        assert_eq!(cpu.st.instr_pc, 0x00ff_fffe);
        assert_eq!(cpu.registers().ird, 0x7001);
        assert_eq!(cpu.registers().irc, 0x60fe);
        assert_eq!(cpu.debug_boundary_running_pc(), Some(0x00ff_fffe));
        // The trace latch belongs to the just-retired instruction: poking
        // SR.TRACE on or off never rewrites it; the next instruction
        // start re-latches from SR (§4.1).
        cpu.st.trace = true;
        cpu.debug_apply_registers(&[(DebugRegister::Sr, 0x2700)], None);
        assert!(cpu.st.trace, "clearing SR.TRACE must not rewrite the latch");
        cpu.st.trace = false;
        cpu.debug_apply_registers(&[(DebugRegister::Sr, 0x8000 | 0x2700)], None);
        assert!(
            !cpu.st.trace,
            "setting SR.TRACE must not latch retroactively"
        );
        assert_eq!(cpu.registers().sr & 0x8000, 0x8000);
    }

    #[test]
    fn overflowing_delay_stops_on_the_last_wide_clock_edge() {
        let (mut cfg, regs) = fixture();
        cfg.clock.period = NonZeroU64::new(1 << 63).unwrap();
        cfg.clock.phase = 1 << 34;
        let mut cpu = M68000::from_registers(cfg, regs, cfg.clock.phase);
        cpu.delay_execution(2);
        assert_eq!(cpu.st.now, (1 << 63) + cfg.clock.phase);
    }

    #[test]
    fn dormant_span_keeps_clock_phase_and_running_eligibility() {
        use crate::state::RunState;
        use top_bus::Master;
        let (mut cfg, regs) = fixture();
        cfg.clock.period = NonZeroU64::new(21).unwrap();
        cfg.clock.phase = 13;
        for state in [
            RunState::Running,
            RunState::InReset,
            RunState::Stopped,
            RunState::Halted,
        ] {
            let mut cpu = M68000::from_registers(cfg, regs, 13);
            cpu.st.run_state = state;
            for edge in [0, 12, 13, 14, 33, 34, 35, 101, u64::MAX] {
                let expected = cpu.skipped_now(edge);
                cpu.skip_to(edge);
                assert_eq!(cpu.st.now, expected);
                if state == RunState::Running {
                    assert_eq!(cpu.st.now, 13);
                } else {
                    assert_eq!((cpu.st.now - 13) % 21, 0);
                }
            }
        }
    }

    #[test]
    fn request_templates_match_the_micro_program() {
        use super::{CycleKind, FunctionCode, Kind, UopFlags};
        use crate::{Direction, TransferSize};
        use top_bus::{CycleReq, Size};
        use top_time::Time;

        let (mut cfg, regs) = fixture();
        cfg.master = 2;
        cfg.clock.domain = DomainId::Cd;
        let mut cpu = M68000::from_registers(cfg, regs, 267);
        cpu.st.addr = 0xff12_3457;
        cpu.st.au = 0xff23_4568;
        cpu.st.target = 0xff34_5679;
        cpu.st.out = 0xfedc_ba98;
        cpu.st.seq = u32::MAX;

        for (sr, supervisor) in [(0, 0), (crate::state::SUPERVISOR, 4)] {
            cpu.st.sr = sr;
            for (pc, uop) in MICRO_OPS.iter().enumerate() {
                cpu.st.upc = u16::try_from(pc).unwrap();
                let mut expected = CycleReq {
                    master: 2,
                    seq: u32::MAX,
                    request: Time {
                        domain: DomainId::Cd,
                        edge: 267,
                    },
                    ..CycleReq::default()
                };
                if uop.kind.is_pin() {
                    expected.kind = CycleKind::Pin;
                    expected.addr = crate::RESET_PIN;
                    expected.size = Size::Byte;
                    expected.data = 0xfedc_ba98;
                    expected.extra_clocks = Kind::Pin.clocks();
                } else if let Some(shape) = uop.kind.bus() {
                    let write = shape.direction == Direction::Write;
                    expected.kind = match uop.kind {
                        Kind::Fetch | Kind::SupervisorFetch => CycleKind::Fetch,
                        Kind::Iack => CycleKind::Iack,
                        Kind::RmwRead => CycleKind::RmwRead,
                        Kind::RmwWrite => CycleKind::RmwWrite,
                        _ if write => CycleKind::Write,
                        _ => CycleKind::Read,
                    };
                    (expected.size, expected.data) = match shape.size {
                        TransferSize::Byte => (Size::Byte, if write { 0x98 } else { 0 }),
                        TransferSize::Word => (Size::Word, if write { 0xba98 } else { 0 }),
                    };
                    expected.fc = match shape.function {
                        FunctionCode::CurrentProgram => 2 | supervisor,
                        FunctionCode::CurrentData => 1 | supervisor,
                        FunctionCode::SupervisorProgram => 6,
                        FunctionCode::SupervisorData => 5,
                        FunctionCode::Cpu => 7,
                    };
                    expected.addr = if uop.flags.contains(UopFlags::ADDR_AU) {
                        0x23_4568
                    } else if uop.flags.contains(UopFlags::ADDR_T) {
                        0x34_5679
                    } else {
                        0x12_3457
                    };
                } else {
                    assert_eq!(cpu.request(), None, "micro-op {pc}");
                    continue;
                }
                assert_eq!(cpu.request(), Some(expected), "micro-op {pc}");
            }
        }
        cpu.st.upc = u16::MAX;
        assert!(cpu.request().is_none());
    }

    #[test]
    fn a_receipt_belongs_to_one_sequence_number() {
        let (cfg, regs) = fixture();
        let mut cpu = M68000::power_on(cfg, regs, 0);
        // Select the reset microprogram's first vector read. The retry
        // token is the only latch changed after the bus takes the request.
        let span = cpu.entry().segments[2];
        cpu.st.seg = 2;
        cpu.st.upc = (0..span.len)
            .filter_map(|step| span.pc(step))
            .find(|&pc| MICRO_OPS[usize::from(pc)].kind.bus().is_some())
            .unwrap();
        cpu.st.pos = Position::Start;
        let req = cpu.request().unwrap();
        let tx = top_bus::Transaction::posted(req);
        assert!(M68000::validate_transaction(&cpu.st, cfg, &tx, 0).is_ok());
        cpu.st.seq = cpu.st.seq.wrapping_add(1);
        assert!(M68000::validate_transaction(&cpu.st, cfg, &tx, 0).is_err());
    }

    #[test]
    fn a_reset_capture_is_settled_on_both_sides() {
        let (cfg, regs) = fixture();
        let mut cpu = M68000::power_on(cfg, regs, 0);
        let idle = top_bus::Transaction::default();
        assert!(M68000::validate_transaction(&cpu.st, cfg, &idle, 0).is_ok());
        // The board still offers a capture this CPU has already taken.
        cpu.st.reset_seen = 1;
        assert!(M68000::validate_transaction(&cpu.st, cfg, &idle, 0).is_err());
        assert!(M68000::validate_transaction(&cpu.st, cfg, &idle, 1).is_ok());
    }

    #[test]
    fn validate_ties_the_pulse_mask_to_the_reset_pulse() {
        let (cfg, regs) = fixture();
        let boundary = M68000::scalar_seed(regs, 0);
        assert!(M68000::validate(&boundary, &cfg).is_ok());
        let mut masked = boundary;
        masked.reset_pulse = true;
        assert!(M68000::validate(&masked, &cfg).is_err());

        // Mid-pulse: RESET's execute segment, at the first wait idle.
        let mut wait = boundary;
        wait.entry = DECODE[0x4e70];
        wait.seg = 2;
        wait.pos = Position::Pre;
        wait.upc = MICRO_OPS
            .iter()
            .position(|uop| matches!(uop.act, Act::ResetWaitIdle))
            .and_then(|upc| u16::try_from(upc).ok())
            .unwrap();
        assert!(M68000::validate(&wait, &cfg).is_err());
        wait.reset_pulse = true;
        assert!(M68000::validate(&wait, &cfg).is_ok());
    }
}
