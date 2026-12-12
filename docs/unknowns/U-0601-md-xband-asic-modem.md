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
  restoring OS windows. [Register map and references](../specs/md/xband.md#fred-register-interface).
- **How to settle it** — Record the PCB and Rockwell part markings,
  power-on and software-reset reads, the first transmit-empty edge
  and subsequent dial-tone polling. Repeat with a line simulator and
  capture both byte lanes. Test fixed and low register pairs, range
  decode, comparator transitions and the physical switch with a known
  top cartridge. prior discussion.
- **Current implementation** — D2 of $3BFE03 selects the two direct
  ROM/SRAM maps. With a game fitted, $00 forwards the game map and
  retains the low-lane selector write for $04 restoration. The
  [offline modem approximation](../hacks/HACK-0022-xband-offline-modem.md)
  supplies the expected settled values for the two polled bits.
