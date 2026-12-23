---
system: a8
component: "Reset NMI"
question: "How does ANTIC qualify the physical 400/800 reset button around vertical blank?"
impact: resolved
impact_note: "retired: hardware out of scope since 2026-12-23"
---
# U-3302 — Physical RNMI sampling and pulse timing on the 400/800

Retired: the Atari 8-bit computers left the product; the XEGS console does not have this hardware.

**Question** — Which ANTIC cycle samples a physical Reset assertion,
how many samples qualify it, and how does its NMI pulse combine with VBI
when both become pending in the same field?

**Why it matters** — A press or release near vertical blank can shift the
warm start by a field, or change which status bits and NMI edges the CPU
sees first.

**What the references say** — The Altirra Hardware Reference Manual
(2026-01-02, §4.8) places the reset request and VBI together at vertical
blank. Altirra 4.40's source comments describe two samples and also
mention a one-line delay, while the actual scheduler posts an already
qualified request at internal line 248, cycle 7, and only sets the RNMI
status bit at that event (`src/Altirra/source/antic.cpp:190–217,588–666,3118–3122`).
Atari800 raises a direct NMI when the button action is accepted
(`c85992c782f0ba04133e437e7d676b9f409c9936:src/atari.c:236–245`).
These are conflicting single-source accounts for the electrical edge
sequence.

**How it could be settled** — Pulse RNMI on an identified board across
adjacent cycles and fields while logging the ANTIC-to-CPU NMI line and
NMIST, with VBI enabled and disabled.

**Current implementation choice** — Treat the user reset event as an
already qualified button press. Deliver the reset NMI at the Altirra
scheduler position and let ANTIC handle its regular VBI status.
