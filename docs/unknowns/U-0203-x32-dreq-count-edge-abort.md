---
system: 32x
component: "32X DREQ length"
question: "Exact decrement edge, partial-block readback and recovery after a 68S abort"
impact: medium
impact_note: streaming and reset recovery
---
# U-0203 — DREQ length counter edge, partial-block readback and 68S abort recovery

- System: `32x`
- Component: 32X DREQ (68000 → SH-2 FIFO) length register
- Impact: **medium** — streaming code reads the count; abort recovery matters after reset
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

The count decrements on accepted MD FIFO writes (producer side; see evidence). Still open: (1) the exact edge of the decrement relative to the write and to DREQ0; (2) what $A15110/$20004010 read while a block is partially filled or partially drained; (3) behaviour of a programmed 0 (65,536 words) at the wrap; (4) the state of both block cursors and DREQ0 after 68S is forced to 0 mid-block, and what the next armed transfer does.

## Why it matters

SP1 says the producer stops at the programmed count while DREQ0 keeps requesting until the SH-2 drains. Software that sizes transfers or recovers from an aborted transfer depends on the exact count and cursor state.

## What the references say

- **MAR-32-R4 pp. 23–24** — "At each transfer, this register is decremented"; zero means 65,536; read returns the actual count (`official`, side unspecified).
- **SP1 §2** — 68S clears when all 68000-side transfer has ended; further MD writes are ignored; forced 68S=0 leaves the write-destination counter undefined (`official`).
- **ares@1875ec6 `io-external.cpp:252-258`**, **S32X_MiSTer@28ab9a4 `rtl/32X/IF.sv:338-350`** — decrement on accepted MD write (`consensus` with PicoDrive).
- **PicoDrive@26ecb2b `memory.c:382-395`** — decrements on MD write; comment: "tested: len register decrements and 68S clears even if SH2s/DMAC aren't active" (`single-source` hardware report).
- **jgenesis@c00da91 `registers.rs:494-502`** — decrements on SH-2 pop (`single-source`, outlier).

## How it could be settled

Hold the DMAC off; write 0–9 words and read the count after each; then drain 0–8 words and read again. Repeat with 0 programmed (65,536) at the wrap. Abort with 68S=0 after 1, 2 and 3 words of a block, re-arm, and checksum the delivered words. Use U-0056 for pressure, pulse width and DREQ0 timing.

## Current implementation choice

The cartridge board decrements the 16-bit count at the accepted MD write effect. Natural completion clears 68S and preserves unread blocks. A forced clear discards the queued words and resets both cursors. Strict mode reports U-0203 on a partial-block count read, a zero-count wrap or an active abort. These profile edges still need measurement.
