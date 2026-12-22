---
system: md
component: "Keyboards"
question: "What are the Saturn/PS/2-converter keyboard acknowledgment latency, partial-packet and queue semantics, layout variants, and any Sega MD-port keyboard protocol?"
impact: low
impact_note: keyboard homebrew
---
# U-0172 — Keyboard acknowledgment latency, queue semantics and variants

- System: `md`
- Component: Controller peripherals (Saturn keyboard via adapter, PS/2 adapters, Sega keyboards)
- Impact: **low** — homebrew terminal and editor software; owner requirement for keyboard support
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

For the Saturn keyboard on a passive MD adapter, and for Sega's PS/2 converter:

1. What is the TL acknowledgment latency for each nibble?
2. What does the keyboard do when a packet is aborted partway: is the key event retained or dropped?
3. How deep is the event queue, and what are the typematic repeat rules?
4. How do the lock keys and LEDs reset?

Separately: what keyboard type values do layout variants report? And do any Sega-branded MD-port keyboards exist with their own pin protocol, other than the TeraDrive's PC-side keyboard?

## Why it matters

The owner requires keyboard support. Homebrew such as SMDT polls the Saturn protocol and drives PS/2 adapters bit by bit, and partial-read behaviour decides whether keys are lost or repeated.

## What the references say

- **SMPC User's Manual table 3.38** — the 14-entry Saturn keyboard packet (ID `1`, then 12 handshake nibbles) and the Make/Break semantics (`official`). No latency or queue figures.
- **Plutiedev Saturn keyboard** — MD-side polling, LED polarity, and a scan-code list. It says the keyboard "doesn't like it" if the last two nibbles are not read (`single-source`).
- **BlastEm** — queues make/break events, advances one nibble per TR toggle, drops the head event at TH-high termination once the code has been read, and holds the compatibility and LED fields constant (`single-source`).
- **SMDT readme** — passive PS/2 adapters on D0/D1 or D2/D3 (`single-source`).
- **TeraDrive references** — the branded keyboard sits on the PC side, and no MD-port protocol was found (`single-source`).
- **XBAND keyboard thread** — a separate protocol (`single-source`).

## How it could be settled

Capture a real adapter on a logic analyser while a self-measuring ROM: logs the 12-nibble stream with timestamps; queues two key transitions during a read; terminates at each nibble position and checks whether the event repeats; toggles the lock keys. Then exercise PS/2 make/break and the startup exchange through an SMDT-style adapter. Document route: look for the Saturn keyboard and PS/2 converter product specifications.

## Current implementation choice

`crates/top-io` (prior discussion, reviewed in R3f). No hack is registered. Saturn keyboard: 16-entry make/break queue (a full queue drops the packet event, but held-key compatibility state still changes), compatibility buttons follow held keys, and lock LEDs toggle on a new lock-key make (Caps/Num/Scroll bits 2/1/0). This is an interim emulator policy, not a measured physical reset/repeat rule. The lock state and lock-key held state belong to the saved device; power/reset clears them. Explicit LED host events remain available for tooling, the head event is consumed at TH-high termination once both code nibbles were read (from R3f; the PR consumed only after all 12). Acknowledgment latency is `Config::keyboard_ack`. PS/2: device-to-host frames only, half period `Config::ps2_half`, a host-held clock stops the device before its next falling edge. No host-to-device commands.

Spec interim (`../../crates/top-io/src/lib.rs`): one key event per completed packet, a FIFO of make/break events, and the head event dropped only after its code nibbles were read.
