# TopEmu open Jaguar CD ROM

An original 256 KiB expansion ROM for the Atari Jaguar CD unit, implementing [#2338](https://github.com/Tower-of-Power/topemu/issues/2338): the cold-boot loader (cut J7) and the 19-call resident CD BIOS 4.05 with its three GPU interrupt routines (cut J8).

It starts behind TopEmu's [open console ROM](../jag-open/README.md) through the cartridge-format header at `$800400`. A stock console ROM refuses it because it carries no vendor startup signature. No disc authentication is performed or claimed.

Its author worked from the [call list](../../crates/top-core/src/jag/cd_bios.rs), the [CD boot specification](../../docs/specs/jag/cd-boot.md), the [Butch specification](../../crates/top-butch/src/lib.rs), and the shared Jaguar RISC decoder (`crates/top-jrisc`), under the [clean-room policy](../../docs/process/CLEAN-ROOM.md). No code comes from any external source.

## Layout

| File | Role |
|---|---|
| `jrisc_asm.py` | Small zero-dependency Python assembler for Jaguar GPU (JRISC) code |
| `gpu_init.s` | GPU IRQ1 handler for `CD_init` (standard transfer, `<= 224` bytes, clobbers bank-0 `R28–R31`) |
| `gpu_initf.s` | GPU IRQ1 handler for `CD_initf` (fast burst transfer, `<= 216` bytes, clobbers bank-0 `R18–R31`) |
| `gpu_initm.s` | GPU IRQ1 handler for `CD_initm` (16-long marker search + circular buffer, `<= 336` bytes, clobbers bank-0 `R28–R31`) |
| `gpu_idle.s` | Minimal GPU idle loop run while the loader reads the boot track |
| `bios.s` | Resident CD BIOS 4.05 at `$3000` (`<= $9F0` bytes, `$0405` at `$3004`, `$3072` variant, `$3074` GPU block pointer, `$3E00` `err_flag`) |
| `stage2.s` | DRAM loader stage at `$3A00–$3DFF` (STOP list at `$3AF0`, resident interrupt handler at `$3B00`, TOC read to `$2C00`, 5-attempt boot track loader, documented entry state) |
| `loader.s` | 256 KiB expansion ROM at `$800000` (header at `$800400`, entry at `$802000`, non-red refusal screens using `../jag-open/font.inc`) |

## What works

- **All 19 CD BIOS 4.05 calls** at `$3000`: `CD_init`, `CD_mode`, `CD_ack`, `CD_jeri`, `CD_spin`, `CD_stop`, `CD_mute`, `CD_umute`, `CD_paus`, `CD_upaus`, `CD_read` (both Just Seek and GPU data reads), `CD_uread`, `CD_setup`, `CD_ptr`, `CD_osamp`, `CD_getoc`, `CD_initm` (linear and circular buffers), `CD_initf`, and `CD_switch`.
- **Cold-boot loader:** copies the resident BIOS to `$3000` and DRAM stage to `$3A00`, leaves `$2404` (Memory Track) and `$4000+` untouched, reads the TOC to `$2C00`, refuses missing discs, single-session audio discs, and unreadable boot tracks with a clear non-red message, loads boot code to any valid DRAM address (`$4000`, `$050000`, or above 64 KiB within DRAM) via `CD_initm` + `CD_read`, and enters the boot track in the documented state of `docs/specs/jag/cd-boot.md`.

## Taken from revision 4.05

The image reports `$0405`, so it follows that revision where the manual differs:

- The word at `$3E00` (`err_flag`) is **0 after a `$04xx` error reply and 1 after any other**, the opposite of the manual and revision 2.0. A drive that accepts a pause with `$0400` leaves 0.
- `CD_setup` takes the unit's ROM off the bus (`BUTCH` bit 18 clear), and `CD_jeri` turns `FIFO_FEED` on.
- `CD_osamp` sends `$7001`, `$7002`, or `$7003` (clamping arguments above 2).
- `CD_init`, `CD_initf`, and `CD_initm` install the GPU IRQ1 vector at `$F03010`, store the block address at `$3074` and variant at `$3072`, and set bit 5 in `G_FLAGS`.

## Choices

These differ from the original or are not covered by the documents. They are TopEmu's choices, not behaviour of the original.

- `CD_ack` without a pending command returns at once with success.
- A call waits when its wait flag is anything but 0.
- `CD_setup` waits for the drive's answer and leaves the route to Jerry off.
- `CD_getoc` writes `$FFFF` as the first word when the drive has no directory.
- `CD_switch` notices the lid by asking the drive to spin up until that fails, then until it works (U-2863).
- `CD_uread` turns off both `FIFO_FEED` and Butch's low-word interrupt enables so a stopped transfer cannot keep interrupting.
- The boot loader accepts both `' '` (retail) and `'!'` (homebrew) as the 32nd byte of `"ATARI APPROVED DATA HEADER ATRI"`, retries up to 5 times alternating 6 frames early with the track's start frame, and allows boot executables larger than 64 KiB up to `$1FF000` (U-3876).
- The calls keep every register outside their documented `Uses` list (U-3762) and use at most 64 bytes of stack.

## Build and check

```sh
firmware/jag-open-cd/build.sh OUTPUT.bin          # 256 KiB expansion ROM
firmware/jag-open-cd/build.sh --bios OUTPUT.bin   # standalone $3000 resident BIOS
```

This needs Python 3 and the m68k-elf Binutils 2.44 from `tools/build-x32-binutils.sh`. The script runs `jrisc_asm.py --self-test` and checks both images against [sha256](sha256). After a deliberate change, update [sha256](sha256) and `crates/top-core/src/jag/open_cd.rs`.

- `check.py BIOS.bin` exercises the 68000 side of all 19 calls against a small drive model (`unicorn` Python package).
- Host tests in `crates/top-core/src/jag/open_cd_tests.rs` run the full 256 KiB image on TopEmu's Jaguar core: cold boot behind `firmware/jag-open`, entry state at `$4000` and `$050000`, live GPU transfers via `CD_init`, `CD_initf`, `CD_initm` (linear and circular), all non-lid BIOS slots, single-session refusal, and unreadable boot track refusal. It has not run on a console.

## License

[MPL-2.0](../../LICENSE).
