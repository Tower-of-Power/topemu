// SPDX-License-Identifier: MPL-2.0
//! # Z80 flags: documented model, undocumented YF/XF, Q latch and DAA
//!
//! Spec sections 2 and 3. The `Silicon` variants that select the NEC
//! SCF/CCF rule live in `state.rs`.
//! ## 2. Flags — the documented model
//!
//! `F` bit layout (bit 7 → bit 0): `S Z Y H X P/V N C`. This spec names them
//! `SF ZF YF HF XF PF NF CF` following MAME/Sean Young usage; Zilog's manual
//! calls bit 2 "P/V" and leaves bits 5 and 3 unnamed \[A-03].
//!
//! | Flag | Bit | Meaning |
//! |---|---|---|
//! | `SF` | 7 | Sign: copy of bit 7 of the result. |
//! | `ZF` | 6 | Zero: result is zero. |
//! | `YF` | 5 | Undocumented. Usually a copy of bit 5 of "the result" — but *which* value supplies the bit depends on the instruction (§3). |
//! | `HF` | 4 | Half-carry: carry/borrow between bits 3 and 4 of an 8-bit add/subtract; also used by `DAA`. |
//! | `XF` | 3 | Undocumented. As `YF`, with bit 3. |
//! | `PF`/`VF` | 2 | Parity (even parity of the result) for logical/shift/`IN` operations; signed overflow for arithmetic; `IFF2` copy after `LD A,I`/`LD A,R`. Per-instruction meaning is fixed by §3 tables. |
//! | `NF` | 1 | Subtract flag: 1 if the last flag-setting operation was a subtraction (drives `DAA`). |
//! | `CF` | 0 | Carry out of bit 7 (add) / borrow into bit 7 (subtract). |
//!
//! The documented per-instruction flag effects are exactly those in the Zilog
//! manual's instruction descriptions (each instruction lists "Condition Bits
//! Affected"); §3 adds the undocumented `YF`/`XF` behaviour and the exceptions
//! Zilog's summary tables get wrong (Sean Young §7.1). A core that implements
//! §3's operation rules reproduces both.
//!
//! ## 3. Flags — the undocumented completion
//!
//! This section is normative. It synthesises Sean Young ch. 4 and §7.1, the
//! MAME-lineage core as used by GPGX, and ares; where the three disagree the
//! disagreement is called out and carried to §20. `Q` below is the latch of
//! §1.1. Boolean form: `Q=1` iff the immediately preceding instruction
//! modified `F` (ares model: every flag-modifying instruction body sets
//! `Q←1`, every other instruction sets `Q←0`, and `SCF`/`CCF` set `Q←1`;
//! interrupt acceptance and reset clear `Q`; `POP AF` does not set `Q`).
//! Vector form (SST/z80 `q` field): `q` is the 8-bit `F` value the previous
//! instruction wrote, or `0` if it wrote none. The forms agree because a
//! flag-writing predecessor leaves `F` unchanged until `SCF`/`CCF` reads it,
//! so the §3.3 rule can be written directly on the byte latch as
//! `YF/XF ← ((q ⊕ F) | A) & 0x28`; reducing `q` to `q≠0` gives the identical
//! result in all vectors (the only ambiguous case, `q=0` with `F=0`, yields
//! the same bits under both readings, since the preserved X/Y are then 0)
//! \[A-06].
//!
//! ### 3.1 The default rule
//!
//! Unless an instruction is listed in §3.2–§3.6, after the instruction:
//!
//! - `YF` ← bit 5 of the 8-bit result (for 16-bit operations: bit 5 of the
//!   *high* byte of the result, because the operation is performed as two
//!   8-bit halves, low then high — Sean Young §4.6);
//! - `XF` ← bit 3 of the same value.
//!
//! This covers all 8-bit ALU operations (`ADD/ADC/SUB/SBC/AND/XOR/OR/CP` with
//! the §3.2 exception for `CP`), `INC/DEC r`, shifts/rotates, `RLD/RRD`,
//! `DAA`, `NEG`, `CPL` (result = `A`), `IN r,(C)` / `IN (C)` (result = value
//! read), and `LD A,I` / `LD A,R` (result = value loaded) \[A-07].
//!
//! ### 3.2 Instruction-specific YF/XF sources
//!
//! | Instruction family | YF (bit 5) sourced from | XF (bit 3) sourced from | Other flag notes |
//! |---|---|---|---|
//! | `CP r / CP n / CP (HL) / CP (IX+d)` | bit 5 of the *operand* `y` | bit 3 of the *operand* `y` | Compare computes `x−y` for S/Z/H/C/V but copies X/Y from `y`, not from the difference (Sean Young via ares `CP` algorithm; ZEXALL-verified). |
//! | `ADD HL,rr / ADC HL,rr / SBC HL,rr` | bit 5 of high byte of the 16-bit result | bit 3 of high byte | `SF` also from high byte; `ZF` (ADC/SBC only) is 1 iff the *whole 16-bit* result is zero; `ADD HL` preserves SF/ZF/PF entirely. |
//! | `BIT n,r` | bit 5 of `r` (unconditionally, for every `n`) | bit 3 of `r` (unconditionally) | Full BIT rule in §3.4. |
//! | `BIT n,(HL)` | bit 5 of `WZH` (high byte of WZ) | bit 3 of `WZH` | §3.4 rule 2. |
//! | `BIT n,(IX+d)` / `(IY+d)` | bit 5 of high byte of `IX+d` (resp. `IY+d`) | bit 3 of that high byte | §3.4 rule 3. |
//! | Block compare `CPI/CPD` (+repeats) | bit 1 of `n` where `n = A − (HL) − HF` (HF from the compare just performed) | bit 3 of `n` | §3.6. |
//! | Block transfer `LDI/LDD` (+repeats) | bit 1 of `n` where `n = A + data` | bit 3 of `n` | §3.6. |
//! | Block I/O `INI/IND/OUTI/OUTD` (+repeats) | bit 5 of decremented `B` | bit 3 of decremented `B` | Full rule §3.6. SF/ZF likewise from decremented B. |
//! | `SCF` / `CCF` | §3.3 (Q-dependent) | §3.3 | The only Q consumers. |
//! | Everything else that sets flags | §3.1 default | §3.1 default | — |
//! | Instructions documented as "no flags affected" | unchanged | unchanged | Includes all loads except `LD A,I/R`, jumps/calls/returns, stack ops, `EX`, `DI/EI`, `IM`, `NOP`, `HALT`, `INC/DEC rr` (16-bit), `LD SP,HL`, `SET/RES`. Loading F via `POP AF` replaces all 8 bits wholesale. |
//!
//! ### 3.3 SCF / CCF and the Q latch
//!
//! `SCF`: `CF←1`, `NF←0`, `HF←0`. `CCF`: `HF←` old `CF`, `CF←¬` old `CF`,
//! `NF←0`. For both, `SF/ZF/PF` are unchanged, and the undocumented bits obey
//! the Q rule [A-08]:
//!
//! - If `Q=1` (previous instruction modified flags): `YF←0`, `XF←0` first,
//!   then `YF←YF ∨ bit5(A)`, `XF←XF ∨ bit3(A)`. Net effect: `YF=bit5(A)`,
//!   `XF=bit3(A)`.
//! - If `Q=0`: `YF←YF ∨ bit5(A)`, `XF←XF ∨ bit3(A)` (old X/Y preserved,
//!   OR-ed with A's bits).
//!
//! The byte form of the same rule, on the vector latch, is
//! `YF/XF ← ((q ⊕ F) | A) & $28` when `q` is either `0` or the previous `F`.
//! Patrik Rak measured the Q split in 2012 (World of Spectrum thread 41704).
//! David Banks verified it on a Zilog NMOS Z80 and second-sources
//! (<https://github.com/hoglet67/Z80Decoder/wiki/Undocumented-Flags>).
//! ZEXALL's `<daa,cpl,scf,ccf>` CRC was taken on a real Z80 (§21 T-2).
//! Confidence of pattern A on Zilog NMOS: `hw-measured`.
//!
//! **A `DD` or `FD` prefix clears `Q`.** The prefix opcode fetch is, for
//! this latch only, the previous instruction, and its flag mask modifies
//! nothing. `SCF` or `CCF` that consumes the prefix therefore takes the
//! `Q = 0` arm even when the instruction before the prefix wrote flags.
//! Tony Brewer, stardot, 10 April 2026
//! (<https://stardot.org.uk/forums/viewtopic.php?p=481595#p481595>): first
//! seen in Visual Z80 Remix (the visual6502 netlist) and confirmed the same
//! day on a real Zilog CPU. Only `DD` then `SCF` was run on that CPU; `FD`
//! and `CCF` are his explicit assumption from the same opcode flag-mask.
//! Banks recorded the same sentence on the Undocumented Flags page on
//! 9 July 2026. Floh's caveat stands: that netlist may be a Z8400 and
//! differs from production Z80s in other undocumented corners
//! (<https://floooh.github.io/2021/12/06/z80-instruction-timing.html>).
//! Confidence: `hw-measured` for the netlist mechanism and for `DD`+`SCF`
//! on one Zilog CPU (the confirmer is unnamed and published no flag log);
//! `single-source` for `FD` and `CCF` as that assumption. Each further
//! prefix fetch clears `Q` again. After the `SCF`/`CCF` itself, `Q` is set,
//! because those instructions modify flags. The prefix is still not an
//! interrupt boundary (§5.4).
//!
//! The pinned `SingleStepTests` files `dd 37`, `dd 3f`, `fd 37` and `fd 3f`
//! (885 vectors that fail a core which keeps the pre-prefix `Q`) expect
//! this cleared-`Q` result. They agree with the netlist. They are not a
//! second measurement, and they are not exceptions (§21 T-1). A core that
//! preserves `Q` across `DD`/`FD` is wrong for Zilog silicon.
//!
//! **NEC NMOS does not use `Q`.** On `μPD780` / D780C, `SCF`/`CCF` always
//! copy `YF` from bit 5 of `A` and `XF` from bit 3 of `A`, whether or not
//! the previous instruction modified flags (Banks, same page; confirmed by
//! `ZjoyKiLer` on stardot for NEC NMOS, while Zilog NMOS and Zilog CMOS
//! matched each other on the Q rule). A prefix that clears `Q` therefore
//! does not change the NEC result. The older MAME split, `(F|A)&$28` for
//! Zilog/SGS/Sharp and `(F&A)&$28` for NEC (GPGX `z80.c:27-30` at
//! `2499cd3`), is not the measured NEC rule: the AND form is not "always
//! copy from `A`". jgenesis (`c00da91`) preserves X/Y and masks them out
//! of its own tests; that fails both rules. Which Mega Drive board, if
//! any, has an NEC part is §20 D-1 / D-3 and
//! [U-0094].
//! The mandated model for every board whose listed CPU is a Zilog Z08400
//! or Z84C00 is pattern A above. A core must still expose the NEC
//! always-from-`A` rule as a variant, and must not ship the MAME AND
//! formula or jgenesis's preserve-X/Y behaviour as that variant.
//!
//! ### 3.4 BIT flag rules
//!
//! `BIT n,operand` (`n` = 0–7): \[A-09]
//!
//! 1. Register operand `r`: `ZF←(bit n of r = 0)`; `PF←ZF`; `SF←1` iff
//!    `n=7` and the tested bit is 1, else 0 — equivalently `SF` = tested bit
//!    when `n=7`. `YF←bit5(r)`, `XF←bit3(r)` unconditionally, for every
//!    `n` — the tested bit number does not gate the X/Y copy (an earlier
//!    conditional reading, "only when n=5/3 and set", fails most vectors:
//!    the unconditional copy matches every `CB 40–7F` vector).
//!    `HF←1`, `NF←0`, `CF` unchanged.
//! 2. `(HL)` operand: flags as (1) computed from the byte at `(HL)`, **except**
//!    `YF←bit5(WZH)`, `XF←bit3(WZH)` — the high byte of the internal WZ
//!    register at the time of the instruction (Sean Young §4.1; ares
//!    `instructionBIT_o_irr_r` at `instructions.cpp:70-75`; MAME `WZ_H &
//!    (YF|XF)` merge at GPGX `z80.c:1220`). This is the sole reason WZ must be
//!    modelled exactly (§4).
//! 3. `(IX+d)`/`(IY+d)` operand (including `DDCB` BIT): flags as (1) from the
//!    memory byte, except `YF/XF` come from bits 5/3 of the high byte of the
//!    effective address `IX+d` (resp. `IY+d`). Note the DDCB BIT register
//!    field is ignored: all eight encodings are the same instruction.
//!
//! ### 3.5 LD A,I / LD A,R and the NMOS interrupt glitch (P latch)
//!
//! `LD A,I` and `LD A,R` (2 M-cycles, 9 T — one T more than a plain register
//! load, §9): `SF/ZF/YF/XF` from the loaded value, `HF←0`, `NF←0`, `CF`
//! unchanged, `PF←IFF2`. Additionally [A-10]:
//!
//! - The instruction sets the `P` latch. On **NMOS** silicon, if a maskable
//!   or non-maskable interrupt is accepted immediately after this instruction
//!   (i.e. while `P` is set), `PF` is cleared in the process — the copied
//!   `IFF2` value is lost. On **CMOS** silicon this does not happen.
//! - ares models exactly this (`P = (mosfet == NMOS)` in
//!   `instructionLD_r_r2`, and `if(P) PF=0` on interrupt acceptance in
//!   `irq()`/`nmi()` at `z80.cpp:84,101`), with NMOS as its default. The
//!   GPGX/MAME TODO (`z80.c:39-42`) records the same glitch and that its core
//!   assumes a Zilog NMOS model. Spec default: NMOS behaviour ON (Mega Drive
//!   baseline, §20 D-3); the `LD A,I/R` + interrupt race is the observable.
//!
//! ### 3.6 Block instructions — complete flag rules
//!
//! Single-step forms (`LDI, LDD, CPI, CPD, INI, IND, OUTI, OUTD`) and their
//! repeating forms share flag behaviour; repeats differ only in the `PC−=2`
//! re-execution and the repeat-only X/Y correction noted below. In all cases
//! `BC` (or `B` for I/O block ops) is decremented *as part of* the
//! instruction before the `PF/VF` test \[A-11].
//!
//! Memory transfer `LDI/LDD` (`ED A0/A8`), repeats `LDIR/LDDR` (`ED B0/B8`):
//!
//! - Copy `(HL)→(DE)`; `HL` and `DE` post-inc/dec; `BC←BC−1`.
//! - `PF/VF ← (BC ≠ 0)` after decrement. `HF←0`, `NF←0`.
//! - `YF←bit1(A+data)`, `XF←bit3(A+data)` where `data` is the byte copied.
//! - `SF, ZF, CF` unchanged. (Zilog's summary table wrongly marks SF/ZF
//!   undefined — Sean Young §7.1.)
//!
//! Memory compare `CPI/CPD` (`ED A1/A9`), repeats `CPIR/CPDR` (`ED B1/B9`):
//!
//! - Compare `A` with `(HL)` as if `CP (HL)`: that fixes `SF, ZF, HF` (and
//!   `NF←1`). Then with `n = A − (HL) − HF`: `YF←bit1(n)`, `XF←bit3(n)`.
//! - `HL` post-inc/dec; `BC←BC−1`; `PF/VF ← (BC ≠ 0)`. `CF` unchanged.
//! - Repeats continue while `BC≠0 ∧ ZF=0` (i.e. no match yet).
//!
//! I/O block `INI/IND` (`ED A2/AA`), `INIR/INDR` (`ED B2/BA`);
//! `OUTI/OUTD` (`ED A3/AB`), `OTIR/OTDR` (`ED B3/BB`):
//!
//! - Port address is the full 16-bit `BC` **as it stands at the I/O cycle**,
//!   and the decrement order differs by direction (SST/z80 `ports` arrays,
//!   every block-I/O vector; three independent core lineages agree):
//!   IN-forms (`INI/IND/INIR/INDR`) emit `BC` **before** `B` is decremented
//!   (the input transfer happens first, then `B−−`); OUT-forms
//!   (`OUTI/OUTD/OTIR/OTDR`) read `(HL)` first, then decrement `B`, then emit
//!   the **post-decrement** `BC`. Note: Sean Young §4.4 states this order the
//!   other way round. That sentence is an erratum in the document — the
//!   vectors and the ares, MAME-lineage (GPGX) and jgenesis cores all
//!   implement IN-before / OUT-after — but ZEXALL does not test I/O
//!   instructions, so no hardware-derived suite arbitrates; treat the
//!   core+vector agreement as `consensus` and cover it with T-3 item 7.
//! - After the transfer, with `B` the *decremented* value: `SF←bit7(B)`,
//!   `ZF←(B=0)`, `YF←bit5(B)`, `XF←bit3(B)`.
//! - `NF←bit7(data)` where `data` is the byte transferred.
//! - Let `k` be: for OUT-forms, `L_after + data` (`L_after` = `L` after the
//!   HL inc/dec); for `INI/INIR`, `data + ((C+1) & 0xFF)`; for `IND/INDR`,
//!   `data + ((C−1) & 0xFF)`. Then `CF←HF←(k > 255)`, and
//!   `PF←parity((k & 7) ⊕ B)`.
//! - **Repeat-only correction** (repeating forms `INIR/INDR/OTIR/OTDR`, when
//!   the repeat is taken; `parity(x)` below means the even-parity bit of `x`:
//!   1 when `x` has an even number of 1-bits, matching the PF convention):
//!   `PF` and `HF` are adjusted as a function of `CF`, `NF` and the
//!   decremented `B`. If `CF∧NF`: `PF` becomes 1 exactly when the `PF` value
//!   from the transfer step equals `parity((B−1)&7)`, else 0; and
//!   `HF←1` iff `(B&0xF)=0`. If `CF∧¬NF`: `PF` becomes 1 exactly when the
//!   transfer-step `PF` equals `parity((B+1)&7)`, else 0; and `HF←1` iff
//!   `(B&0xF)=0xF`. If `¬CF`: `PF` becomes 1 exactly when the transfer-step
//!   `PF` equals `parity(B&7)`, else 0 (`HF` keeps the transfer-step value,
//!   i.e. `HF=CF=0`). On the same taken repeat, `YF/XF` are then taken from
//!   the repeat `PC` value — `YF←bit13(PC)`, `XF←bit11(PC)`, i.e. bits 5/3
//!   of the high byte of the already-decremented PC (§4) — **overriding**
//!   the B-sourced `YF/XF` above; `SF/ZF` still come from decremented `B`.
//!   This baroque step is ZEXALL/SST-observable and must not be simplified
//!   away.
//! - Repeats continue while `B≠0`.
//!
//! The PC-sourced `YF/XF` override on a taken repeat applies to **all**
//! repeating block forms, `LDIR/LDDR/CPIR/CPDR` included: on any iteration
//! that repeats, `YF←bit13(PC)`, `XF←bit11(PC)` of the decremented PC
//! replace the per-family X/Y values above (which still apply to
//! single-step forms and to the final, non-repeating iteration).
//!
//! Interrupts are accepted between iterations of a repeating block
//! instruction (each iteration is a full instruction execution ending with
//! `PC−=2` when repeating) \[A-12]. A bus-cycle core therefore executes one
//! iteration, offers the interrupt boundary, and only then re-fetches.
//!
//! ### 3.7 Remaining flag specifics
//!
//! - `ADC HL,rr / SBC HL,rr`: performed as two 8-bit halves; flags from the
//!   high half per §3.2, `ZF` from the full 16-bit result, `NF←0` (ADC) /
//!   `1` (SBC). `ADD HL,rr` and `ADD IX/IY,rr` set only `HF, YF, XF, NF←0,
//!   CF` (from the high half) and preserve `SF, ZF, PF`.
//! - `INC r / DEC r`: `PF/VF` = overflow (`INC`: result `$80`; `DEC`: result
//!   `$7F`); `CF` preserved. `INC/DEC (HL)/(IX+d)` likewise. 16-bit
//!   `INC/DEC rr` affect no flags.
//! - `DAA`: §3.8. Every input of `A`, `NF`, `HF` and `CF` has one correction.
//! - Shifts/rotates (`CB` group, `RLCA/RRCA/RLA/RRA`, `RLD/RRD`): `PF` =
//!   parity of result (except the accumulator fast rotates `RLCA` etc.,
//!   which leave `PF/SF/ZF` unchanged and set only `CF, HF←0, NF←0, YF, XF`
//!   from `A`).
//! - `IN r,(C)` / `IN (C)`: `HF←0` (some Zilog printings wrongly imply HF
//!   follows the result — Sean Young §7.1), `NF←0`, `CF` unchanged,
//!   `SF/ZF/YF/XF/PF(parity)` from the value read. `IN (C)` (`ED 70`)
//!   discards the value but sets flags identically.
//! - `OUT (C),0` (`ED 71`) — undocumented: outputs `$00` on NMOS silicon,
//!   `$FF` on CMOS silicon \[A-13]. (Sean Young §3.4 says "outs the value 0"
//!   without the variant split; MAME TODO at GPGX `z80.c:41-42` and ares'
//!   executing code at `instructions.cpp:565-567` agree on NMOS=`$00`,
//!   CMOS=`$FF`. Note ares' header comment at `z80.hpp:20-21` states the
//!   mapping the other way round — the *code* and MAME agree, the comment is
//!   wrong; see §20 D-4.) MD default: NMOS (`$00`).
//!
//! ### 3.8 DAA
//!
//! Sean Young, *The Undocumented Z80 Documented* v0.91 (18 September 2005),
//! §4.7, tables found by Stefano Donati (Ramsoft). The tests use `A`, `CF`,
//! `HF` and `NF` before the correction. An earlier v0.3 row that limited one
//! `$06` case to low nibbles 0–3 is not this table. Nibble tests are on the
//! original `A`, not on `A` after an 8-bit wrap of `+$06`.
//!
//! Add the diff when `NF = 0`. Subtract it, modulo 256, when `NF = 1`.
//! `*` means the input does not matter. The rows are disjoint and cover
//! every `A`.
//!
//! | `CF` | high nibble | `HF` | low nibble | diff |
//! |---|---|---|---|---|
//! | 0 | 0–9 | 0 | 0–9 | `$00` |
//! | 0 | 0–9 | 1 | 0–9 | `$06` |
//! | 0 | 0–8 | * | A–F | `$06` |
//! | 0 | A–F | 0 | 0–9 | `$60` |
//! | 1 | * | 0 | 0–9 | `$60` |
//! | 1 | * | 1 | 0–9 | `$66` |
//! | 1 | * | * | A–F | `$66` |
//! | 0 | 9–F | * | A–F | `$66` |
//! | 0 | A–F | 1 | 0–9 | `$66` |
//!
//! `CF` after `DAA` does not depend on `NF` or `HF`, and it is not the carry
//! out of the add or subtract. Incoming `CF = 1` stays 1 even when adding
//! `$60` to a small `A` produces no ALU carry (`A = $00`, `NF = 0`, `HF = 0`,
//! `CF = 1` → result `$60`, `CF` stays 1). The same `CF` table applies when
//! `NF = 1`: `A = $A0`, `CF = 0`, `HF = 0`, `NF = 1` subtracts `$60` and
//! yields `$40` with `CF = 1`.
//!
//! | `CF` before | high nibble | low nibble | `CF` after |
//! |---|---|---|---|
//! | 0 | 0–9 | 0–9 | 0 |
//! | 0 | 0–8 | A–F | 0 |
//! | 0 | 9–F | A–F | 1 |
//! | 0 | A–F | 0–9 | 1 |
//! | 1 | * | * | 1 |
//!
//! | `NF` | `HF` before | low nibble | `HF` after |
//! |---|---|---|---|
//! | 0 | * | 0–9 | 0 |
//! | 0 | * | A–F | 1 |
//! | 1 | 0 | * | 0 |
//! | 1 | 1 | 6–F | 0 |
//! | 1 | 1 | 0–5 | 1 |
//!
//! Equivalently: if `NF = 0`, `HF` afterwards is 1 exactly when the low
//! nibble was A–F. If `NF = 1`, `HF` afterwards is 1 exactly when incoming
//! `HF` was 1 and the low nibble was 0–5.
//!
//! `SF`, `YF` and `XF` are bits 7, 5 and 3 of the result. `ZF` is 1 when the
//! result is 0. `NF` is unchanged. `PF` is the even parity of the result
//! (Zilog's DAA description; Young §4.7 does not restate `PF`).
//!
//! Confidence: the three tables are Ramsoft's, published by Young
//! (`consensus` as the standard description of those measurements). ZEXALL's
//! `<daa,cpl,scf,ccf>` CRC on a real Z80 (`hw-measured`) covers the flag path
//! that test generates, not all 2048 combinations of `A` and `NF`/`HF`/`CF`.
//! The pinned `DAA` vector files pass this table; that agreement is
//! `single-source` with the generator. No exception row: nothing in those
//! files is known to contradict the table.
//!
//! [U-0094]: archived source
use crate::{
    Silicon, Z80,
    operands::{hi, lo, pair},
};

