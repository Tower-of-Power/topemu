<!-- SPDX-License-Identifier: MPL-2.0 -->
# Genesis XBAND keyboard

Catapult’s Genesis client uses controller port 2. The console drives
TH (D6, select) and TR (D5, request), and the keyboard drives TL (D4,
acknowledge). D0–D3 carry four bits at a time and change direction
during a command write. Sega's port-2 data and direction bytes are at
$A10005 and $A1000B. The client clears the port-2 serial control byte at
$A10019 before transacting.
(`official (vendor source)`,
`ref: catapult.tar.gz Catapult/Box-16bit-Feb96/Box/Genesis/Hardware/controls.c`,
`ref: MiscCatapult.zip Misc Catapult/Genesis Keyboard/Genesis Keyboard Protocol`)

## Identification and polling

For the Dih Shin and QTronix Genesis firmware revisions in the archive,
the canonical raw nibble sequence is **C, 3, 6, 9**.

1. While TH and TR are high, the keyboard drives `C` and TL high.
2. The console lowers TH, keeps TR high and polls for `3`. This step
   has no TL edge.
3. The console lowers TR. The keyboard presents `6` and lowers TL.
4. The console raises TR. For a read, the keyboard presents `9` and
   raises TL. A discovery-only transaction raises TH after this nibble.

