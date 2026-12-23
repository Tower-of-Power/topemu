<!-- SPDX-License-Identifier: MPL-2.0 -->
# HACK-0028 — Metal Slug X serial protection work-RAM shortcut

- Status: active
- Affects: Metal Slug X (`mslugx`, recipe `neogeo.mslugx.r1`)
- Component: `top-neogeo` (`protection::MslugxSerial`, S-NG-PROT R5)
- Symptom without the hack: Command `$0FFF` on the Metal Slug X serial protection port (`$2FFFE0..=$2FFFEF`) returns `0`, failing the cartridge's protection checks.
- What the hack does: When `command == $0FFF` is read at `$2FFFE0..=$2FFFEF`, returns bit `(s - 1) mod 8` (MSB first) of the byte at P offset `$0DEDD2 + (((s - 1) >> 3) & $0FFF)`, where `s` is the 16-bit big-endian word in 68000 work RAM at `$10F00A`, without advancing the serial counter.
- Hypothesis about the real hardware behaviour: A cartridge chip on the PROGEOP board (Altera EPM7128SQC100-15) has no bus connection to 68000 work RAM; the real hardware computes the bit index internally from its own state or prior bus traffic.
- Evidence that would settle it: A logic-analyser trace of the Metal Slug X PROGEOP board or a dump of the EPM7128 logic, or a hardware test ROM exercising `$2FFFE0..=$2FFFEF` on a real cartridge (U-2436).
- References: MAME `src/devices/bus/neogeo/prot_mslugx.cpp:8-87`, Geolith `src/geo_m68k.c:555-617`, FBNeo `src/burn/drv/neogeo/d_neogeo.cpp:7404-7516`; S-NG-PROT quirk 47 (`crates/top-cart/src/neogeo/protection.rs`), [U-2436](../unknowns/U-2436-neogeo-mslugx-serial-mechanism.md).
- Disable via `MslugxWorkRamHack::Disabled` on the cartridge configuration; bound to machine and savestate identity.
- Provisional part in code: `MslugxSerial::read_word`, arm `CMD_WORKRAM`, in `crates/top-neogeo/src/protection.rs`, gated by `MslugxWorkRamHack` and recorded in `workram_hack_fired`.
- Issue: #2263 (open: needs the hardware measurement below)

## Test design

Goal: how the cartridge chip obtains the bit index of command `$0FFF`. The
shortcut reads the 16-bit word `s` from 68000 work RAM at `$10F00A`. Three
explanations fit what the references show, and the tests below separate them:

- **H1, internal counter.** The chip counts its own port accesses. The game
  keeps `s` in RAM as a mirror of that count.
- **H2, bus snoop.** The chip latches the data bus when the 68000 writes
  `$10F00A`. This needs enough address lines and strobes at the cartridge edge
  to recognise the write; check the board netlist before trusting it.
- **H3, value passed through the port.** An earlier write in
  `$2FFFE0..=$2FFFEF` carries `s` or a seed for it.

Step 0, without opening anything: try to read the EPM7128 through its ISP
pins. If the security bit is clear, the fuse map gives the equations and the
remaining steps only confirm them.

Step 1, stock cartridge, no modification: a logic analyser on the cartridge
edge (68000 address, data, `R/W`, the strobes that reach the board) while the
game runs its protection routine. This gives the real command sequences and
answers. It cannot separate H1 from H2 alone, because the game keeps RAM and
port traffic in step.

Step 2, stock cartridge and a system ROM with a memory editor: change the word
at `$10F00A` by hand between two protection checks, with the analyser on the
port's data line. H2 predicts the answer follows the edited word. H1 and H3
predict the answer the old value would give.

Step 3, a donor board with the program ROM replaced by a test program
(original; only its hash is stored). The chip must stay on the board.

1. After reset, read each address of `$2FFFE0..=$2FFFEF` sixteen times with no
   write before. Record the answers.
2. Write walking-one patterns to each address of the window, then read all of
   them. This maps which address is the command, which is data, which resets.
3. Issue `$0FFF`, read; write a new word to `$10F00A` with no access to the
   window; read again. A changed answer proves H2. Then repeat the RAM write at
   mirrors of the address, as bytes and as a word, and at other RAM addresses,
   to find which lines and strobes the chip decodes.
4. If the answer did not change: between the command and the read, insert `n`
   reads and `n` writes at each window address, `n` from 0 to 5,000. Fit the
   index to the access counts. The mask `$0FFF` and the three bit-position bits
   suggest a 15-bit counter; find what clears it (reset line, command rewrite).
5. Repeat steps 1 to 4 after a soft reset and after power-on.

Record the board revision and the chip marking with every run.

What each outcome means: H2 becomes a model in which the cartridge observes
bus writes. H1 or H3 becomes chip state in `MslugxSerial`, with a new state
layout if it needs new fields. In both cases
HACK-0028 and `MslugxWorkRamHack` are removed and U-2436 is closed.

No such run has been made.
