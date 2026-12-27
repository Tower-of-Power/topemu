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
| Loader, including the module search checks | §4.1 to §4.4, §4.7 | `load_system` is entered by `boot_disc` after component reads, and unit tests also enter it directly |
| Drive start, disc checks, label search, boot record table and component reads | §3, §4.1, §5.3, §8.2 | Done (`boot_disc`). Polls unit 0 over XBUS, clears cold media-access via DIPIR, validates single-track Mode 1 OperaFS discs, loads `0x07`/`0x10` (or `0x0F`-only for kernel `0.0`) and `0x17` permissions, and enters `load_system`. |
| Cold refusal screens | §3.4, §8.3 | Done. The ARM draws the reason in the message buffer and waits for reset. |
| Warm DIPIR | §7 | Internal drive on the FZ-1. Checks both latches, compares boot metadata, recovers from transport errors and uses the watchdog for hard reset. External drives are outside this target. |

The ROM is selectable only by an explicit call of
`TdoFirmware::topemu_open_rom()`. No launch path picks it when vendor
firmware is missing.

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

## Drive reader and disc boot path

After `setup_display`, cold boot calls `boot_disc`. It selects XBUS unit 0,
clears any active DIPIR latch or cold media-access flag (`MDAFF`) by
acknowledging `POLL` bit 7 and cycling `CSTATBITS` `SOFTRES | CLRDIP`
(`0x30`), probes the drive (`0x83`), spins it up if stopped (`0x02`), and
sets 2,048-byte Mode 1 cooked blocks and double speed (`0x09` pages `0x00`
and `0x03`, §8.2).

It then checks the disc class (§3.4) via `0x8B` (disc type `0`, tracks
`1..=1`), `0x8C` (track 1 data flag), and `0x8D` (single session), searches
for the 132-byte OperaFS volume label in the §3.1 order (`First`,
`First + 225`, `First`, `First + 225 + 32,786`, advancing only on a read
error), validates the six sync bytes, structure version `1`, block size
`2,048` and volume block count `>= 2`, copies the label into `res_label`,
and reads the boot record table at `label_frame + 1` (§3.2).

The table parser enforces a terminator before byte `1,952` and at least two
records before it, takes the first subsystem `0x0F` record for each of
`0x07` (OS), `0x10` (helper code), `0x0F` (old-form helper marker), and
`0x17` (device permissions word written to `res_boot_data + 8`), validates
component offsets and sizes against both the volume block count and disc
lead-out without overflow (§4.7), reads the components via XBUS PIO into
upper DRAM top-down from `0x00200000` (bounded at or above `0x000A0000`),
and calls `load_system`. Every XBUS poll loop checks `POLL_MEDIA` (`MDAFF`)
and uses a bounded iteration timeout (`POLL_TIMEOUT = 65,536`, ~0.84 s
status poll / ~1.21 s empty data poll under reset `SLTIME = 0`, ~301–427 ms
at fastest programmable ROM timing), `load_system` rechecks `POLL_MEDIA`
immediately before entering the kernel (returning `2` so `boot_disc` exits
with `BOOT_NO_DISC`), and `boot_disc` installs a temporary RAM data-abort
handler at `0x10` (cleared on exit and before `load_system`) so even a
mid-command `CLIOT` abort from a tray change recovers cleanly without
hanging.

## Cold refusal screens

When no bootable disc is present or validation fails, `boot_disc` clears
`res_label` and `res_boot_data + 8` and returns a reason in `R0`. For code 5
it also returns the OS-present bit in `R1` so the screen names the first
missing component.

| `R0` | Constant | Condition | Message |
| --- | --- | --- | --- |
| `1` | `BOOT_NO_DISC` | Door open, no disc, media change or drive command error | INSERT A 3DO DISC |
| `2` | `BOOT_NOT_3DO_DISC` | Non-zero disc type, multi-track, audio track 1, or multisession | NOT A 3DO DISC |
| `3` | `BOOT_BAD_LABEL` | All label candidates unreadable, or first readable block invalid | VOLUME LABEL ERROR |
| `4` | `BOOT_BAD_TABLE` | Boot record table unreadable, missing terminator before byte 1,952, or fewer than two records | BOOT TABLE ERROR |
| `5` | `BOOT_MISSING_COMP` | Missing `0x07` | MISSING DISC OS |
| `5` | `BOOT_MISSING_COMP` | OS present but neither `0x10` nor `0x0F` | MISSING HELPER CODE |
| `6` | `BOOT_BAD_COMP` | Component offset/size out of range, exceeds scratch DRAM, or read error | COMPONENT ERROR |
| `7` | `BOOT_LOAD_FAILED` | `load_system` rejected component structure, placement, or module names | SYSTEM LOAD FAILED |

