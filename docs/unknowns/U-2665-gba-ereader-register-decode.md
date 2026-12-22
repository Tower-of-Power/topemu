---
system: gba
component: "e-Reader register decode and reset"
question: "Which address bits are decoded on each PGA revision, which access widths drive the ports, and what does asserting reset preserve?"
impact: unrated
filed_from: "e-Reader spec (#475)"
---
# U-2665 — e-Reader register decode and reset

**Question.** Which address bits are decoded on each PGA revision, which access widths drive the ports, and what does asserting reset preserve?

**Why it matters.** A wrong decode can hide cartridge Flash or expose the wrong scan window to DMA. Reset sequencing precedes every camera setup.

**What the references say.** GBATEK documents the WS2 mirrors and reset bit 8 readback. The pinned mGBA implementation only handles selected access widths and uses bit 7 instead. It also leaves much of the backup-window overlay unimplemented. These are differing documented and single-source observations.

**How it could be settled.** Trace byte, halfword and word accesses around each mapped edge and at representative 0E/0F mirrors. Write individual reset bits with identifiable scanner and Flash state on several board revisions.

**Current implementation choice.** Use the documented port map and shared Game Pak lane rules. Normalize the backup window before applying the overlay. Reset clears volatile scanner state and leaves Flash intact.
