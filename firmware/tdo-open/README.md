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
| Display list and message buffer | §8.3 | Installed at cold boot and kept through kernel entry |
| `MCTL` refresh bits, `SLTIME`, `ADBIO` pins, video encoder | §8.1 to §8.3 | **Owed.** The ROM leaves the reset values (U-3817 and U-3818) |
| Resident service table at `0x200`, 11 slots | §6 | Done. Slot 3 answers 60 for tag `0x10001` and 0 for tag `0x30002`, and "unknown tag" for the others, as slot 4 does for every tag. Slots 7 to 9 return 0 |
| Low words `0x28`, `0x2C`, `0x30`, `0x38` | §5.4 | Done |
| Kernel entry, boot form by kernel version | §5.1 to §5.3 | The loader calls `enter_kernel` after placement |
| Loader, including the module search checks | §4.1 to §4.4, §4.7 | `load_system` takes components already in memory. Tests enter it through a patched copy |
| Drive start, label, record table, screens | §3 | **Owed** (cut T5). The ROM parks after the cold setup |
| Warm DIPIR | §7 | Entry and return only. Every request answers 1. **Owed** (cut T6): latch decode, digest of the booted disc, hard reset |

Until the drive reader can call the loader, the ROM is selectable only by an explicit call of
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

## Loader

`load_system` takes the two system components as the drive reader will leave
them in a scratch area (R0 and R1: component `0x07` and its size; R2 and R3:
component `0x10` and its size, or 0; R4: the lowest address of the scratch
area). It fills a table of four files (helper code, kernel, operator,
filesystem), checks it, copies and clears, and jumps to `enter_kernel`.

Every file goes to **the address stored in front of it**, for fixed and
relocatable kernels alike (§4.3, recommended rule). The ROM does not choose
addresses the way the stock loader does for a relocatable kernel.

Every placed file must be word aligned, lie above the resident part, end at
or below the scratch area and overlap no other file. The kernel also needs
10 KiB of room directly below it for its stacks (§5.1), and that room is
part of the checks. A failed check returns 1 before anything is copied.
After the copy, each file is cleared from its stored end to the start of the
nearest file above it, and the highest one to the end of its memory size.

The kernel's relocation word at `0x04` determines how it finds its modules
(§4.2, §4.3, §4.7). A fixed image has a NOP and may have empty names.
For a BL, the helper must fit below the kernel stacks, where its memory
stays reserved for the session (§5.4). The operator and filesystem must
follow the kernel in that order on 32 KiB page boundaries. The gap after
the operator's memory image must fit its stack. The names at `0xC0` must match `Operator`
and `FileSystem` respectively, ignoring ASCII case and stopping at the NUL.
The loader refuses other relocation encodings. These are structural checks
inferred from the documented kernel search.

## Display at kernel entry

The kernel enables video before installing its own list (§8.3, observed).
The ROM clears the 320 × 240 × 16 message buffer at `0x002C0000` with 75
SPORT flash writes and places its list immediately above it at `0x002E5800`.
It writes the MADAM head last and leaves both DMA gates off at cold boot.

The list keeps bitmap DMA off for the first 16 lines, including the kernel's
SPORT window. It loads a linear RGB555 palette on black, displays 240 lines
from the packed buffer and links to a blank entry pointing to itself.
This is the project's NTSC layout. The stock list and encoder setup remain
unknown (U-3818).

The transfer format and timing come from the in-tree hardware specifications
(`official` for the register and command formats, model timing for the
forced transfer).

- [MADAM](../../crates/top-madam/src/lib.rs) register map and notes 14–16
- [CLIO](../../crates/top-clio/src/lib.rs) note 11

## Resident part

The block between `res_start` and `res_end` is copied to `0x200` at cold boot
and stays there for the session. It holds the service table, the services,
the ROM's empty record table, the boot data, a 132-byte label buffer and a
2 KiB stack. It ends at `0xB34`, below the `0xD800` limit of fixed kernels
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

[`open_rom_tests.rs`](../../crates/top-machine-tdo/src/open_rom_tests.rs)
checks the class and digest, cold setup, buffer bounds and pixel output
across two fields. Loader tests use synthetic versions 20, 23 and 24 to
check placement, clearing, registers and display handoff. Rejection cases
check the return value and that the destination memory stays untouched.
The tests patch a copy of the image so the parked branch calls the loader.
Update the pinned offsets of `park` and `load_system` if they move.
