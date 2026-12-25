<!-- SPDX-License-Identifier: MPL-2.0 -->
# PowerPC 32-bit instruction test material survey (R-TESTS, #2868)

- **Date:** 2026-12-25
- **Issue:** #2868 (plan ticket `R-TESTS`, feeds `C-26` in `crates/top-ppc`)
- **Unknown:** [U-5002](../../unknowns/U-5002-ppc603-instruction-test-vectors.md)
- **Scope:** Public instruction test vector sets and self-checking test
  programs applicable to 32-bit PowerPC (MPC603): licences, covered
  instructions, provenance (real hardware vs. emulator/generator), and gaps
  that TopEmu must write itself.

## 1. Current state in `crates/top-ppc`

Before surveying external suites, checking the repository shows `C-26` is
already partially implemented:

- [`crates/top-ppc/tests/corpus.rs`](../../../crates/top-ppc/tests/corpus.rs)
  already has an ignored external-corpus harness reading
  `$TOP_CORPUS_DIR/testroms/ppc`:
  - `ppcinttests.csv` (5,620 vectors, DingusPPC `82aa59be4a51`)
  - `ppcfloattests.csv` (2,054 vectors, DingusPPC `82aa59be4a51`)
  - `ppc750cl.bin` (assembled from `decaf-emu/libbinrec` `7323ae794994`
    via [`tools/ppc750cl_image.py`](../../../tools/ppc750cl_image.py))
- Built-in repository unit tests (not requiring external media) already exist
  in `crates/top-ppc/tests/`: `encodings.rs` (2 tests), `float.rs` (16),
  `simplified.rs` (7), and `cpu/` (`integer.rs` 13, `manual.rs` 19,
  `parts.rs` 8, `translation.rs` 10, `debug.rs` 6, `state.rs` 3,
  `timing.rs` 3).

None of these external suites covers **MPC603-specific** hardware behaviour
such as software-loaded TLB misses, `tlbld`/`tlbli`, `MSR[TGPR]`, `IABR`, or
603-specific `fres`/`frsqrte` estimate tables.

## 2. Survey of public test material

