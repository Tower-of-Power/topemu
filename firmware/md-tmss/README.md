# Open Mega Drive TMSS boot ROM

This 2 KiB 68000 program boots a cartridge under the Mega Drive TMSS overlay.
It draws **NOT PRODUCED BY OR / UNDER LICENSE FROM / SEGA ENTERPRISES LTD.**
in original 8×8 glyphs designed in the style of period licence screens.
Only **NOT** is slanted and red.
It checks both accepted cartridge headers and re-locks the VDP before cartridge entry.
The reset vectors, RAM trampoline, failure path and hand-off follow the
[behavior specification](../../docs/specs/md/tmss-boot-rom.md).

## Build

Cargo assembles the image into its build output when building `top-core`.
Install the repository's GNU m68k-elf Binutils 2.44 with
`tools/build-x32-binutils.sh`, set `TOP_X32_SDK` to an existing SDK prefix,
or put its tools on PATH. To assemble the image separately, run

```sh
firmware/md-tmss/build.sh /tmp/open-tmss.bin
```

A host without the assembler can set `TOP_OPEN_TMSS_BUILD` to this generated
file. Cargo checks its SHA-256 against [sha256](sha256) before embedding it.
When updating the assembly, rebuild the image and update that digest. The
release jobs build the image from source on Linux and share it with the
native Windows and macOS builds.

## Acceptance

The ordinary test suite renders a complete field and checks its golden digest.
The private differential test requires the canonical reference image and checks
its SHA-1 before booting. Run it with

```sh
TOP_MD_TMSS_ROM=/path/to/private/image cargo test --release -p top-core \
  --lib tmss_differential -- --ignored --nocapture
```

The test prints event times in master clocks. It runs both header forms on
both video standards, checks the invalid headers and exercises the locked
VDP status port. The committed sources contain no reference image or graphics.

## License

The firmware, glyphs and build script are licensed under [MPL-2.0](../../LICENSE).
