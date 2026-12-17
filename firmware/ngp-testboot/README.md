# Neo Geo Pocket test boot firmware

Only a synthetic test harness may opt into this firmware. Production firmware
resolution must never search this directory, load its built image, or use it
as a fallback. The stub implements the fixture handoff only. It has no BIOS
system calls, interrupt handlers, or watchdog setup. The harness must supply
the two synthetic images explicitly and keep interrupts, watchdog expiry and
other device events out of this smoke test.

| Image | Mapped at | Contents |
| --- | --- | --- |
| `reset.bin` | `0xFF0000` | 64 KiB with reset code at the base and a three-byte little-endian reset vector at `0xFFFF00`, followed by one padding byte |
| `hello.ngc` | `0x200000` | 512 KiB with a 64-byte SNK-format header followed by code and erased flash fill |

The stub sets the interrupt mask to 7 and XSP to `0x6C00`. It programs
CS0 and CS1 for byte-wide, zero-wait cartridge access, leaves CS2 in its
reset mapping, and clears the mailbox. It loads the little-endian entry address from cartridge offset
`0x1C` and jumps there. The harness supplies a trusted, paired fixture with a
valid 24-bit entry stored in that four-byte field. The header includes the
format's recognition string at `0x00` and the Color flag `0x10` at `0x23`.

The result mailbox is one byte at `0x004000` in work RAM. The stub writes
`0x00` for pending and the cartridge writes `0xA5` for pass. Other values
are reserved. A future runner can stop on the pass write or report a timeout
if it never observes it. The hello fixture loops after publishing pass.

The TMP95C061 reset vector is documented in [Toshiba's data sheet, §3.1.1,
printed p. 7](https://bitsavers.trailing-edge.com/components/toshiba/_dataSheet/TMP95c061-ds.pdf).
The cartridge placement, header layout and work RAM range are documented in
[SNK's *NeoGeo Pocket System Program Reference Manual*, rel. 1.0, Main CPU
Memory Map, Software Cassette Recognition Header Information Format, and
Work RAM Area](https://neogeopocket.es/articles/desarrollo-docs/system-programming).
The mailbox address, values, and handoff are TopEmu fixture conventions.

See the [fixture build and byte checks](../../testroms/ngp/README.md).
