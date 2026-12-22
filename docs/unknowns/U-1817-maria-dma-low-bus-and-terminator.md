---
system: a7800
component: "MARIA low-address DMA and DL terminators"
question: "Which low or mirrored I/O addresses can MARIA read reliably, and which tag bits and bus strobes matter at a terminating or truncated DL header?"
impact: low
impact_note: "Mapper and I/O side effects can expose extra reads in pathological display lists."
filed_from: "[MARIA specification](../../crates/top-maria/src/lib.rs) (issue #572)"
---
# U-1817 — MARIA low-address DMA and DL terminators

**Question** — Which low or mirrored I/O addresses can MARIA read reliably, and which tag bits and bus strobes matter at a terminating or truncated DL header?

**Why it matters** — Mapper and I/O side effects can expose extra reads in pathological display lists.

**What the references say** — Numbered references are in the [MARIA specification](../../crates/top-maria/src/lib.rs). A7800 returns zero for raw reads below `$20` and uses the masked second byte for the end predicate. js7800 routes low DMA addresses through a bus with timing costs. TailChao reports unstable readings at several I/O addresses \[3], \[5], \[6]. The period guide gives the usual zero second byte and the early gate trace reads the low pointer byte before the tag \[1], \[11].

**How it could be settled** — Probe the raw low ranges, mirrors and RAM with a distinguishable bus value. Use all four terminator aliases and capture addresses when the object budget stops before or just after the tag.

**Current implementation choice** — Use the A7800 raw-low zero rule, masked tag decode and ordinary slot costs. Treat the terminator as fixed base overhead and ignore redundant host reads of header bytes.
