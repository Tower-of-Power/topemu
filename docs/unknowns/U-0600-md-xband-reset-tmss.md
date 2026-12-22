---
system: md
component: "XBAND reset and TMSS"
question: "Who drives the retail header and high-ROM entry across the bank exchange?"
impact: high
impact_note: firmware handoff
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0600 — What supplies the XBAND header and high-ROM entry on retail hardware?

- **Question** — Which device drives $100–$1FF during TMSS inspection, and what does the CPU fetch at $200100 after the ROM/SRAM exchange? Do physical switch position, top game or flash revision affect either read?
- **Why it matters** — Tower's open TMSS firmware rejects this hash. On the controlled warm path, execution in the erased region takes a line-F exception.
- **Evidence** — The patent describes reset with the top game disabled (`official` design). The hardware backup utility asks the user to move the switch (`single-source`). The unmodified USA image has an erased header (`single-source` image inspection). The archived Genesis loader installs vectors and deliberately enters high ROM at $200100 after the D2 swap (`official (vendor source)`). That entry is intended to run OS code. The loader's write to $A14000 happens after firmware handoff, so it leaves the retail header source unexplained. [Sources and trace](../../crates/top-cart/src/xband.rs).
- **How to settle it** — Use a working Genesis XBAND on a TMSS console, and record the console, XBAND PCB and flash revisions.
  1. Fit a logic analyser at the console edge (address, data, `/AS`, `/CE0`, `/CAS0`, `/LWR`, `/UWR`, `/TIME`, `/VRES`) and at the edge of the top cartridge (its `/CE0`, `/CAS0` and data). On the PCB, add the XBAND ROM and SRAM chip enables.
  2. Choose a top cartridge whose `$000–$1FF` bytes are known and differ from the XBAND image. The known USA image is erased at `$100–$1FF`, so any valid header read must come from somewhere else.
  3. From power-on, capture the firmware's header reads, the first fetches after handoff at `$000000–$000007`, the write to `$3BFE02`/`$3BFE03`, and the fetches at `$200100`.
  4. Repeat for both physical switch positions, each with the top cartridge fitted and absent. Repeat each case after the reset button.
  5. Dump the ROM in each switch position and compare the hashes. Repeat on a second unit.
  - **Decision** — For every read, name the enabled chip and the bytes on both lanes. The header overlay stays only if the top cartridge is enabled for `$100–$1FF` while the vectors come from XBAND. If the header and vectors have the same source, or the switch selects it, replace the overlay with that decode. Add the captured case to `xband_pass_through_keeps_the_game_save_and_modem_sram_independent` in `crates/top-cart/tests/cartridge.rs`.
- **Current implementation** — Standalone XBAND exposes low ROM at reset. The composition overlays only the game header until the first selector write. Tower’s header-only experiment passed TMSS while using the modem’s reset vectors. The retail header source and the actual bytes driven at the high entry on the captured board revision remain unknown.