pub(super) const C: u8 = 0x01;
pub(super) const N: u8 = 0x02;
pub(super) const PV: u8 = 0x04;
pub(super) const X: u8 = 0x08;
pub(super) const H: u8 = 0x10;
pub(super) const Y: u8 = 0x20;
pub(super) const Z: u8 = 0x40;
pub(super) const S: u8 = 0x80;
pub(super) const XY: u8 = X | Y;

// tablegen: selector
#[derive(Clone, Copy, Debug)]
pub(super) enum ByteAlu {
    Add,
    Adc,
    Sub,
    Sbc,
    And,
    Xor,
    Or,
    Cp,
}

// tablegen: selector
#[derive(Clone, Copy, Debug)]
pub(super) enum WordAlu {
    Add,
    Adc,
    Sbc,
}

// tablegen: selector
#[derive(Clone, Copy, Debug)]
pub(super) enum Rotate {
    Rlc,
    Rrc,
    Rl,
    Rr,
    Sla,
    Sra,
    Sll,
    Srl,
}

// tablegen: selector
#[derive(Clone, Copy, Debug)]
pub(super) enum Cb {
    Rotate(Rotate),
    Bit,
    Res,
    Set,
}

pub(super) const fn flag(test: bool, mask: u8) -> u8 {
    if test { mask } else { 0 }
}

