---
system: pippin
component: "Cuda microcontroller"
question: "How long does the Cuda wait between the handshake lines and its shift clock, what are its settings after a reset, and what do the commands without a described effect do?"
impact: medium
impact_note: "a driver with a short time limit could give up, or read a setting it did not write"
filed_from: "[Cuda microcontroller](../../crates/top-cuda/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5031 — Cuda: times, reset state and silent commands

- **Question** — (a) How long are the bits of the shift clock and the pauses before each kind of byte? (b) What are the poll period, the device map and the poll address after a reset? (c) Do `$0D`, `$21`, `$23`, `$24` and `$26` answer with a plain header, are `$0E`, `$10` and `$12` errors in version 2.40, and does the count of `$24` switch the power off? (d) Which packets of one-second mode carry the clock? (e) What does Cuda do when the host lets go of TIP after a collision while the next byte is already under way?
- **Why it matters** — The firmware of the machine and its operating system wait for these answers with time limits and use the version and the settings.
- **What the references say** — Apple's own driver writes its first byte within 25 µs after it looks at TREQ and waits 200 µs before it turns the shift register around (official). DingusPPC uses 71 µs for a byte from the host, 88 µs for a byte to the host, 61 µs for a confirmation, a period of 11 ms, an empty device map, and the answers in (c) and (d); it reports version 2.41 and says that the count of `$24` runs at 16 steps per second in the firmware (one emulator, times without a stated source). MAME runs the program itself, version 2.40, and documents only the pins and three memory addresses.
- **How it could be settled** — A recording of the six lines on a machine, or a trace of the program in MAME by somebody who owns the part.
- **Current implementation choice** — `crates/top-cuda` uses the times of DingusPPC with eight even bits, a pause of 25 µs between TREQ and the attention byte, version 2.40, and the other values above; for (e) the end of the byte under way counts as the next call; the count of `$24` has no effect.
