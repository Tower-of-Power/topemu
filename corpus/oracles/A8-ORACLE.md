# Atari 8-bit headless comparison oracles

Altirra 4.40 and the Altirra Hardware Reference Manual remain the behavioural
references. These captures qualify bounded observations from Atari800 and
MAME. Each signal is single-source for its emulator and build. Agreement on
the synthetic sector payload establishes that the probe ran in both cores.

| Region | Atari800 | MAME |
| --- | --- | --- |
| NTSC | 800XL, 64 KiB, XL OS rev. 2, BASIC disabled | `a130xe`, 128 KiB, XL OS rev. 2 and built-in BASIC rev. C |
| PAL | Atari 800, 48 KiB, original PAL OS-A | `a800pal`, 16 KiB, original PAL OS-A |

Each run boots original firmware with a generated floppy in drive 1. The
first sector contains an original small probe. It calls the OS SIO vector to
read sector 2, records the OS status, and starts an ANTIC display list and a
POKEY channel. Both frontends check the success status and all 128 bytes of
sector 2 before accepting the frame and audio data. The ATR and ATX inputs
contain the same logical sectors. The ATX defines 40 tracks with 18
single-density sectors per track, one clean instance of each sector. Its
angles are synthetic and intended to exercise the reader. Weak data,
duplicate or missing sectors, and physical timing need separate fixtures.

## Observable coverage

| Observable | Atari800 | MAME |
| --- | --- | --- |
| Reset PC and beam | First field, per-instruction monitor PC, ANTIC Y and horizontal cycle in `reset.csv`. `beam.csv` samples the frame boundary through the run. | First field, per-instruction debugger PC and ANTIC VCOUNT in `reset.csv`. `beam.csv` samples PC and VCOUNT at frame notification. Atari800 supplies the horizontal coordinate. |
| SIO transcript | `sio.csv` logs the command signal and the bytes handed across the PIA/POKEY to the virtual drive with firmware patching disabled. Positions are ANTIC coordinates. | `sio.csv` logs PIA PBCTL and POKEY SEROUT/SERIN accesses with frame, VCOUNT and PC. PBCTL writes are register observations. The digest starts at the first COMMAND assertion. A cold-start SERIN read before that assertion varied across PAL runs. Repeated SERIN reads can observe the same byte. Slot `fdc` uses MAME's HLE drive. |
| ATX read | The same probe boots from ATX and verifies the explicit read of sector 2 on NTSC and PAL. | The installed driver's floppy media list exposes ATR, DSK and XFD. The Atari800 ATX runs are the substitute for ATX. |
| Frame | `frame.u8` holds the central 336 × 240 palette-index raster at field 150. | `frame.rgb` holds a dimensions line followed by packed RGB8 at field 100. MAME screen coordinates follow its own raster. |
| PCM | `audio-1ch.s16le` concatenates emulator-generated 48 kHz mono samples through field 150. The library produces samples in memory. | `audio-1ch.s16le` strips the WAV container from the 48 kHz mono board mix through field 100. The host sound output is disabled. |

The SIO recipes expose byte-level or register-level comparisons. For
physical line edges and drive timings, consult the Altirra Hardware Reference
Manual's SIO bus and disk drive chapters, including its recorded Atari 810
sector-read command/ACK timings. Those measurements apply to the documented
drive and configuration. Each frame and PCM digest is local to its witness,
profile and coordinates. There is no cross-emulator pixel mapping or
sample alignment in this fixture.

## Firmware and unavailable profiles

Identify raw inputs by SHA-1. See the [media inventory](A8.md) for other images.

| Role | Bytes | SHA-1 |
| --- | ---: | --- |
| Original Atari 800 PAL OS-A | 10,240 | `6dd53356159a129ed12367beb3b24a771d41adb0` |
| XL OS rev. 2 | 16,384 | `ae4f523ba08b6fd59f3cae515a2b2410bbd98f55` |
| BASIC rev. C | 8,192 | `3693c9cb9bf3b41bae1150f7a8264992468fc8c0` |
| Patched NTSC OS-B dump, excluded | 10,240 | `f1f0741b1d34fb4350cf7cb8ab3b6ea11cdd8174` |

The [preparation script](scripts/a8/prepare.py) verifies the three original
images and builds a rompath in scratch. It stages the XL OS in both the
`a800xl` parent and the `a130xe` set. MAME's installed `-listxml` identifies
`a800xl` as the ROM parent of `a130xe` and lists that OS as a merged member.
MAME 0.289 labels the two PAL OS-A
halves as needing redumps even when their hashes match its ROM table
(`1bd746ea798b723bfb18495a7facca113183d713` and
`d88afae49b08e75943d0258cb580e5d34756414a`). The whole image matches the
original PAL OS-A input used by Atari800.

- MAME `a800` needs the original NTSC OS. The PAL `a800pal` and Atari800 PAL
  captures provide a same-family witness. The NTSC Atari800 XL and MAME
  `a130xe` runs supply NTSC shared-chip observations.
- MAME `a800xl` and PAL `a800xlp` require BASIC rev. B
  (`7ad88dd99ff4a6ee66f6d162074db6f8bef7a9b6`, `co60302a.rom`), absent
  from the supplied firmware. Atari800 800XL is the NTSC XL witness. The
  qualified PAL captures are for the Atari 800 board.
