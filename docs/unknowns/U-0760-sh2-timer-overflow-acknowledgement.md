---
system: 32x
component: "SH timer overflow"
question: "Which keyed zero writes acknowledge interval and watchdog overflow without a prior status read?"
impact: medium
impact_note: retail interrupt handler
---
# U-0760 — SH7604 overflow acknowledgement without a status read

**Question.** On a 32X, can a keyed zero clear WTCSR.OVF without a preceding read in interval mode, both when stopping and when continuing to count? Does a pending WTCSR.OVF survive an unread zero in watchdog mode, and does clearing the separate RSTCSR.WOVF require a read?

**Why it matters.** Star Wars Arcade stops and rearms the interval timer in the slave SH interrupt handler. If OVF stays set, the handler keeps running and the display initialization command stalls.

**Evidence and current choice.** Hitachi requires a read followed by a zero write for each flag (official). The pinned ares interpreter and recompiler both accept the interval writes without a read (single-source, black-box). Tower follows those two observations for interval mode and the documented sequence for watchdog mode. The retail program supplies independent compatibility evidence. [Register contract and sources](../../crates/top-sh7604/src/peripherals.rs)

**Hardware capture.** On each SH, mask interrupts and preseed WTCNT near wrap. Run fresh interval trials with no acknowledgement, a keyed stop (A518), and a keyed continue (A538). Sample WTCSR after the write and before another wrap. Repeat with a prior status read as a positive control. To isolate WTCSR.OVF in watchdog mode, first set it in interval mode, stop with OVF=1, and select watchdog mode while preserving OVF. Compare a no-clear control with a keyed zero before reading WTCSR. In a separate trial select watchdog mode with RSTE=0, allow expiry, and try A500 at FFFFFE82 with and without a preceding read of RSTCSR at FFFFFE83. Read back both status registers, keeping the WOVF and OVF observations distinct. Record the board revision, SH role, control word, raw readbacks and completion marker.
