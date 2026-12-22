---
system: pcfx
component: "KING SCSI bus timing"
question: "How long does selection take and at which boundary are phase match, ATN and ACK release sampled?"
impact: medium
impact_note: "PIO timeout recovery and cancellation of long video reads depend on forward progress between phases."
filed_from: "[KING specification](../../crates/top-huc6272/src/lib.rs) for #655"
---
# U-1732 — KING SCSI bus timing

**Question**

How long does selection take and at which boundary are phase match, ATN and ACK release sampled?

**Why it matters**

PIO timeout recovery and cancellation of long video reads depend on forward progress between phases.

**What the references say**

The NEC command manual requires accepting data to a block boundary when aborting READ. Mednafen changes phase when ATN is seen between byte handshakes. PCFXemu reports a real selection capture and separate footage-based latency fits, but the latter do not determine exact bus edges. See the numbered evidence and confidence in the [KING specification](../../crates/top-huc6272/src/lib.rs).

**How it could be settled**

Capture SEL/BSY/ATN/REQ/ACK and phase lines for idle selection, selection while playing, abort during a sector, and reset in each active phase.

**Current implementation choice**

Implement the documented handshake and track the reference's immediate latches separately from unmeasured electrical delays.
