---
system: pippin
component: "PowerPC 603 core"
question: "Is there a public per-instruction test vector set for the 32-bit PowerPC user and supervisor instruction sets?"
impact: medium
impact_note: "test plan of the core"
filed_from: "[PowerPC 603 specification](../../crates/top-ppc/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5002 — Instruction test vectors for PowerPC

- **Question** — Is there a public, hardware-captured per-instruction test vector set for the MPC603 32-bit PowerPC user and supervisor instruction sets?
- **Why it matters** — Test plan of `top-ppc` (`C-26`).
- **What the references say** — Surveyed in [ppc-tests.md](../research/pippin/ppc-tests.md) (R-TESTS, #2868). **No** `SingleStepTests`-style MPC603 hardware vector corpus exists. Existing public material covers only subsets:
  - `dingusdev/dingusppc` (`82aa59be4a51`, GPL-3.0): 5,620 integer vectors (110 mnemonics) and 2,054 FP vectors (34 mnemonics), generation provenance unstated (`single-source`).
  - `decaf-emu/libbinrec` (`7323ae794994`, public domain): `ppc750cl.s` self-checking test program validated on PowerPC 750CL (later than 603; `single-source` for 603).
  - `dolphin-emu/hwtests` (`f28077b139ee`, GPL-2.0) and `lioncash/DolphinPPCTests` (`d5b76918bf42`, no licence): targeted 750/Broadway hardware tests.
  - Berkeley TestFloat 3e (`5dc488743ce3`, BSD-3-Clause): IEEE 754 arithmetic/FMA only, no PowerPC `FPSCR` semantics.
  - Microwatt (`0a93a0562b75`, CC-BY-4.0) targets 64-bit Power ISA v3.0B; QEMU `tests/tcg/ppc64/` has no 32-bit `ppc` directory.
  - No public suite covers MPC603 software-loaded TLB misses, `tlbld`/`tlbli`, `MSR[TGPR]`, `IABR`, or plain-603 `fres`/`frsqrte` tables.
- **How it could be settled** — Write our own MPC603 synthetic vector suite from the Motorola manuals for all missing classes listed in `ppc-tests.md`, and run a small self-checking PPC603 test program on real Pippin or 603 Power Macintosh hardware when available.
- **Current implementation choice** — `crates/top-ppc/tests/corpus.rs` already runs DingusPPC CSVs and `ppc750cl.bin` externally from `$TOP_CORPUS_DIR/testroms/ppc` (with explicit 603 exceptions tagged `U-5006`, `U-5009`, `U-5011`, `U-5013`, `U-5014`), supplemented by built-in unit tests in `crates/top-ppc/tests/`.
