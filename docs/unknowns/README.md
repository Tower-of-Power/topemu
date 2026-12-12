# Unknowns ledger

"I don't know" beats a confident guess. When evidence for a behaviour is
missing or contradictory, record it here instead of picking an answer.

One file per unknown: `U-NNNN-<slug>.md` with

- **Question** — what exactly is not known.
- **Why it matters** — which titles / homebrew / features depend on it.
- **What the references say** — each source and what it claims, with its
  confidence level (see `docs/process/CLEAN-ROOM.md`).
- **How it could be settled** — test ROM design, document to look for, or a
  real-hardware measurement (queued for when the hardware lab exists).
- **Current implementation choice** — what the code does meanwhile, and the
  hack id if it is a hack.

`HARDWARE-LAB-QUEUE.md` (created when the first entry exists) collects
measurements to run once the real-hardware rig is available.
