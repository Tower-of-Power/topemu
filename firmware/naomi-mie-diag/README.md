<!-- SPDX-License-Identifier: MPL-2.0 -->
# NAOMI MIE diagnostic program

A small Z80 program for the Sega 315-6146 MIE, written for TopEmu. The
`naomi_diag` set uses it, so the NAOMI driver runs a real MIE program in tests
that have no Sega file.

It is not a replacement for Sega's 315-6146 program. It has its own command
set, and a game or a NAOMI boot EPROM cannot use it. A set that names the
315-6146 is refused when the file is missing.

## Commands

The first word of a Maple frame is the usual header: command, recipient,
sender, number of payload words. Payload bytes are counted from the first byte
after the header.

| Command | Payload | Reply |
| --- | --- | --- |
| `D0` | none | `08`: GPIO port 5, JVS sense (port `91`), analog channel 0, `00` |
| `D1` | EEPROM byte address | `08`: the byte |
| `D2` | EEPROM byte address, value | `07`, no payload |
| `D3` | number of bytes (at most 27), then a JVS packet as it goes on the wire | `07`, no payload |
| `D4` | none | `08`, 15 payload words: number of bytes (at most 59), then what the JVS line received |
| other | | `FD`, no payload |

The reply to `D4` has 16 words, so the program sends it in two parts of eight.

Two commands start work that takes longer than their reply:

- `D2` returns before the EEPROM has finished programming. Wait for the write
  time of the part before the next EEPROM command.
- `D3` returns before the JVS device answers. A Maple host can wait for a
  reply for at most 1.31 ms and a JVS exchange can take longer, so the program
  splits it. Wait, then send `D4`. A count of zero means that nothing has
  arrived.

A reset pattern gets no reply.

## Building

The build needs GNU Binutils 2.44 for `z80-elf`
(`tools/build-x32-binutils.sh --z80`). Give an output path outside the source
tree:

```sh
firmware/naomi-mie-diag/build.sh /path/to/diag.bin
```

The script checks the result against [sha256](sha256). The same bytes are in
`crates/top-arcade/src/romset/naomi/mie_diag.rs`, so a normal Cargo build needs
no assembler. After a change to [diag.s](diag.s), update `sha256`, that array
and the hashes of its set entry.
