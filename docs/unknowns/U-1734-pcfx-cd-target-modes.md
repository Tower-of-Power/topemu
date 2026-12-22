---
system: pcfx
component: "PC-FX CD drive commands"
question: "Which optional commands and mode-list errors does each retail drive revision return, and what are the seek, spin and retry delays?"
impact: high
impact_note: "The Photo CD probe saves and restores mode, and movie reads use sector windows beyond 2048 bytes. Drive timings affect boot and streaming."
filed_from: "[KING specification](../../crates/top-huc6272/src/lib.rs) for #655"
---
# U-1734 — PC-FX CD drive commands

**Question**

Which optional commands and mode-list errors does each retail drive revision return, and what are the seek, spin and retry delays?

**Why it matters**

The Photo CD probe saves and restores mode, and movie reads use sector windows beyond 2048 bytes. Drive timings affect boot and streaming.

**What the references say**

NEC documents mode-dependent data windows and optional diagnostics/verify. Mednafen fixes 2048 bytes and omits several opcodes. PCFXemu reports console boot and cold/warm timing observations, with its mechanism parameters fitted and its self-test probe incomplete. See the numbered evidence and confidence in the [KING specification](../../crates/top-huc6272/src/lib.rs).

**How it could be settled**

Issue the command matrix on multiple drive revisions and discs, capturing every CDB, data byte, status and REQUEST SENSE. Compare pressed, XA-tagged and deliberately bad sectors separately.

**Current implementation choice**

Use the documented windows and the specified baseline for already modeled replies, keeping the omitted or divergent commands and unmeasured timing visible in the header.

The Part A target uses the documented sector windows when software programs
them. The normalized single-disc adapter does not supply an A0 PSEC disc-type
tag, so it starts with the ordinary defaults. The target checks EDC and
applicable P/Q parity and reports bad sectors immediately. Retry scheduling
and recovery from a correctable sector need hardware captures.
