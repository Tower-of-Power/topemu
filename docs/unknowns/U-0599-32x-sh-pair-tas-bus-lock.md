---
system: 32x
component: "SH pair TAS lock"
question: "Does the board hold the SDRAM bus across one SH's TAS against the other SH?"
impact: medium
impact_note: "SH mutexes; peer contract PR 2 target"
filed_from: "reference 681 review on 2026-12-11"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0599 — Does the 32X board hold the SDRAM bus across an SH-2 TAS?

- **Question** — When both SH-2s execute `TAS.B` on the same SDRAM byte, does
  the 32X board keep the read/modify/write lock (bus held from the TAS read to
  its write) against the other SH, so exactly one CPU sees T = 1?
- **Why it matters** — Software that uses TAS as a mutex between the two SHs
  depends on it. The peer contract (docs/design/32x-sh-peer-contract.md) sets
  a single-winner target for its PR 2.
- **What we have** — The SH7604 manual describes TAS as a locked
  read/modify/write cycle ([SH7604](../../crates/top-sh7604/src/lib.rs), `official`
  for the CPU). Our research notes say Sega told 32X developers not to use TAS,
  and Technical Bulletin #23 ("SH-2 TAS implementation") is missing from our
  documents. Pinned ares gives a single winner (interpreter: master,
  recompiler: slave) (`single-source`, black-box run, reference 681). No hardware
  capture exists.
- **Current Tower behaviour (epoch 23)** — The SH core issues `RmwRead` and
  `RmwWrite` as separate cycles and the pair arbitrates each SDRAM access on
  its own, so both reads can precede either write: the authored fixture
  `testroms/x32/peer` reports `1,1` with final byte `80`. The MD side does hold
  the bus across its own read/modify/write. This is a gap against our own SH
  spec, not a fixture artefact (reference 681 review).
- **How it could be settled** — Run the `testroms/x32/peer` TAS cases on a real
  32X (see HARDWARE-LAB-QUEUE.md), or find TB #23.
- **Current implementation choice** — Keep the epoch-23 witness pinned in the
  current-profile test. The new peer profile (contract PR 2) implements the
  locked single-winner behaviour per the SH7604 manual and ares; revisit if a
  capture shows the 32X board breaks the lock.

## Epoch 26 development profile

The original serial fixture reports one T bit set and backing byte 0x80. The
[split-turn firmware](../../testroms/x32/peer/README.md#split-turn-tas-witness)
places the peer read between the master’s TAS phases. Epoch 26 returns one
winner with the lock and two when the lock check is disabled. See the peer contract.