pub(super) const fn szxy(value: u8) -> u8 {
    (value & (S | XY)) | flag(value == 0, Z)
}

pub(super) const fn parity(value: u8) -> bool {
    value.count_ones() % 2 == 0
}

pub(super) const fn szp(value: u8) -> u8 {
    szxy(value) | flag(parity(value), PV)
}

fn arithmetic(left: u8, right: u8, carry: u8, sub: bool) -> (u8, u8) {
    let (first, c1) = if sub {
        left.overflowing_sub(right)
    } else {
        left.overflowing_add(right)
    };
    let (value, c2) = if sub {
        first.overflowing_sub(carry)
    } else {
        first.overflowing_add(carry)
    };
    let same_sign = (left ^ right) & S == 0;
    let overflow = same_sign != sub && (left ^ value) & S != 0;
    let flags = szxy(value)
        | ((left ^ right ^ value) & H)
        | flag(c1 || c2, C)
        | flag(overflow, PV)
        | flag(sub, N);
    (value, flags)
}

impl Z80 {
    pub(super) fn set_flags(&mut self, flags: u8) {
        self.st.regs.f = flags;
        self.st.regs.q = flags;
    }

    pub(super) fn alu_byte(&mut self, op: ByteAlu, right: u8) {
        let a = self.st.regs.a;
        let c = self.st.regs.f & C;
        let (value, flags) = match op {
            ByteAlu::Add => arithmetic(a, right, 0, false),
            ByteAlu::Adc => arithmetic(a, right, c, false),
            ByteAlu::Sub | ByteAlu::Cp => arithmetic(a, right, 0, true),
            ByteAlu::Sbc => arithmetic(a, right, c, true),
            ByteAlu::And => (a & right, szp(a & right) | H),
            ByteAlu::Xor => (a ^ right, szp(a ^ right)),
            ByteAlu::Or => (a | right, szp(a | right)),
        };
        if op.is_cp() {
            self.set_flags((flags & !XY) | (right & XY));
        } else {
            self.st.regs.a = value;
            self.set_flags(flags);
        }
    }

