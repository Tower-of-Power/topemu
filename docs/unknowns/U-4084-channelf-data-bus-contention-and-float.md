---
system: channelf
component: "Channel F data bus"
question: "What does the CPU read when no device drives the data bus, or when two devices drive it?"
impact: medium
impact_note: "register read-backs that point at empty space, and cartridges with a 3853 after XDC"
filed_from: "[Channel F board specification](../../crates/top-channelf/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4084 — Data bus with no driver or several drivers

**Question** — On the console's data bus: (1) what value does the CPU latch in a cycle where no device drives (a read through PC0 or DC0 that points at an empty page, a register read-back whose value points at no device, a read of a write-only or absent port, an interrupt acknowledge nobody answers); (2) what value results when two devices drive different bytes (see U-4063); (3) how the priority input of the two firmware chips is wired, that is, whether a firmware chip whose timer a program enabled would answer an acknowledge raised by a cartridge.

**Why it matters** — `LR K,P`, `LR Q,DC` and `LR H,DC` read registers back through the bus, and the answer depends on a device owning the address: programs that save a pointer into empty space get the undriven value. Open-bus values also appear in reads of unpopulated cartridge space.

**What the references say** — The *F8 User's Guide* (§4.3) says the CPU reads invalid data when no device answers and warns against conflicting drivers (official, no value). The console schematic shows no pull resistors or bus holders noted in our reading (derived, incomplete), and draws neither firmware chip's interrupt request or external interrupt pin as connected (derived). MAME (`src/devices/bus/chanf/rom.cpp`, commit `43299ee9`) returns `FF` for cartridge addresses where nothing answers (secondary).

**How it could be settled** — A test cartridge that performs each undriven read after a cycle with a known byte on the bus, and reports the result; tracing the priority pins on the schematic.

**Current implementation choice** — An undriven cycle reads `FF`, as in the reference. Several drivers combine as a bitwise AND and set a flag the debugger can show. The firmware chips never answer an interrupt acknowledge.
