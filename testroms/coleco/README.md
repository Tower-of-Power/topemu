<!-- SPDX-License-Identifier: MPL-2.0 -->
# ColecoVision test cartridges

Seven small Z80 programs we wrote to check the console board. They contain no
commercial code or data. They have run on TopEmu only, with a stand-in for the
console's ROM; no run on a console has been recorded.

```sh
testroms/coleco/build.sh OUTPUT_DIR
```

This needs Python 3 and the Z80 tools of GNU Binutils 2.44
(`tools/build-x32-binutils.sh --z80`; `TOP_X32_SDK` selects another prefix). It
writes one `.col` file per program and checks `images.txt`, the same images as
text. The tests in `crates/top-machine-coleco/src/program_tests.rs` run from that
listing, so they need no assembler. After a change to a source, run
`build.sh --update OUTPUT_DIR`.

## Reading the screen

The first block of numbers is what the program saw, eight bytes to a row. The
second block is what it expected. Green means they agree and red that they do
not. Dark blue is a measurement without an expectation. Yellow means the program
waits for the controller. The same list is at `$7010`, its length at `$7002`,
and `$7000` holds `$A5` once the program is done.

| Program | What it checks | Setup |
|---|---|---|
| `decode` | RAM mirrors, reads nobody answers (U-4003, U-4008), video port mirrors | none |
| `controls` | both strobes of the controller latch at their first and last address, and the port mirrors | hold up, the left button and key 1 in port 1; nothing in port 2 |
| `spinner` | one interrupt per encoder pulse, with D7 high and D4 low | Super Action Controller in port 1; turn the roller one way |
| `banks` | bank latch of a 128 KiB MegaCart | MegaCart board |
| `activision` | bank latch of the 64 KiB Activision board | that board |
| `module` | detection of the Super Game Module, its two RAM areas and its sound chip | with and without the module |
| `stall` | length of a sound chip write (U-4001) | none |

Values after the expected ones are not judged. In `banks` the last one is 2 if a
write selects a bank and 5 if not (U-4004). In `spinner` they are the pulses with
D5 low, which tells the way the roller turned, and D7 a millisecond or so after
the last pulse (U-4009).

## Length of a sound chip write

`stall` runs three loops for 32 fields each and counts their turns. A turn is
sixteen instructions under test and 28 clocks of loop. The list has the three
counts, each low byte first: with `NOP`, with `OUT` to a port nobody decodes, and
with `OUT` to the sound chip.

An NTSC field is 59,736 processor clocks. The frame interrupt takes about 92 of
them in our stand-in ROM; the console's own ROM may take a few more. One
instruction then takes

```text
clocks = (32 * (59736 - 92) / count - 28) / 16
```

`NOP` should give 5 clocks and `OUT` 12: the documented times plus the wait of
each opcode fetch. What the sound chip's `OUT` takes beyond 12 is the stall. TopEmu
gives 32, the value of two reference emulators and near the data sheet's. A count
that is off by one changes the result by less than 0.02 clocks.

On a 50 Hz console a field is 71,364 clocks.
