---
system: 32x
component: "CPU write to SH-side visibility latency"
question: "On a physical 32X, when does each SH or DMAC first see a 68000/Z80-caused CMD, reset, DREQ or timer reprogramming effect? When does one SH first see an interrupt or DREQ change caused by the other SH's write to H interval, PWM, VDP mode or a FIFO pop? How do both vary with write phase, two writes to the same input, CPU clock phase and board revision? When does an FM write change which side the 32X video device obeys, and what happens to an access issued just after it? When does the 32X device follow a change of Mega Drive raster phase?"
impact: unrated
---
# U-0537 — CPU write to SH-side visibility latency

**Question.** On a physical 32X, when does each SH or DMAC first see a 68000/Z80-caused CMD, reset, DREQ or timer reprogramming effect? When does one SH first see an interrupt or DREQ change caused by the other SH's write to H interval, PWM, VDP mode or a FIFO pop? How do both vary with write phase, two writes to the same input, CPU clock phase and board revision? When does an FM write change which side the 32X video device obeys, and what happens to an access issued just after it? When does the 32X device follow a change of Mega Drive raster phase?

**Evidence.** ares reloads a relative 50-SH-clock countdown for 68000 catch-up and warns about hangs in Brutal attract mode and Chaotix intro/level transitions. Its countdown does not demonstrate a fixed 350-tick hardware grid. No physical latency measurement was found in the references inspected for the design. [ares SH stepping and power](https://github.com/ares-emulator/ares/blob/99a40a48677075c4b6b120ef69c656fe48fbed98/ares/md/m32x/sh7604.cpp#L61-L96)

**Working choice.** Contract B samples 68000/Z80-caused changes (masters 0/1) on an absolute 350-tick grid. Rule B/2 (orchestrator, 2026-12-10) puts a change caused by one SH or its DMAC on the **other** SH's inputs on the same grid. An SH's effect on its own inputs stays direct: mask, clear, H-interval, PWM, VDP and FIFO accesses act on the issuer at the bus effect. Older 32X saves, including B/1, are refused on load before release; there is no automatic legacy-profile selection. DREQ visibility can shift the first eligible DMA transfer. A register read and an interrupt acknowledge can therefore observe different aspects of the same write at different times, on the 68000 path and now on the SH-to-SH path.

**Why 350 for both.** ares checks the other SH after 10 SH clocks when stepping and after up to a 200-clock block when recompiled, and states no maximum skew. Neither figure is a hardware latency. 350 ticks is 50 SH clocks, inside that range and equal to the 68000 rule. A 70-tick peer grid was priced and rejected for now: it nearly doubles the number of points where both SHs must stop and leaves the dedicated Play loop near the result that failed its census. Choice and cost. Revisit on a probe difference in Brutal or Chaotix, a test ROM, or a homebrew report that depends on cross-SH interrupt latency under 50 clocks.

**Video device (rule B/3, orchestrator, 2026-12-10).** Ownership hand-over and the device's raster phase use the same grid. No side gains the device inside a cell; the previous owner keeps it to the boundary unless it issued the write; an access by the gaining side is held and completes at the boundary. A Mega Drive re-phase is adopted by the device at the boundary. Stored data and register readback stay exact. R4 says authorization changes immediately and describes the software hand-over with "wait" language. ares applies the 68000's write directly while the SHs are within their synchronization skew. Neither gives a latency. [Rule and tables](../../crates/top-core/src/x32/input.rs)

**Measurement.** On a named board, sweep a 68000 control write across a common beam reference while an SH timestamps IRQ entry or the first DMA destination write. Include paired set/clear writes, an autonomous timer edge as control, both CPUs, and multiple phases. For the SH-to-SH path, have one SH rewrite H interval or the PWM period while the other timestamps its next interrupt entry, and compare with the writer's own next entry. For the video device, have the 68000 write FM and access a VDP register after a swept number of clocks while an SH writes the frame buffer continuously; record which accesses land, which are lost and any bus stretch. Repeat with the SH as the writer. Sweep an H32/H40 change against an SH loop that samples HBLK. Record distributions, board revision, clocks and test program hash.

**Cartridge Play, 2026-12-12.** The scalar sweep
still observes later cross-CPU changes than the pinned interpreter. Both
are software observations. The first leading sample changes at 7/25/38/37
NOPs for H/COMM/page/FIFO, against the interpreter's 6/9/13/14. **COMM
regressed relative to main.** The first changed sample moved from 15 NOPs
on main to 25 in scalar Play. With ares at 9 NOPs, the gap grew from 6
to 16. The demand-only peer sweep independently covers timed SH fills.
The cause of the displacement across MD waits is open. To separate phase
from cadence, move the MD response by one NOP at a time, keeping both SH
programs fixed, then vary the slave poll period independently. Preserve the
14-clock MD check and forced COMM handoffs until that comparison is available.
