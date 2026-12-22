---
system: md
component: "MD VDP behavior at KDebug register numbers"
question: "What observable effects do control-port register writes to $1D–$1F have on real Mega Drive VDP revisions?"
impact: unrated
---
# U-0962 — MD VDP behavior at KDebug register numbers

**Question.** What observable effects do control-port register writes to
$1D–$1F have on real Mega Drive VDP revisions?

**Why it matters.** SGDK homebrew can issue those writes for the KDebug
console. Any effects on a physical console would also be visible when the
debugger is detached.

**What the references say.** SGDK v2.11 `inc/kdebug.h:14–18` defines the API
and `src/kdebug.s:22–109` shows the guest writes (high confidence). Those
sources characterize the guest convention only. Physical behavior is unverified.

**How it could be settled.** Compare a baseline and a matched test program
that vary only the $1D–$1F writes. Probe status, memory, pixel output and
timing around the writes on multiple VDP revisions, including writes during
DMA and with a second control word pending.

**Current implementation choice.** Preserve the VDP control-port decode and
its existing effects. The debugger observes the applied write through the
optional observation path.