| Suite / source | Pinned ref | Licence | Target CPU | Coverage | Result provenance | Usability for TopEmu |
|---|---|---|---|---|---|---|
| **SingleStepTests** (`ProcessorTests`) | n/a | MIT | 6502, 65C02, 65816, 68000, 8088, SPC700, SM83, etc. | **No PowerPC** | Hardware-captured JSON vectors | Not applicable — no PowerPC set exists (verified 2026-12-25) |
| **DingusPPC CSVs** (`cpu/ppc/test/ppcinttests.csv`, `ppcfloattests.csv`) | `dingusdev/dingusppc@82aa59be4a51` | GPL-3.0 | 32-bit PowerPC (user ALU/FPU) | **Int:** 5,620 vectors, 110 mnemonics (`add*`, `subf*`, `mul*`, `div*`, `neg*`, logical, `cmp*`, `cntlzw`, `extsb/h`, `slw/srw/sraw*`, `rlwimi/rlwinm`). **Float:** 2,054 vectors, 34 mnemonics (`fadd*`, `fsub*`, `fmul*`, `fdiv*`, `fmadd*`, `fmsub*`, `fnmadd*`, `fnmsub*`, `fcmpu/o`). | **Unstated** (`genppctests.py` converts `ppcinttest.txt` / `ppcfloattest.txt`; no header states hardware vs. emulator origin). Confidence: `single-source` | Already wired in `corpus.rs` (external `$TOP_CORPUS_DIR`, never committed). Note 3 known divergences in `corpus.rs` (`U-5009` divides, `U-5014` wide `fmadds`) |
| **libbinrec `ppc750cl.s`** (`etc/ppc/ppc750cl.s`) | `decaf-emu/libbinrec@7323ae794994` | Public domain ("No copyright is claimed on this file") | PowerPC 750CL (with optional `TEST_PAIRED_SINGLE=0`) | Self-checking 23,502-line asm covering ALU, CR/XER, shifts/rotates, string/multiple (`lswi/x`, `stswi/x`), `mcrxr`, `mtfsb*`, FPU rounding/FPSCR/NaN/`fctiw[z]`/`fres`/`frsqrte`, traps, `sc` | Validated by author on **PowerPC 750CL** (later than 603; not MPC603 hardware). Confidence: `single-source` for 603 | Already wired in `corpus.rs` (external). Differences from 603 recorded as explicit exceptions (`U-5006`, `U-5011`, `U-5013`, `U-5014`) |
| **dolphin-emu/hwtests** (`cputest/`) | `f28077b139ee` | GPL-2.0 | Gekko / Broadway (750-derived, GameCube/Wii) | 13 focused C++ tests: `cr`, `fctiw`, `fctiwz`, `fprf`, `frsp`, `load`, `mtspr`, `nan`, `ni`, `pairedmove`, `reciprocal`, `rlw`, `srawix` (requires `devkitPPC` + `libogc`, reports over TCP 16784) | Designed to run on **real Wii/GameCube hardware** (750-class, not 603). Confidence: `hw-measured` only where a named hardware log is archived | Good **oracle/reference check** for common 32-bit FPU/CR/shift/`NI`-mode edge cases; paired-single and Broadway specifics excluded. Do not commit GPL-2.0 test source |
| **lioncash/DolphinPPCTests** | `d5b76918bf42` | **None stated** (all rights reserved by default) | Broadway / Wii (750-class) | `ConditionRegister.cpp` (104 lines), `FloatingPoint.cpp` (949 lines, incl. `FPRF`), `Integer.cpp` (1,028 lines, incl. `XER[OV]`) + archived console log `binary/instruction_tests_console.txt` | **Real Wii console log** included in repo (`instruction_tests_console.txt`), 750-class | Useful as a **black-box comparison** locally (`binary/` output vs. interpreter) for common user-mode integer/FP/CR edge cases; **do not commit** or copy code/tables (no licence) |
| **Microwatt `tests/`** | `antonblanchard/microwatt@0a93a0562b75` | CC-BY-4.0 (IBM Corp.) | OpenPOWER / Power ISA v3.0B (64-bit little/big-endian) | 1,000 numbered test binaries (`1.bin`..`1000.bin`) + register dumps (`1.out`..`1000.out`) | Expected outputs from Microwatt/POWER simulator (64-bit ISA v3.0B, not 32-bit 603) | **Low fit for MPC603**: 64-bit register dumps, Power ISA v3.0 instructions and exception model differ; would require heavy filtering |
| **QEMU `tests/tcg/ppc64/`** | `qemu/qemu@096b0687e608` | GPL-2.0 (repo) | PowerPC64 (`ppc64` / `ppc64le`; no `tests/tcg/ppc` dir exists) | Small targeted tests: `mffsce.c`, `mtfsf.c`, `signal_save_restore_xer.c`, plus POWER8/POWER10/VSX/BCD tests | QEMU Linux-user regression tests | **Low fit**: no 32-bit `ppc` directory; most tests target POWER8/10 or VSX/Linux signals |
| **Berkeley TestFloat 3e** | `ucb-bar/berkeley-testfloat-3@5dc488743ce3` | BSD-3-Clause (UC Berkeley) | Format-level IEEE 754 (not PowerPC ISA) | Exhaustive edge-class generators for binary32/binary64 add, sub, mul, div, **FMA**, sqrt, conversions, comparisons, all rounding modes | Mathematical IEEE 754 specification reference (SoftFloat 3e exact model) | **Best fit for `top-softfloat` (`F-6`)**: permissive licence, covers exact FMA and all IEEE rounding modes; does **not** test PowerPC `FPSCR[FPRF]`, `FX`/`OX`/`UX`, `FI`/`FR`, `NI` mode, or `fres`/`frsqrte` |
| **RISU** (`risuorg/risu`, `joevt/risu`) | n/a | GPL-3.0 (`risuorg`), EPL-1.0 (`joevt`) | Random instruction sequence tester (host/guest lockstep) | User-space random instruction streams (requires running on real PPC hardware or a reference emulator) | Lockstep comparison against a chosen master | Useful **method** (black-box fuzzing against a real 603 Power Mac / Pippin or QEMU/DingusPPC) if we build a harness, not a static vector set |

## 3. Gaps: what is NOT covered by any public suite

Across the entire survey, **no public MPC603 hardware-captured vector set
exists**. Even combining DingusPPC CSVs + `ppc750cl.bin` + Dolphin hardware
tests leaves these classes untested against any external corpus:

### 3.1 User-mode instructions absent from DingusPPC CSVs

