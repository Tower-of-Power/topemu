---
system: mcd
component: "Communication flags and mailboxes"
question: "How wide is a stale or mixed read during one communication write, as distinct from the two halves of a longword?"
impact: medium
impact_note: "Main/Sub protocols that sample during a write"
---
# U-0224 — Mega CD communication collision window

- System: `mcd`
- Component: Gate array communication flags and mailboxes
- Impact: **medium** — Main/Sub protocols that sample a flag or mailbox during the other CPU's write
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).
- Related: [U-0120](U-0120-all-bus-effect-edge.md) is the general effect-edge question. This entry is the Mega CD measurement of that edge on the communication registers.

## Question

During one writer cycle on a communication flag or mailbox, how wide is the window in which the other CPU can read the previous value, and can one word write be observed as mixed bytes? That window is separate from the two halves of a longword store, which are two bus cycles.

## Why it matters

Sega's own warning is that a read overlapping a write can see old data while the write still succeeds, and that one-bit tests are safe. Software that packs a size and a marker into one word, or that treats a longword as one atomic store, will disagree with hardware once the stale or mixed sample is visible. The full-throttle-32xcd bring-up hit the ownership mistakes; it did not measure this window.

## What the references say

- **Mega-CD Hardware Manual pp. 28–29, 59** (`official`) — Only Main writes CFM and the command words. Only Sub writes CFS and the status words. An overlapping read can observe the previous data. No setup or hold time is given.
- **Sega CD Technical Bulletins, Software Supplement §1** (`official`) — Extends the same warning to command and status traffic.
- **K `test_std.c:1306–1322`** (`hw-measured`) — Either byte address writes the flag owned by that CPU. The test is not a simultaneous reader.
- **archived project notes “Main/Sub gateway”** (`single-source`) — Wrong-side writes in the full-throttle-32xcd software were silent no-ops. That is a project failure report, not a timed capture. The official write columns already make a non-owned write a non-target.

## How it could be settled

Run a writer on one CPU and a tight reader on the other. Sweep flag byte writes, flag word writes, and mailbox word writes. Record whether any read returns a mix of the old high byte and the new low byte. Repeat with a longword stored as two word cycles and label those two cycles separately. Capture `/AS`, `/UDS`, `/LDS` and the data bus on both CPUs so the sample can be placed in CD edges and MD ticks. This is the Mega CD case of U-0120 and belongs on the hardware-lab queue.

## Current implementation choice

none yet (no emulation code exists in this repository; no hack is registered for this behaviour). ADR-0002 §3.2 is the model rule for an exact coincidence: the sample sees the prior state. It is not a measured hold time.
