---
system: 32x
component: "32X interrupts / H Count"
question: "How do V/H/PWM/CMD latch, mask and expire, what does an H Count write mid-count do, and how many HINTs per frame?"
impact: high
impact_note: raster effects and handlers depend on it
---
# U-0202 — 32X interrupt latch, mask and expiry rules, and the H Count counter

- System: `32x`
- Component: 32X interrupt encoder / H Count register
- Impact: **high** — every 32X raster effect and SH-2 interrupt handler depends on these edges
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

1. For V, H and PWM: is an event that occurs while its local enable is 0 latched (and exposed when enabled later), or dropped? Does a pending V/H expire at VBlank/HBlank end without a clear? Does a V clear while masked take effect?
2. For CMD: confirm that $A15102 INTM/INTS read back the pending request and return to 0 at the SH-2 $401A clear, and find the edge at which a 68000 write of 0 withdraws a pending request relative to an in-progress SH-2 acknowledge.
3. H Count: what happens to the running count when $4004 is written mid-count (restart, compare against the live value, or deferred reload at the next HBlank end)?
4. With HEN=0 and interval 0, how many HINTs occur per 224-line frame (224 or 225), i.e. is the HBlank before active line 0 eligible? Where exactly is VINT relative to the last HINT?

## Why it matters

Mid-frame mode switches and gradient effects key off the HINT count and the order of the last HINT and VINT. Handlers that mask and re-enable sources depend on latch rules.

## What the references say

- **MAR-32-R4 p. 31** (and R8) — enabled V/H/PWM/VRES that occurred before masking "continue to occur until cleared"; CMD is negated while masked and asserted again when enabled; H Count is loaded "when H Blank is negated" with two worked examples (`official`; the examples do not cover a mid-count write).
- **R4/R8 p. 22** — INTM/INTS "automatically cleared if SH2 does [an] interrupt clear" (garbled translation, `official`); value 0 labelled "no operation".
- **ares@1875ec6** — `io-internal.cpp:199-205` restarts the running count on an H Count write; `m32x.cpp:68-93` expires H at each HBlank edge and V at VBlank end; `io-external.cpp:194-199` write 0 clears CMD (`single-source`).
- **jgenesis@c00da91** — `vdp.rs:284-305` defers an H Count write to the next eligible HBlank end; `registers.rs:58-63` V clear only when V enabled ("verified on hardware"); H/PWM latched only if enabled (`registers.rs:224-242`) (`single-source`).
- **S32X_MiSTer@28ab9a4 `rtl/32X/IF.sv:636-649`** — free-running line count compared with the live register; V/H latched only if enabled at the event (`single-source`).
- **PicoDrive@26ecb2b `memory.c:427-434`** — write 0 clears CMD (`single-source`).
- **jgenesis prior discussion** — on hardware the last HINT of a frame precedes 32X VINT; a VINT handler probe reads MD HV $E0E8–$E0F1 (`hw-measured`, includes handler latency).

## How it could be settled

Per-CPU logging ROM (FRT-timestamped, both SH-2s): sweep H Count writes across both HBlank edges and mid-count; count HINTs per frame for HEN=0/1 and intervals 0–3; mask each source before/after its event and re-enable; clear while masked; write 0 to INTM before/after the SH-2 clear. Where possible capture the IRL pins to separate encoder latency from CPU acceptance (see U-0032, U-0048).

## Current implementation choice

4e-2c reports masked V/H/PWM arrivals, a masked pending V clear, and coincident register/source changes to strict inspection. The diagnostic model drops masked arrivals, retains already latched requests and applies the addressed clear. CMD retains its MD request while the local mask hides it. The 4g-2a counter reloads a pending write at the end of eligible HBlank. At HBlank start, zero raises H and reloads the programmed interval. Other counts decrement once. Eligibility uses HEN and VBLK at the sampled edge. With HEN clear this profile skips the HBlank start before line zero. Same-edge raster events precede SH register effects. A 68000 read of `$A15102` on the edge of an SH-2 `$401A` clear returns the request bits from before that edge and is reported to strict inspection, as a 68000 write on that edge already was. Inspect reports U-0202 for a write to the interval while the running count is nonzero. The counter, programmed interval and pending reload survive save/load. These choices implement the examples and leave the disputed boundaries open.
