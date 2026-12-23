<!-- SPDX-License-Identifier: MPL-2.0 -->
# TopEmu open 3DO boot ROM

A project-owned replacement for the console ROM of the first 3DO target (the
FZ-1 USA board: discrete chipset, NTSC, no second ROM). It is written from
the [boot specification](../../docs/specs/3do-open-firmware-boot.md) and from
the hardware specifications in the source headers of the repository. Its
author read no vendor source, no firmware disassembly and no other
replacement firmware.

The image is 1 MiB of big-endian ARMv3 code linked at `0x03000000`. It loads
media **without a signature check**. For that reason it is a firmware class
of its own in the machine identity (`TdoFirmwareClass::TopEmuOpenRom`, bound
to the digest in [sha256](sha256)), and a session on it refuses the integrity
claims. It is never presented as stock firmware, and it is not the fixture
class `OpenFirmware`.

## State

| Part | Specification | State |
| --- | --- | --- |
| Reset, cause decode, overlay exit | §7.2, board notes 1 and 8 | Done |
| Cold hardware state: interrupt enables, `AUDOUT`, `HDELAY`, `MSYSBits` | §8 | Done for the values our specifications give |
| `MCTL` refresh bits, `SLTIME`, `ADBIO` pins, video encoder, display list | §8.1 to §8.3 | **Owed.** Stock values are U-3817 and U-3818; the ROM leaves the reset values |
| Resident service table at `0x200`, 11 slots | §6 | Done. Slots 3 and 4 answer "unknown tag" for every tag |
| Answers for tags `0x10001` and `0x30002`, result of slots 7 to 9 | §6 | **Owed**, [U-3889](../../docs/unknowns/U-3889-tdo-resident-service-reply-form.md) |
| Low words `0x28`, `0x2C`, `0x30`, `0x38` | §5.4 | Done |
| Kernel entry, boot form by kernel version | §5.1 to §5.3 | Done as the routine `enter_kernel`. Nothing calls it yet |
| Drive start, label, record table, loader, placement, screens | §3, §4 | **Owed** (cut T5). The ROM parks after the cold setup |
| Warm DIPIR | §7 | Entry and return only. Every request answers 1. **Owed** (cut T6): latch decode, digest of the booted disc, hard reset |

Until the loader exists, the ROM is selectable only by an explicit call of
`TdoFirmware::topemu_open_rom()`. No launch path picks it when vendor
firmware is missing, because it would replace a clear "firmware missing"
message with a black screen.

## Boot form table

The form in which a kernel is entered depends on its version
([U-3885](../../docs/unknowns/U-3885-tdo-kernel-entry-form-by-version.md)).
`enter_kernel` takes it from the table `entry_forms` in `boot.s`. A row holds
the first major version it applies to, the value of R6, and what R7 points to
(0: the volume label, 1: the boot data). Rows go from the newest version
down. A new finding about a version is one new row.

| First major version | R6 | R7 |
| --- | --- | --- |
| 24 | `0x101` | Boot data |
| 0 | `0x100` | Volume label |

The version is the byte at offset `0x94` of the kernel image and the revision
the byte at `0x95`: the item node at the start of the 3DO header (§4.2, and
§1 of the [Portfolio debugging specification](../../docs/specs/3do-portfolio-os-debug.md)).

## Resident part

The block between `res_start` and `res_end` is copied to `0x200` at cold boot
and stays there for the session. It holds the service table, the services,
the ROM's empty record table, the boot data, a 132-byte label buffer and a
2 KiB stack. It ends at `0xB14`, below the `0xD800` limit of fixed kernels
(§4.3). Its code is position independent.

## Build

```sh
firmware/tdo-open/build.sh OUTPUT              # the 1 MiB image
firmware/tdo-open/build.sh --rust crates/top-tdo/src/open_rom.rs
```

The script uses the pinned GNU Binutils 2.44 of the open GBA BIOS
(`tools/build-gba-binutils.sh`); no other tool is needed. `--rust` checks the
image against [sha256](sha256) and writes the bytes that the workspace
compiles, so no build of the workspace needs an assembler. After a change of
`boot.s`: build the image, update `sha256` with its SHA-256, run `--rust`,
and update the two resident addresses in
`crates/top-machine-tdo/src/open_rom_tests.rs` if they moved.

## Tests

`crates/top-machine-tdo/src/open_rom_tests.rs`: class and digest, the
resident table after a cold boot, the low words and the parked state.