- MAME `xegs` requires its combined ROM
  (`0e0625ab2473f8431640df3ac8af61925760b9b9`, `c101687.rom`), absent
  from the supplied firmware. Use the Altirra Hardware Reference Manual
  for XEGS-specific banking and keyboard behavior. The `a130xe` capture
  covers shared NTSC chips, with no evidence about the XEGS ROM or board.
- Altirra GUI and the Acid800 suite were not run. The analytic and captured
  witnesses are available without launching the reference GUI.

## Reproduce

Use a private working directory outside the checkout. Define `scripts` as
the absolute path of [scripts/a8](scripts/a8), `reference` as a local checkout
of Atari800 at the revision below and `work` as the private directory's
absolute path. Set `pal_osa`, `xl_os` and `basic_c` to the input paths.
Use Bash, Python 3, ca65/ld65, a C compiler and GNU linker with `--wrap`,
Autotools, libmp3lame development files, and the installed MAME binary.
Run captures sequentially. Every case uses a fresh directory.

```bash
cd "$work"
python3 -B "$scripts/prepare.py" "$pal_osa" "$xl_os" "$basic_c"
ca65 "$scripts/probe.s" -o probe.o
ld65 -C "$scripts/probe.cfg" probe.o -o probe.bin
python3 -B "$scripts/media.py" probe.bin

mkdir atari800-src
git -C "$reference" archive c85992c782f0ba04133e437e7d676b9f409c9936 |
    tar -x -C atari800-src
(
    cd atari800-src
    nice -n 15 sh autogen.sh
    nice -n 15 bash ./configure --target=libatari800 --disable-download --disable-netsio
    nice -n 15 make -C src -j2 CFLAGS='-g -O2 -DMONITOR_TRACE' libatari800.a
)
nice -n 15 cc -O2 -Wall -Wextra -Werror -DMONITOR_TRACE -Iatari800-src/src \
    "$scripts/atari800.c" atari800-src/src/libatari800.a \
    -Wl,--wrap=SIO_SwitchCommandFrame,--wrap=SIO_PutByte,--wrap=SIO_GetByte \
    -lmp3lame -lm -o capture-atari800

for region in ntsc pal; do
    for format in atr atx; do
        case_dir="atari800-$region-$format"
        mkdir "$case_dir"
        (cd "$case_dir" && "$scripts/atari800.sh" ../capture-atari800 \
            ../atari800.cfg "$region" "../probe.$format")
    done
done
for driver in a130xe a800pal; do
    mkdir "mame-$driver"
    (cd "mame-$driver" && "$scripts/mame.sh" "$driver" "$work/roms" "$work/probe.atr")
done

sha256sum -c "$scripts/../../a8.sha256"
```

The libatari800 configuration leaves its monitor tracing off. The build flag
enables only the tracer and drops Atari800's default `-Werror` so its
`ULONG` macro redefinition warning does not stop the pinned build. Atari800
has no display or sound-device frontend in this target. The MAME wrapper
uses the null video and sound providers, SDL dummy backends, and an
emulated-time cap of three seconds. On the pinned package, `-sound none`
disables the host output and `-wavwrite` still records the emulated mixer.
Both MAME runs produced repeatable, nonconstant mono PCM. Set `MAME_BIN`
to the packaged executable.

Raw debugger text includes firmware disassembly. Keep that text, staged
firmware, generated media and captures in the private directory and delete
the directory when finished. Commit only recipes, scripts and hashes.

The [SHA-256 manifest](a8.sha256) covers the generated media and five artifacts
per case. All six cases matched across two fresh emulator processes after
normalization.

## References

- [Altirra 4.40 and Altirra Hardware Reference Manual](https://virtualdub.org/altirra.html),
  manual SHA-256 `1909927618a7f4a6771d2dc7ef1785ba9b13453edba57122165f57c1504d1c89`.
- [Atari800 at c85992c7](https://github.com/atari800/atari800/tree/c85992c782f0ba04133e437e7d676b9f409c9936),
  `src/libatari800/api.c`, `src/monitor.c`, `src/pia.c`, `src/pokey.c`
  and `src/sio.c`. Research consulted the library, monitor and serial
  interfaces. The capture frontend uses these hooks and the guest probe is
  project-authored.
- MAME from [Arch Linux's x86_64 package `mame 0.289-1`](https://archlinux.org/packages/extra/x86_64/mame/),
  reporting `0.289 (mame0289-dirty)`, executable SHA-256
  `fcb54790e1837ed653020dc25a4e51d9ba7288d789cf556299d5d4d2cf2f3bc1`.
  The distribution's [tagged build recipe](https://gitlab.archlinux.org/archlinux/packaging/packages/mame/-/blob/0.289-1/PKGBUILD)
  applies system-library and build-path edits plus its Lua 5.5 compatibility
  patch to the upstream `mame0289` tag. The sample hashes qualify that
  package. Firmware identities come from its `-listxml` and media support
  comes from its `-listmedia`. The [pinned driver source](https://github.com/mamedev/mame/blob/83e7f7b5b91124bb5ce351468b944e8415277726/src/mame/atari/atari400.cpp#L2042-L2054)
  was used for comparison. [Debugger docs](https://docs.mamedev.org/debugger/).