    pub(super) fn neg(&mut self) {
        let (value, flags) = arithmetic(0, self.st.regs.a, 0, true);
        self.st.regs.a = value;
        self.set_flags(flags);
    }

    pub(super) fn inc_dec_byte(&mut self, byte: u8, dec: bool) -> u8 {
        let (value, flags) = arithmetic(byte, 1, 0, dec);
        self.set_flags((self.st.regs.f & C) | (flags & !C));
        value
    }

    pub(super) fn word_low(&mut self, op: WordAlu) {
        let old = self.index_or_hl();
        let operand = self.reg_pair(self.pair_field(), false);
        let carry = flag(!op.is_add(), self.st.regs.f & C);
        let (low, flags) = arithmetic(lo(old), lo(operand), carry, op.is_sbc());
        self.st.word = pair(flags & C, low);
        self.st.regs.wz = old.wrapping_add(1);
    }

    pub(super) fn word_high(&mut self, op: WordAlu) {
        let old = self.index_or_hl();
        let operand = self.reg_pair(self.pair_field(), false);
        let (high, flags) = arithmetic(hi(old), hi(operand), hi(self.st.word), op.is_sbc());
        let value = pair(high, lo(self.st.word));
        self.set_index_or_hl(value);
        self.set_flags(if op.is_add() {
            (self.st.regs.f & (S | Z | PV)) | (flags & (H | XY | C))
        } else {
            (flags & !Z) | flag(value == 0, Z)
        });
    }