`show_status` uses the ROM's own 5 × 7 lettering for the TopEmu title,
message and reset prompt. It writes pairs of identical RGB555 pixels to
the cleared buffer (MADAM note 1), then enables just the CLUT and video
DMA gates in `MCTL`. The ROM parks with `R0` intact. Changing media at
this screen requires a reset to retry. A successful boot skips the renderer
and hands the kernel the blank buffer with the gates still off.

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

- [MADAM](../../crates/top-madam/src/lib.rs) register map and notes 1, 14–16
- [CLIO](../../crates/top-clio/src/lib.rs) note 11

## Resident part

Cold boot copies `res_start` up to `res_stack` to `0x200`. The service table,
position-independent stubs, empty ROM record table, boot data, 132-byte
label, disc digest, abort target and 2 KiB sector buffer stay resident.
The 2 KiB descending stack above them ends at `0x133C`, below the `0xD800`
limit of fixed kernels (§4.3). The loader reserves the whole range.

## Warm DIPIR

The kernel driver acknowledges media access through `POLL` and requests
`SOFTRES | CLRDIP`. On reset the ROM acknowledges `DIPIRES`, ends the
overlay through its reserved word and enters slot 0 (§7.1–§7.3). The
ROM's own cold resets return immediately while the kernel pointer at
`0x28` is zero, keeping the cold reader's stack and vector live.

With a kernel running, the service uses its resident stack and borrows
only the data-abort vector at `0x10`. It restores the vector, supervisor
stack, working registers and reset link, enables both video gates, and
returns through the saved supervisor status. The abort stack, timer slack
and ROM bank stay untouched. An abort during a command clears the MADAM
fault and takes the same retry path as a failed transfer.

| Condition, in decision order (§7.4) | Result |
| --- | --- |
| Both Green latches zero | 1, continue without probing |
| Launched with neither the data nor the discless permission | Hard reset immediately |
| Neither old-device latch names the internal drive | 0, retry. The board has no external drive to eject |
| Command error, failed read, new media change or bus abort | Reset the drive via `POLL`, rearm the latch and return 0 |
| Open tray or empty drive | 3, no disc |
| Launched with a permitted change | 2 for a data label, otherwise hard reset |
| No usable disc system before launch | Restart via `0x30` for the ROM refusal screen |
| Boot metadata matches before launch | 1, continue without reloading components |
| Other bootable disc before launch | Hard reset, even for the same kernel version |

Both paths use `read_metadata` for the drive setup, label search and
record parser. The open ROM uses 32-bit FNV-1a over the 132 label bytes
followed by every 32-byte record through the terminator. It excludes
signature and padding bytes. The digest detects changes and can collide.
It makes no integrity claim. A refused boot clears it. Warm reads never
replace the boot label, digest or permissions.

For launched applications the open ROM accepts both documented data
flags (`0x01` and `0x04`) on a valid label without requiring a boot table.
This is a compatibility choice. The retail bit is still
[U-3888](../../docs/unknowns/U-3888-tdo-data-disc-flag-value.md).

The service counts transitions of `VCNT.F0` for the 300 ms settling delay
and the 100 ms local reset plus 600 ms recovery after an error. It allows
one partial field before counting full NTSC fields. On hard reset (§7.5)
the ROM drives the audio enable low, arms `WDOG` once and holds `EXPRST`
until watchdog rollover resets the board and releases the bus.

These paths follow the [boot specification](../../docs/specs/3do-open-firmware-boot.md)
§7 (vendor contract, with the open ROM comparison and reset policy inferred),
[CLIO](../../crates/top-clio/src/lib.rs) notes 11, 12, 15, 17 and 18
(registers and model timing), and [drive](../../crates/top-machine-tdo/src/drive.rs)
notes 1 and 2 (unit selection and local reset).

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
and update the pinned addresses in
`crates/top-machine-tdo/src/open_rom_tests.rs` if they moved.

## Tests

[`open_rom_tests.rs`](../../crates/top-machine-tdo/src/open_rom_tests.rs)
checks the class and digest, cold setup, buffer bounds and pixel output
across two fields, end-to-end unpatched boot from synthetic OperaFS discs
(relocatable v24 with `0x17` permissions, v23, fixed v20, `0x0F`-only kernel
`0.0`, §3.1 read-error fallback vs readable-garbage rejection, stopped-spindle
spin-up, and all `BOOT_*` refusal codes), and direct loader checks on
synthetic components. Each refusal checks the full message buffer. The
insert-disc test also checks the colours and lit rows on both fields.
Warm tests issue a guest reset from a synthetic kernel. They check the
return context and RAM boundaries, both latches, digest coverage, launched
flags, refusal, CLIOT recovery and a replacement boot after natural watchdog
expiry. Update the pinned addresses of `refusal`, `show_status`, `park`,
`glyphs`, `load_system` and `warm_dipir` if they move.
