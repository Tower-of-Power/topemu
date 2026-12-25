# Open Jaguar CD ROM: resident CD BIOS

An original replacement for the call table that the Jaguar CD unit installs at `$3000`. It is the first part of [#2338](https://github.com/Tower-of-Power/topemu/issues/2338). **Nothing in TopEmu uses it yet, and it cannot start a disc.**

Its author worked from the [call list](../../crates/top-core/src/jag/cd_bios.rs), the [CD boot specification](../../docs/specs/jag/cd-boot.md) and the [Butch specification](../../crates/top-butch/src/lib.rs). Those now include what Atari's revision 4.05 does, read from its installed code, under the [clean-room policy](../../docs/process/CLEAN-ROOM.md). No code comes from it.

## What works

| Call | State |
|---|---|
| `CD_setup`, `CD_mode`, `CD_ack`, `CD_jeri`, `CD_spin`, `CD_stop`, `CD_mute`, `CD_umute`, `CD_paus`, `CD_upaus`, `CD_osamp`, `CD_getoc`, `CD_switch` | Written |
| `CD_read` | Seek only (bit 31 of D0). A data read reports an error |
| `CD_uread`, `CD_ptr` | Written, but no data arrives before the GPU part exists |
| `CD_init`, `CD_initm`, `CD_initf` | Return without doing anything. The pointer at `$3074` stays 0 |

Still to write: the GPU interrupt code behind the three init calls and data reads, then the loader. The repository has no assembler for the GPU.

## Taken from revision 4.05

The image reports `$0405`, so it follows that revision where the manual differs. The word at `$3E00` is **0 after an error reply and 1 after any other**, the opposite of the manual. A drive that accepts a pause with `$0400` leaves 0. `CD_setup` takes the unit's ROM off the bus, and `CD_jeri` turns the FIFO feed on.

## Choices

These differ from the original or are not covered by the documents. They are TopEmu's choices, not behaviour of the original.

- `CD_ack` without a pending command returns at once with success.
- A call waits when its wait flag is anything but 0.
- `CD_setup` waits for the drive's answer and leaves the route to Jerry off.
- `CD_getoc` writes `$FFFF` as the first word when the drive has no directory.
- `CD_switch` notices the lid by asking the drive to spin up until that fails, then until it works. The drive's own lid status is U-2863.
- The calls keep every register outside their documented list (U-3762) and use at most 64 bytes of stack.

## Build and check

```sh
firmware/jag-open-cd/build.sh OUTPUT.bin
```

This needs the m68k-elf Binutils 2.44 from `tools/build-x32-binutils.sh`. The script checks the image against [sha256](sha256). After a change to the source, update that file.

`check.py OUTPUT.bin` runs every call on a 68000 against a small model of the drive. It needs the `unicorn` Python package (last run with 2.1.4). The model has no timing. The calls have not run on TopEmu's Jaguar core or on a console.

## License

[MPL-2.0](../../LICENSE).