    pub(super) fn daa(&mut self) {
        let a = self.st.regs.a;
        let f = self.st.regs.f;
        // §3.8 selects both corrections from the original accumulator.
        let low = a & 0x0f;
        let carry = f & C != 0 || a > 0x99;
        let adjust = flag(f & H != 0 || low > 9, 0x06) | flag(carry, 0x60);
        let (value, half_carry) = if f & N == 0 {
            (a.wrapping_add(adjust), low > 9)
        } else {
            (a.wrapping_sub(adjust), f & H != 0 && low < 6)
        };
        self.st.regs.a = value;
        self.set_flags(szp(value) | (f & N) | flag(half_carry, H) | flag(carry, C));
    }

    pub(super) fn carry_flags(&mut self, complement: bool) {
        let r = &self.st.regs;
        let c = r.f & C;
        let xy = match self.cfg.silicon {
            Silicon::Nmos | Silicon::Cmos => ((r.q ^ r.f) | r.a) & XY,
            Silicon::NecNmos => r.a & XY,
        };
        self.set_flags((r.f & (S | Z | PV)) | xy | if complement { (c << 4) | (c ^ C) } else { C });
    }

    fn rotate_value(&self, op: Rotate, value: u8) -> (u8, u8) {
        let c = self.st.regs.f & C;
        match op {
            Rotate::Rlc => (value.rotate_left(1), value >> 7),
            Rotate::Rrc => (value.rotate_right(1), value & C),
            Rotate::Rl => ((value << 1) | c, value >> 7),
            Rotate::Rr => ((value >> 1) | (c << 7), value & C),
            Rotate::Sla => (value << 1, value >> 7),
            Rotate::Sra => ((value >> 1) | (value & S), value & C),
            Rotate::Sll => ((value << 1) | 1, value >> 7),
            Rotate::Srl => (value >> 1, value & C),
        }
    }