- **Rotate:** `rlwnm`, `rlwnm.`
- **Loads and stores:** `lbz*`, `lhz*`, `lha*`, `lwz*`, `stb*`, `sth*`, `stw*`,
  byte-reversed (`lhbrx`, `lwbrx`, `sthbrx`, `stwbrx`), multiple (`lmw`,
  `stmw`), string (`lswi`, `lswx`, `stswi`, `stswx`), reservations (`lwarx`,
  `stwcx.`) — partial coverage exists in `ppc750cl.bin` and our `cpu/*.rs`
  unit tests, but not as exhaustive edge-case vectors.
- **Branches:** `b`, `ba`, `bl`, `bla`, `bc*`, `bclr*`, `bcctr*` (all `BO`/`BI`
  combinations, `CTR` decrement edge cases, link register updates).
- **Condition register & system:** `crand`, `crandc`, `creqv`, `crnand`, `crnor`,
  `cror`, `crorc`, `crxor`, `mcrf`, `mcrxr`, `mfcr`, `mtcrf`, `tw`, `twi`,
  `sc`.
- **Floating-point non-arithmetic:** `fmr*`, `fneg*`, `fabs*`, `fnabs*`,
  `frsp*`, `fsel*`, `fctiw*`, `fctiwz*`, `fres*`, `frsqrte*`, `mffs*`,
  `mtfsf*`, `mtfsfi*`, `mtfsb0*`, `mtfsb1*`, `mcrfs`, and all FP loads/stores
  (`lfs*`, `lfd*`, `stfs*`, `stfd*`, `stfiwx`).
- **Cache & ordering:** `dcbz`, `dcbi`, `dcbf`, `dcbst`, `dcbt`, `dcbtst`,
  `icbi`, `sync`, `isync`, `eieio`, `eciwx`, `ecowx`.

### 3.2 Supervisor and MPC603-specific behaviour (no external corpus at all)

- **MMU / BAT / segment registers:** real-mode vs. translated transitions,
  4 IBAT + 4 DBAT overlap/precedence, `SR0..15` (`T=1` direct-store, `Ks`/`Kp`,
  `N` no-execute).
- **603 software-loaded TLB:** ITLB miss (`0x1000`), DTLB load miss (`0x1100`),
  DTLB store miss (`0x1200`), `DMISS`/`DCMP`/`IMISS`/`ICMP`/`HASH1`/`HASH2`/
  `RPA` population, LRU way replacement (`U-5003`), `MSR[TGPR]` GPR0–3 shadow
  swap, `tlbld`/`tlbli`/`tlbie`/`tlbsync`, and `tlbia` raising illegal
  instruction (`U-5004`).
- **Exceptions and priorities:** simultaneous exception priority matrix,
  `SRR0`/`SRR1` per vector, `MSR[IP]` prefix switching, `MSR[RI]`/`MSR[ME]`,
  `rfi`, `DEC` bit-0 transition via tick and `mtspr`, `TBL`/`TBU` split
  reads/writes, `SMI`, `IABR` (`0x1300`), `MSR[SE]`/`MSR[BE]` trace (`0x0D00`).
- **MPC603 silicon specifics (open unknowns):**
  - `PVR` revision field (`U-5001`)
  - Reserved instruction bits (`U-5006`)
  - `rfi` / `MSR` reserved bits (`U-5007`)
  - Undefined divide results (`U-5009`)
  - Page-crossing stores (`U-5010`)
  - Upper halves after `mffs`/`fctiw[z]` (`U-5011`)
  - Non-IEEE `NI` mode behaviour (`U-5012`)
  - `fres` and `frsqrte` lookup tables on plain MPC603 vs. 603e/750 (`U-5013`)
  - Wide-operand single-precision products (`U-5014`)
  - Operand-dependent multiply cycle counts (`U-5015`)

## 4. Recommendation for `C-26`

1. **Keep the existing external-corpus runner** (`crates/top-ppc/tests/corpus.rs`)
   for `ppcinttests.csv`, `ppcfloattests.csv`, and `ppc750cl.bin` under
   `$TOP_CORPUS_DIR/testroms/ppc`. Because `ppcinttests.csv` and
   `ppcfloattests.csv` have unstated origin and `ppc750cl.bin` targets a
   750CL, keep every exception row tagged with its `U-50xx` id.
2. **Use Berkeley TestFloat 3e (BSD-3-Clause) strictly for `top-softfloat`
   (`F-6`)**, not for PowerPC-specific `FPSCR` bits — that cleanly separates
   IEEE 754 arithmetic correctness from PowerPC flag/rounding glue.
