<!-- SPDX-License-Identifier: 0BSD -->
# TopSound Mega Drive homebrew package

The export contains a Z80 player (`driver.bin`), a banked song (`song.bin`),
the 68000 routines (`topsound.s`), and declarations for C (`topsound.h`)
and GNU as (`topsound.inc`). Link the song at cartridge address
`TOPSOUND_SONG_ADDRESS` ($007FF0). The first 16 bytes identify the package,
and the first tick starts at $008000. Keep the blob contiguous in a linear
ROM below $400000 so the player's bank addresses remain valid.

The host boots the 68000, unlocks TMSS where applicable, provides a
supervisor stack and enables VBlank interrupts at the VDP. The host can
keep the 68000 interrupt level masked. The Z80 runs the field service.
The package must match the hardware region. The Z80, YM2612 and PSG are
reserved for TopSound while playing. The routines are synchronous.
Serialize calls and keep them out of interrupt handlers.

## 68000 API

Use the C declarations or call the same labels with `jsr`. The caller
pushes the 32-bit song pointer for `topsound_load_song` and removes it
after the call. Integer results are in D0.L. Treat D0, D1, A0, A1 and
condition codes as caller-saved.

| Call | Effect |
| --- | --- |
| `topsound_init()` | First call. Resets playback and mutes the chips. |
| `topsound_load_song(song)` | Validates the address, ABI and player variant, then stops the current song and installs the supplied package's driver. Returns 0 on success or -1 on invalid input. |
| `topsound_play()` | Starts the loaded song from its first tick. Returns 0 on success or -1 when empty or already playing. |
| `topsound_stop()` | Stops immediately, silences the chips and retains the loaded song. |
| `topsound_status()` | Returns `TOPSOUND_EMPTY`, `TOPSOUND_READY` or `TOPSOUND_PLAYING`. A one-shot returns to Ready after its epilogue. A loop carries the chip state into the next pass. |

The stopped driver keeps BUSREQ granted to the 68000 to hold the Z80 in
place. Play releases the bus. Status briefly requests the bus while
playing. Schedule it within your host BUSREQ budget. The driver requires
exclusive access until Stop or the end of a one-shot, after which the
host can reclaim the audio hardware by reinitializing it.

The idle 68k slot budgets are 492 plain or 189 DAC per NTSC field and
588 plain or 226 DAC per PAL field. The documented load qualification
used H32 forced blank and one eight-word ROM-to-VRAM DMA followed by one
BUSREQ per VBlank. Maximum observed DMA span was 378 MCLK in both regions.
Maximum observed BUSREQ span was 462 MCLK NTSC and 252 MCLK PAL, with
latest release 3,286 and 3,115 MCLK after INT, respectively. These
measurements cover the tested phases only. A bus hold across the Z80
interrupt pulse can drop a tick. The compiler option
`Options::host_reserve` and CLI `--host-reserve N` subtract whole slots
from every field's idle budget. Use a host schedule within the measured
envelope and account for any additional load. Active-display hardware
timing is unqualified (TopEmu U-0924).

## Build the example

Run these commands from this package directory with GNU Binutils
for `m68k-elf` (tested with 2.44).

```sh
m68k-elf-as -m68000 -o example.o example.s
m68k-elf-as -m68000 -o topsound.o topsound.s
m68k-elf-ld -T example.ld --oformat=binary -o example.bin example.o topsound.o
```

The example boots, loads the blob and starts playback on a forced-blank
display. The included runtime, host example and declarations are 0BSD.
The music and samples retain their owners' rights.