    pub(super) fn rotate_a(&mut self, op: Rotate) {
        let (value, carry) = self.rotate_value(op, self.st.regs.a);
        self.st.regs.a = value;
        self.set_flags((self.st.regs.f & (S | Z | PV)) | (value & XY) | carry);
    }

    pub(super) fn cb(&mut self, op: Cb, value: u8, memory: bool) -> u8 {
        let bit = 1 << self.y();
        match op {
            Cb::Rotate(rot) => {
                let (value, carry) = self.rotate_value(rot, value);
                self.set_flags(szp(value) | carry);
                value
            }
            Cb::Bit => {
                let xy = if memory { hi(self.st.regs.wz) } else { value } & XY;
                let checked = value & bit;
                self.set_flags(
                    (self.st.regs.f & C) | H | xy | (checked & S) | flag(checked == 0, Z | PV),
                );
                value
            }
            Cb::Res => value & !bit,
            Cb::Set => value | bit,
        }
    }

    pub(super) fn rotate_digits(&mut self, left: bool) {
        let a = self.st.regs.a;
        let memory = self.st.byte;
        let (a_low, replaced) = if left {
            (memory >> 4, (memory << 4) | (a & 15))
        } else {
            (memory & 15, ((a & 15) << 4) | (memory >> 4))
        };
        let value = (a & 0xf0) | a_low;
        self.st.regs.a = value;
        self.st.byte = replaced;
        self.st.regs.wz = self.st.regs.hl.wrapping_add(1);
        self.set_flags(szp(value) | (self.st.regs.f & C));
    }
}

impl ByteAlu {
    pub(crate) const fn is_cp(self) -> bool {
        match self {
            ByteAlu::Cp => true,
            ByteAlu::Add
            | ByteAlu::Adc
            | ByteAlu::Sub
            | ByteAlu::Sbc
            | ByteAlu::And
            | ByteAlu::Xor
            | ByteAlu::Or => false,
        }
    }
}

impl WordAlu {
    pub(crate) const fn is_add(self) -> bool {
        match self {
            WordAlu::Add => true,
            WordAlu::Adc | WordAlu::Sbc => false,
        }
    }

    pub(crate) const fn is_sbc(self) -> bool {
        match self {
            WordAlu::Sbc => true,
            WordAlu::Add | WordAlu::Adc => false,
        }
    }
}

impl Cb {
    pub(crate) const fn is_bit(self) -> bool {
        match self {
            Cb::Bit => true,
            Cb::Rotate(_) | Cb::Res | Cb::Set => false,
        }
    }
}