3. **Optionally run `dolphin-emu/hwtests` (`cputest/`) and `DolphinPPCTests`
   only as local black-box comparison tools** (never vendored into the repo)
   to cross-check `FPRF`, `frsp`, `fctiw[z]`, `srawi`, `rlw*`, `NI` mode, and
   `XER[OV]` edge cases, remembering that 750/Broadway differs from plain 603
   on `fres`/`frsqrte`, `PVR`, and certain undefined results.
4. **Author our own MIT/MPL-2.0 synthetic vector suite inside
   `crates/top-ppc/tests/`** derived directly from the Motorola manuals
   (*MPCFPE32B/AD* and *MPC603e/EC603e UM* Appendix C) covering the missing
   classes listed in Section 3:
   - `rlwnm`/`rlwnm.` mask wraparound and `SH = 0..31`
   - All `BO`/`BI` branch encodings and `CTR`/`LR` interactions
   - All 8 CR logical ops, `mcrf`, `mcrxr`, `mfcr`, `mtcrf` (partial/multi-bit masks)
   - Load/store alignment, byte-reversal, update-with-fault (`rA` unchanged),
     `lmw`/`stmw` and `lswi`/`lswx`/`stswi`/`stswx` edge cases (zero length,
     overlapping base register, partial-access restart), `lwarx`/`stwcx.`
   - Complete `FPSCR` matrix (`FPRF`, `FX`, `FEX`, `VX*`, `OX`, `UX`, `ZX`,
     `XX`, `FR`, `FI`, `RN`, `NI`, `mtfsf`/`mtfsfi`/`mtfsb0`/`mtfsb1`/`mcrfs`)
   - MPC603 TLB/MMU state machine (`tlbld`, `tlbli`, `tlbie`, `tlbsync`,
     `tlbia` illegal, `TGPR` swap, `DMISS`/`DCMP`/`IMISS`/`ICMP`/`HASH1`/
     `HASH2`/`RPA`, `C`-bit store fault)
   - Full exception priority matrix and `DEC`/`TB`/`IABR`/trace edge cases.
5. **If real MPC603 hardware becomes available** (e.g. an Apple Pippin or a
   603/603e Power Macintosh), write a small RISU-style or standalone
   self-checking PPC603 test binary to settle `U-5003`, `U-5006`, `U-5007`,
   `U-5009`, `U-5011`, `U-5012`, `U-5013`, and `U-5014` as `hw-measured`.

## References

- \[R1] `dingusdev/dingusppc`, commit `82aa59be4a51fd1c891925433d8afe2f6477fb49`,
  `cpu/ppc/test/` (`genppctests.py`, `ppctests.cpp`, `ppcinttests.csv`,
  `ppcfloattests.csv`), GPL-3.0.
- \[R2] `decaf-emu/libbinrec`, commit `7323ae794994`, `etc/ppc/ppc750cl.s`,
  public domain / no copyright claimed.
- \[R3] `dolphin-emu/hwtests`, commit `f28077b139eec18967f60db6ce1e15b182dfeac0`,
  `cputest/`, GPL-2.0, <https://github.com/dolphin-emu/hwtests>.
- \[R4] `lioncash/DolphinPPCTests`, commit
  `d5b76918bf42741a2efa44adaef4956553974325`, no licence specified,
  <https://github.com/lioncash/DolphinPPCTests>.
- \[R5] `antonblanchard/microwatt`, commit
  `0a93a0562b752b9b7fad30fad94106a0478bd6ef`, `tests/`, CC-BY-4.0,
  <https://github.com/antonblanchard/microwatt>.
- \[R6] `qemu/qemu`, commit `096b0687e608d8b29fb16768af27c46bb4a44da1`,
  `tests/tcg/ppc64/`, GPL-2.0, <https://github.com/qemu/qemu>.
- \[R7] `ucb-bar/berkeley-testfloat-3`, commit
  `5dc488743ce3a2a39eb405a061e6b3696a945ac8`, BSD-3-Clause,
  <https://github.com/ucb-bar/berkeley-testfloat-3>.
- \[R8] `SingleStepTests/ProcessorTests`, verified 2026-12-25 (no PowerPC
  coverage), <https://github.com/SingleStepTests/ProcessorTests>.
- \[R9] `risuorg/risu` (GPL-3.0) and `joevt/risu` (EPL-1.0),
  <https://github.com/risuorg/risu>.
