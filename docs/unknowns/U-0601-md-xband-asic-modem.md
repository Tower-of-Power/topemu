---
system: md
component: "XBAND ASIC and modem"
question: "What drives the offline register window and bit 3 at $3BC1BD?"
impact: high
impact_note: modem initialization
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0601 — XBAND ASIC decode and modem status on retail hardware

- **Question** — Which lanes and mirrors of Fred and the data pump respond
  in each mapping state? How long after software reset does D3 of
  $3BC1BD rise, and what drives the rest of the two status bytes?
  Which Fred windows remain visible while the top game is selected?
- **Why it matters** — The USA image waits at $206406 for $3BC1BD D3
  during modem initialization and uses $3BC197 D7 during dialing.
  Game patches use comparator and transition states beyond the
  current pass-through approximation.
- **Evidence** — The archived driver identifies $3BC1BD D3 as transmit
  buffer empty and $3BC197 D7 as the tone A detector (`official (vendor
  source)`, corroborated by Rockwell). The expected disconnected
  values are high once the transmitter is empty and low in the absence
  of dial-tone energy (`single-source` for the cartridge).
  The archived Genesis sources describe the fixed and low Fred register
  pairs and provide disjoint paths for exposing the top game and
  restoring OS windows. [Register map and references](../../crates/top-cart/src/xband.rs).
- **How to settle it** — Use a working Genesis XBAND with a known top
  cartridge. Record the console, PCB, Fred and Rockwell part markings.
  Fit the analyser as in [U-0600](U-0600-md-xband-reset-tmss.md) and add
  the modem's chip select, read, write and IRQ pins.
  1. **Status bytes.** Capture word and separate even and odd byte reads
     of $3BC1BC and $3BC196 (odd lanes $3BC1BD and $3BC197) at power-on, after the software reset request
     ($3BC189 D6), through the initialization poll at PC $206406, and
     through the dial-tone wait at PC $205FFC. Timestamp the reset write,
     the first D3 high read, every transmit-byte write to $3BC1A1 and the
     D3 edges after it.
  2. **Drive mask.** Repeat the reads with weak pull-ups and then weak
     pull-downs on D0–D15. A bit that follows the bias is undriven.
  3. **Phone line.** Run step 1 with the jack disconnected, with a line
     simulator that supplies battery and no tone, and with dial tone.
     Record when D7 of $3BC197 changes in each case.
  4. **Selector.** From the OS state, write $00, $04 and $10 to $3BFE03
     from Work RAM, as a byte and as a word at $3BFE02. After each write,
     read $000100, $010000, $200000, $210000, $3A0000, $3BC0D8, $3BC196,
     $3BC1BC, $3BFE00, $3BFE02 and $3C0000. Record the XBAND ROM, SRAM
     and modem enables and the top cartridge enable for every read.
     Restore $04 before returning.
  5. **Other decode.** Repeat step 4 with the low register pair
     $000181/$000183, a transition-comparator match, and each position of
     the physical switch.
  - **Decision** — If D3 is already high at the first $206406 poll after the reset and only the
    documented bits differ from the constants, model the full bytes and
    drive mask. Otherwise add the measured delay and transmit-buffer
    edges to the pump state. Steps 4 and 5 replace the all-zero selector
    rule and the open ASIC overlay question. Encode the captures in
    `crates/top-cart/tests/cartridge.rs`, then close HACK-0022 for Mega
    Drive. SNES still needs [U-3064](U-3064-snes-xband-modem-idle.md).
- **Current implementation** — D2 of $3BFE03 selects the two direct
  ROM/SRAM maps. With a game fitted, $00 forwards the game map and
  retains the low-lane selector write for $04 restoration. The
  [offline modem approximation](../hacks/HACK-0022-xband-offline-modem.md)
  supplies the expected settled values for the two polled bits.