The vendor protocol description and both archived Genesis keyboard
firmwares agree on that sequence. Earlier Dih Shin and Samsung
development sources use the same ordering (`official (vendor source)` for
firmware behavior). This agrees with the project's
[single-source BlastEm baseline](https://www.retrodev.com/repos/blastem/file/b9db24172309d3d56456bc649d1e25cfbce1ff95/io.c#l1722).
The host compares the four samples against an ID taken from its
loaded keymap, one nibble per byte. The archived OS also defines a
value of `$030C0609`, consistent with the older SpritesMind observation.
That value in the source does not establish which keymap is loaded
by a specific retail ROM. Actual retail client compatibility remains
[U-0594](../../unknowns/U-0594-md-xband-keyboard-wire-variants.md).
(`ref: MiscCatapult.zip Misc Catapult/Genesis Keyboard/Genesis Keyboard Protocol`,
`ref: MiscCatapult.zip Misc Catapult/Genesis Keyboard/DIHSHIN/catakybd.SRC.CES.1.0`,
`ref: MiscCatapult.zip Misc Catapult/Genesis Keyboard/SamsungKeybd/catakybd.SRC.V1`,
`ref: Keyboard.zip Keyboard/Genesis/GenesisDihShin/catakybd.SRC`,
`ref: Keyboard.zip Keyboard/Genesis/GenesisQTronix/catakybd.SRC`,
`ref: catapult.tar.gz Catapult/Box-16bit-Feb96/Box/Genesis/Hardware/controls.c`,
`ref: catapult.tar.gz Catapult/Box-16bit-Feb96/Box/OS/Database/DBConstants.h`)
[SpritesMind discussion](https://gendev.spritesmind.net/forum/viewtopic.php?start=15&t=2556).

After the initial TH edge, the console advances each nibble by toggling
TR. The peripheral changes TL to match TR when the data is ready. Raising
TH ends the exchange and the keyboard returns to its idle signature.
The vendor protocol describes settling on the order of a few microseconds.
The client inserts short instruction delays and bounds its waits with
100 poll iterations. The archived client schedules reads every four
video fields and periodically redetects the keyboard, about every two
seconds at 60 fields per second. Those figures describe the software.
Minimum pulse widths, production-device acknowledgment delays and the
effects of polling with other controllers remain hardware questions.
(`official (vendor source)`,
`ref: MiscCatapult.zip Misc Catapult/Genesis Keyboard/Genesis Keyboard Protocol`,
`ref: catapult.tar.gz Catapult/Box-16bit-Feb96/Box/Genesis/Hardware/controls.c`)

## Reads

After the four-nibble ID, the next TR falling edge requests a count
nibble from 0 to 15. Zero means no bytes and therefore no type byte.
For nonzero lengths, the count includes a type byte. Each byte travels
high nibble first, with TR high for the high nibble and low for the low
nibble. The client queues type `00` bytes as key codes and other types
as status. The reviewed firmware builds emit type `00`. They preserve
staged key data for discovery-only reads and clear the staged packet
after transferring it or aborting during the byte-transfer loop. The data-phase
behavior does not establish the response of unexamined retail revisions
or host queue overflow.
(`official (vendor source)`,
`ref: Keyboard.zip Keyboard/Genesis/GenesisDihShin/catakybd.SRC`,
`ref: Keyboard.zip Keyboard/Genesis/GenesisQTronix/catakybd.SRC`,
`ref: catapult.tar.gz Catapult/Box-16bit-Feb96/Box/Genesis/Hardware/controls.c`)

The payload carries PC/AT Set 2-style make and break codes. A press of
A produces `1C`. Release adds the `F0` prefix. Extended events may
use `E0`, including `E0 F0` for an extended release. The OS uses a
keymap to turn codes into text and updates modifiers from the scan
stream. The firmware also has repeat and matrix-specific behavior.
These findings describe the wire encoding. The individual key mappings
and regional variants need separate verification.
(`official (vendor source)`,
`ref: Keyboard.zip Keyboard/Genesis/GenesisDihShin/catakybd.SRC`,
`ref: Keyboard.zip Keyboard/Genesis/GenesisQTronix/catakybd.SRC`,
`ref: catapult.tar.gz Catapult/Box-16bit-Feb96/Box/Genesis/Hardware/controls.c`)

## Writes and lock LED

After receiving the third ID nibble the console takes over D0–D3
and presents zero for the next TR rising edge. The keyboard samples
the bus as input and uses the zero to select write mode, acknowledging
that slot with TL high. The console puts the byte-count nibble on
the following falling edge. The Genesis client sends count `2`,
type `00` and one command byte per transaction, high nibble first.
The reviewed firmware consumes the type field and queues the command
bytes. On completion the console releases D0–D3 and restores TH/TR
high.
(`official (vendor source)`,
`ref: MiscCatapult.zip Misc Catapult/Genesis Keyboard/Genesis Keyboard Protocol`,
`ref: Keyboard.zip Keyboard/Genesis/GenesisDihShin/catakybd.SRC`,
`ref: catapult.tar.gz Catapult/Box-16bit-Feb96/Box/Genesis/Hardware/controls.c`)

- The client queues `FF` as a reset command. In the reviewed firmware
  it is consumed without a reset action or an AT-style acknowledgment
  byte.
- The client sends `ED` followed by a separate argument transaction.
  The firmware waits for the argument and uses D2 to control the Caps
  Lock LED. The client supplies three lock bits, but these firmware
  builds only apply the Caps Lock bit.
- The Dih Shin build also handles `E1` with an argument for break-code
  reporting, `E5` for repeat delay and `EA` for repeat interval. The
  Genesis client path reviewed here sends reset and LED commands.

These command effects have confidence `official (vendor source)`.
(`ref: Keyboard.zip Keyboard/Genesis/GenesisDihShin/catakybd.SRC`,
`ref: Keyboard.zip Keyboard/Genesis/GenesisQTronix/catakybd.SRC`,
`ref: catapult.tar.gz Catapult/Box-16bit-Feb96/Box/Genesis/Hardware/controls.c`)

## Provenance

The research agent read Catapult's original client, protocol notes,
keyboard tester and both Genesis keyboard firmware sources from the
[public compilation](https://github.com/Cinghialotto/xband/tree/bd4caa16fb400c129fc82a6ede5b106f8c9ad82c)
on 2026-12-11. Under the
[original-vendor-source rule](../../process/CLEAN-ROOM.md), the exposed
agent is ineligible to implement the XBAND keyboard. No reviewed build
was identified as a Brazilian Mega Net 2 keyboard or client.
Survey ·
[U-0594](../../unknowns/U-0594-md-xband-keyboard-wire-variants.md)
