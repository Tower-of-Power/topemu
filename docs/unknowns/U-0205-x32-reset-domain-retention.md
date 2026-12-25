---
system: 32x
component: "32X reset domains"
question: "What each reset event clears or retains, per interface ASIC"
impact: medium
impact_note: "hot-restart paths"
---
# U-0205 — 32X reset domains: what each reset clears or retains

- System: `32x`
- Component: 32X reset tree (MD reset/VRES, adapter RES, ADEN, watchdog correction, power-on)
- Impact: **medium** — hot-restart paths in retail and homebrew software depend on retained state
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

For each event — MD reset button (VRES), adapter RES=0, ADEN 1→0, the master-watchdog system reset added on later boards, and power-on — what happens to: ADEN/RES/REN/FM/RV/BK, the writable level-4 vector, SDRAM, both framebuffers, CRAM, COMM, interrupt masks and pending latches, both DREQ blocks and the length register, PWM FIFOs/held widths/timer, VDP registers and a pending FS swap? Does it differ between 315-5818 and 315-5818A?

## Why it matters

Sega's recognition sample checks ADEN and RES to choose a hot path (TB #29), and RV=1 software needs a VRES workaround (TI item 6 / Attachment 1). An emulator that clears too much or too little breaks those paths.

## What the references say

- **TB #29; MAR-32-R4 pp. 21, 29, 83–87; TI item 6 and Attachment 1; Attachment 3** — hot restart with ADEN/RES retained, VRES to both SH-2s, watchdog-reset correction on later boards, 128 MD clocks of undefined cartridge data after VRES (`official`).
- **TB #33** — the RV=1 VRES workaround does not apply to CD-based software (`official`).
- **ares@1875ec6 `m32x.cpp:45-58`** — clears SDRAM, DREQ and COMM in power/reset, retains the level-4 vector on reset (`single-source`).
- **jgenesis@c00da91 `registers.rs:244-252`** — reset asserts VRES and clears ADEN; reads REN=1 always (`single-source`).
- **PicoDrive@26ecb2b `pico/32x/32x.c:222`** — REN=1, RES=1 after reset, marked "verified" (`single-source`).

## How it could be settled

Seed distinct sentinels in every RAM, register and FIFO, set a pending swap and pending IRQs, trigger each reset event separately, and dump state from both sides on the first instruction afterwards. Record board/ASIC revision. Measure first usable SH-2 cartridge access after VRES.

## Current implementation choice

4e-2c models the button as MD front-panel reset plus two local VRES latches. The corrected diagnostic profile routes the master WDT output pulse to the MD reset authority and reports the unresolved reset domain in strict inspection. SRAM and adapter retention beyond the documented hot path still need the captures above.

4f initializes the FIFO length and the four DREQ metadata registers
(`$A15108`–`$A1510E` / `$4008`–`$400E`) to zero in the cartridge profile. A
read of the length register or of a metadata register before the first MD
write to that register (or after a reset that clears the FIFO) reports U-0205
in strict inspection without changing the returned value.
