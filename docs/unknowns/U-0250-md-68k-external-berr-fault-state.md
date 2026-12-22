---
system: md
component: "MC68000 external BERR"
question: "Which state survives a BERR on each later transfer?"
impact: medium
impact_note: partially completed instructions
---
# U-0250 — External BERR on a later instruction transfer

**Question and impact.** Which PC, IRD, SSW, CCR and register writes are visible at each external BERR sample during a partially completed transfer, particularly MOVEM and exception entry? A debugger or bus-error handler can see the successful prefix, including intermediate register values.

**Evidence.** The [Group 0 spec](../../crates/top-m68000/src/lib.rs) compares FX and SST at odd-address faults. SST at 64b2531 has no externally injected BERR vectors. FX at 0602ee4 has separate address-error and synchronized BERR detection (fx68k.sv lines 505–550) and shares their exception entry. FQ verified BERR on the first word of MOVE.W and both words of MOVE.L, and individual transfers in two-register predecrement and postincrement MOVEM.L, including the trailing read. Those cases are single-source model evidence. The exhaustive later-transfer silicon map remains unknown.

**Settlement.** Drive BERR instead of DTACK on a numbered transfer of an otherwise aligned instruction. First sweep the two words of long loads/stores, middle and final MOVEM beats, extension fetches and handler vector reads in the HDL. Repeat on a named 68000 board with a programmable bus responder. Record the successful write prefix, frame and visible registers, and record HALT for a second fault in Group 0.

**Specification choice.** Preserve completed transfers, capture the actual fault address and FC, and use vector 2. Apply only the measured PC and commit rules to their specified access. Track the missing evidence alongside [U-0088](U-0088-md-68k-address-error-fault-state.md).
