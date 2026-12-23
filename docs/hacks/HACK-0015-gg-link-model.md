<!-- SPDX-License-Identifier: MPL-2.0 -->
# HACK-0015 — Game Gear link model revision 1

- Status: active, default on for both seats of a linked pair.
- Affects: connected Game Gear EXT accesses for both seats, independent of title.
- Component: Gear-to-Gear cable, EXT registers, UART and /NMI.
- Symptom without the hack: strict execution stops before the first connected access whose result depends on the unresolved model. Software waiting on a wire transition, RX ready or /NMI cannot proceed past that strobe.
- What the hack does: applies the connected EXT rules in ADR-0015. Strict execution reports the seat and hypothesis at the exclusive cut before the affected strobe. Each seat reports first use since reset through the core observer and retains it in pair state. The framing-error clear on a consuming read is a `consensus` rule outside this hypothesis ([HACK-0014](HACK-0014-gg-rx-error-clear.md), replaced by the model).
- Hypothesis about the real hardware behaviour: nominal baud timing, cable levels and propagation, and the ordering of register strobes, flags and interrupt requests are provisionally modelled by the rules in system §5.3. The exact timing and coincident effects remain unknown.
- Evidence that would settle it: run paired test programs at all four baud settings. Capture TX, RX, PC6 and /NMI on two hardware units, sweep reads and re-arming around receive completion and PC6 falls, and measure pin levels under contention and propagation through the cable.
- References: `System §5.3` (`crates/top-sms/src/link.rs`), [ADR-0015 Q-8 to Q-11](../adr/0015-sms-gg-family.md#hardware-question-resolutions), [U-0444](../unknowns/U-0444-gg-link-port-serial-timing-and-nmi.md).
- Provisional part in code: the connected-EXT rules of system §5.3 in `crates/top-sms/src/link.rs`, gated per seat in `crates/top-core/src/sms/pair.rs` and reported by `crates/top-session/src/gg_pair.rs`.
- Issue: #2259 (open: needs the hardware measurement below)

## Test design

Goal: a measured citation for every connected-EXT rule of system §5.3
(`crates/top-sms/src/link.rs`): baud timing, cable levels and propagation, and
the order of register strobes, flags and interrupt requests. The
framing-error sweep is already written in
[U-0444](../unknowns/U-0444-gg-link-port-serial-timing-and-nmi.md); it is
step C here.

Equipment: two identified Game Gear units (board revision and ASIC marking
noted), one Gear-to-Gear cable, two flash cartridges, and a breakout on the
cable that exposes the seven port lines to a logic analyser. Neither unit is
opened: each test program pulses a spare port line just before and just after
the I/O access under test, so the analyser relates wire events to software
strobes without probing the CPU bus.

A. Software only (both units run paired original programs; results on screen):

1. Baud: the sender transmits back-to-back bytes; the receiver counts CPU
   cycles between ready flags. All four baud selectors of `$05`.
2. Mismatch: sender and receiver at different settings. Record the byte and
   the error flag.
3. Overrun: a second byte arrives before `$04` is read. Which byte is kept,
   which flags are set.
4. Transmit overwrite: write `$03` while the transmit flag is set. What goes
   out.
5. Flag order: after ready is seen, every order of `$05` and `$04` reads;
   receive and transmit enables switched off and on in mid-frame.
6. /NMI from receive: requests per byte with `$05` D3 set; a second byte
   before `$04` is read; the handler stores the V and H counters on entry.
7. /NMI from PC6: the peer pulls PC6 low for shorter and shorter pulses; find
   the shortest that requests, what re-arms it, and what happens when it
   coincides with a receive request.
8. Levels: every combination of direction and level on both sides, including
   both sides driving opposite levels; then peer switched off, and cable
   unplugged.

B. With the analyser on the breakout:

1. Frame shape at each setting: start bit, bit order, stop bits, idle level,
   bit period to 0.1%.
2. Transmit latency: sweep the `$03` write across one bit period. A constant
   delay means the baud generator restarts on the write; a sawtooth means it
   runs free.
3. Receive completion: move the `$05` read, and then the `$04` read, one
   instruction at a time across the end of the stop bit. Find the first read
   that sees ready and the position of the /NMI request against it.
4. Propagation from one unit's output edge to the other unit's input read.
5. Contention levels with an oscilloscope, to explain step A8.

C. The framing-error sweep of U-0444, unchanged.

Every row of the result names the §5.3 rule it confirms or replaces. HACK-0015
is removed, and the strict stops with it, when every rule has a measured
citation. A rule that the measurement shows to be unstable between units stays
provisional and keeps its own id.

No such run has been made.
