---
system: 32x
component: "SH-2 WDT"
question: "Does an overflow during a live WDTOVF pulse restart its 128 clocks, when does the RSTE=0 WTCNT/WTCSR self-reset take effect, and does a RES-pin reset cut a pulse in flight?"
impact: low
impact_note: "Sega forbids relying on the watchdog reset"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0330: SH7604 WDT pulse overlap, self-reset clock and RES during a pulse

- System: `32x` (SH7604 on-chip WDT; it applies to both SH-2s)
- Component: SH-2 WDT
- Impact: **low**. Sega forbids applications to use the watchdog reset (MAR-32-R4, SH2 precautions item 4). Watchdog mode is otherwise used only by diagnostic or faulty code.
- Filed by: SH7604 WDT/SCI spec ruling, 2026-12-01

## Question

1. A watchdog-mode overflow asserts WDTOVF for 128 φ clocks. Software can re-arm the WDT after that overflow, for example by writing WTCSR with TME=1 and WT/IT=1 and then WTCNT=H'FF at φ/2. If a second overflow happens while the pin is still asserted, does the 128-clock count restart from the second overflow, does the first pulse simply end on time, or does something else happen?
2. With RSTE=0, the manual says WTCNT and WTCSR "reset within WDT" on overflow. On which φ clock does that take effect: the overflow clock, the end of the 128-clock pulse, or another clock? What does a WTCSR or WTCNT read in that window return?
3. Does a RES-pin reset that starts while WDTOVF is asserted end the pulse at once? Or does the pulse finish its 128 clocks?

## Why it matters

The board observes the pin. On a 32X revision that routes the master's WDTOVF to system reset ([system.md](../../crates/top-core/src/x32/mod.rs), hot-reset paragraph, TI Attachment 1), the pulse length decides the board reset. reference 234 exposes a deadline query for the pin, so the model's answer becomes visible to the machine scheduler. Item 2 decides what a register read returns just after an overflow.

## What the references say

- **H §12.3.1 and fig. 12.4** (`official`): WDTOVF is output for 128 φ clocks from the overflow. With RSTE=1, the 512-clock internal reset starts at the same overflow. Neither the text nor the figure covers a second overflow.
- **H §12.2.3, RSTE table, and §12.4.5** (`official`): with RSTE=0, "WTCNT and WTCSR reset within WDT". No clock is given.
- **H table A.1** (`official`): WDTOVF reads `H` in the power-on and manual reset columns. That describes the state *during* RES. It does not say what happens to a pulse already running.
- **H §12.4.2 and §12.4.3** (`official`): changing CKS or WT/IT while the timer runs "may increment incorrectly". Re-arming in the middle of a pulse is therefore also outside the documented use.
- `top-sh7604` at `412470d` restarts the count (128 clocks from the newest overflow). That is our own choice, with no source.

No emulator, test ROM or capture that settles any of the three items is known.

## How it could be settled

On a board with the SH-2's WDTOVF reachable by a probe:

1. In watchdog mode with RSTE=0 and CKS=φ/2, let WTCNT overflow. Within 128 clocks, re-arm the timer and write WTCNT=H'FF. Measure the pin's low time with a logic analyser on CKIO.
2. Read WTCSR and WTCNT at increasing φ offsets after an overflow, timed against the FRT, and log the values to RAM.
3. Assert RES at a known offset inside a pulse and measure the pin.

This needs board access to the pin, so it waits for the hardware lab. Item 2 is the one an E1.7 ROM can do alone.

## Current implementation choice

The SH7604 uses the **U-0330/1 timing profile**. Its three choices are:

- An overflow during a live pulse starts a new 128-clock duration at the new overflow. If it coincides with release, the pin stays asserted across that edge.
- WTCNT, WTCSR and prescaler phase reset on the overflow clock in watchdog mode. The 512-clock internal reset still starts at overflow when RSTE is set.
- Accepting external RES ends an in-flight pulse and initializes RSTCSR. The precedence of RES over a simultaneous internal reset is documented in H §12.3.1.

The profile is identified by `WATCHDOG_PROFILE` in
[`top-sh7604`](../../crates/top-sh7604/src/peripherals.rs) and is part of the
32X pair table fingerprint. The chip tests pin these choices independently
of how any retail board routes WDTOVF. This is a timing profile for the
unmeasured edges in this ledger, with no cartridge-specific behavior.
These are defaults for unknown timing details and have no registered hack.
