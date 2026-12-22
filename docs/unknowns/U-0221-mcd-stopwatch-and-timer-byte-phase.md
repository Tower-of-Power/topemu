---
system: mcd
component: "Gate array timer and stopwatch"
question: "Which byte lanes and word values clear the stopwatch, and does an odd-address timer write reload IRQ3?"
impact: medium
impact_note: "IRQ3 phase and single-byte writes of the timer"
---
# U-0221 — Mega CD stopwatch lanes and timer odd-byte reload

- System: `mcd`
- Component: Gate array timer and stopwatch
- Impact: **medium** — IRQ3 phase and any software that writes a single byte of `$FF8030` or `$FF800C`
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

Which byte lanes clear the stopwatch, which word values clear it, and how many CD edges pass from a clear until the next increment? Do the timer and the stopwatch share one 384-cycle divider? Does a byte write to odd `$FF8031` reload the timer the same way as even `$FF8030`?

## Why it matters

The interval formula `(n+1) × 384` Sub clocks is established for a word or even-byte program. An odd-byte write that does nothing, or that latches the other lane, drops a reload that several cores accept. A shared divider that a stopwatch clear does not restart will move the next IRQ3 relative to cores that restart it. The MiSTer divider count is 412, not 384, so the phase question is also which edge the silicon uses.

## What the references say

- **Mega-CD Hardware Manual pp. 28–30** (`official`) — A Sub write resets the stopwatch. The timer period is `(n+1) × 30.72 µs`. The manual specifies word access for the stopwatch and does not describe byte lanes.
- **K `test_std.c:882–915`** (`hw-measured`) — A word write of `$FFFF` clears the stopwatch. The probe does not try other word values or either byte address.
- **K `test_std.c:953–1018`** (`hw-measured`) — Even-address writes to `$FF8030` reload the low byte, `n=0` stops IRQ3, and rewriting the same value starts a full new interval. The odd address is not written.
- **G `scd.c:1082–1101,1429–1470`** — Cases `$30` and `$31` both store the written byte and restart the timer interval. A stopwatch clear does not restart G's shared divider.
- **J `bus.rs:604–629`** — Both timer addresses store the written byte. A stopwatch write loads the data into the counter.
- **A `timer.cpp`, `io-internal.cpp:240–241`** — Stopwatch clear is immediate. The timer uses the shared divider.
- **M `ASIC.vhd:965–967,1246–1268`** — The timer latches `DI(7 downto 0)` with no lane check, and the divider reloads when the count equals 411. Stopwatch clear is deferred to that edge.
- **B `segacd.c:549–557,778–782,924–929,945–950,1040–1058`** — Byte writes to the timer and stopwatch are treated word-wide: the timer stores the byte, and the stopwatch clears after running its divider, which keeps its phase. Byte reads return half of the current word. The timer counts on the shared divider.
- **A `io-internal.cpp:49–52,69–72,240–242,260–264`** — Any write to `$FF800C` clears the stopwatch. Any write to `$FF8030` stores the low byte, whatever the lane.
- **F8 trace** (report, this project's emulation): the Europe and Japan retail BIOSes write a single byte to odd `$FF8031` during Sub initialization and stop on this unknown. A diagnostic build that applies the reference rules boots both to the memory manager ([`crates/top-core/src/mcd/gate.rs` §14.3](../../crates/top-core/src/mcd/gate.rs)).

## How it could be settled

A Sub program writes each of `$0000`, `$00FF`, `$FF00` and `$FFFF` to `$FF800C`, and each byte lane separately, then reads the counter from both CPUs until it leaves zero. In the same capture, program the timer with an even byte and with an odd byte of a different value and record which byte reads back and when IRQ3 fires. A logic analyser on the Sub clock can compare the divider period with 384. Queue both the byte sweep and the divider capture.

## Current implementation choice

[`crates/top-core/src/mcd/gate.rs` §14](../../crates/top-core/src/mcd/gate.rs) (2026-12-10, after F8) is the implementation contract for both non-strict profiles:

- An odd-byte timer write reloads like the even byte and restarts the interval at the write. Value `consensus`; phase G plus K's even byte.
- Any stopwatch write (word of any value, or a byte to either address) clears the count without restarting the divider (`consensus`).
- Stopwatch byte reads return the addressed byte of the current count (`consensus`).

Strict mode keeps this stop for the odd-byte timer write only. Before that change the code stopped on every odd timer byte and on every non-word stopwatch access, and restarted the divider at a stopwatch clear. No hack is registered.
