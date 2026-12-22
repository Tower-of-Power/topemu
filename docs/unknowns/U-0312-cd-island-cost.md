---
system: 32xcd
component: "CD scheduling"
question: "What does CD add to the MD island critical path?"
impact: high
impact_note: combined throughput
---
# U-0312 — Incremental CD work on the MD island

**Question.** What is C, the host seconds per emulated second added by the sub-68000 and CD devices to the MD island of 32X CD?

**Why it matters.** Its two-island critical path is at least max(M+C, X).

**Evidence.** R-ADR10 §6 identifies the CD-side work and the lack of a measured C. Cost under the combined table is unknown. Review

**Settlement.** Profile equivalent pinned MD/CD workloads with device and arbitration counters, then measure the combined composition under its actual decode and clock domains. Report M+C and X on the reference host under sustained load.

**Current choice.** Serial Mega CD and 32X CD. No worker qualification follows from the 32X proposal.

## CD-DA streaming follow-up

With the authored drive ROM playing a sustained track and the Sub stopped, the measured median process cost rose from 1.070 to 1.340 CPU seconds per emulated second on the test host. The incremental 0.270 exceeds the design estimate of 0.120 for all CD work. The measurements used one emulated second of warm-up and nine three-second samples with identical sinks. See the workload and dispersion in prior discussion.

Measure how much of the increment comes from clipping MD windows at 44,100 sample edges per second. Compare against sampling the held DAC value on demand, retaining exact fade, mute and seek transitions. Profile the separate data workload at 176,400 byte strobes per second before attempting to batch bytes between observable DMA or decoder reads. Preserve the same output digests and exclusive-cut replay in both measurements.
