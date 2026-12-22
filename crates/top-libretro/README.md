# TopEmu libretro cores

Build the NES / Famicom / Famicom Disk System core with the `tower-nes` feature.

```sh
cargo build --locked --release -p top-libretro --features tower-nes
```

Set `CARGO_TARGET_DIR` to an external build directory. Copy the release
library as `tower_nes_libretro.so` on Linux, `tower_nes_libretro.dylib` on
macOS, or `tower_nes_libretro.dll` on Windows. The Cargo output is
`libtop_libretro.so`, `libtop_libretro.dylib`, or `top_libretro.dll`,
respectively. Install the matching
[`tower_nes_libretro.info`](info/tower_nes_libretro.info) alongside your
frontend's core info files.

Place your verified 8,192-byte `disksys.rom` in the frontend system
directory for FDS games. Use Disk Control to eject the current side,
select another side in the loaded image, and insert it. The core writes
confirmed FDS changes to a delta in the save directory. Cartridge
battery saves also use that directory.

`tools/libretro-loopback.sh` builds an isolated test variant with generated
FDS firmware and exercises it through the libretro ABI.

## PC-FX

Build the PC-FX / PC-FXGA core with the `tower-pcfx` feature.

```sh
cargo build --locked --release -p top-libretro --features tower-pcfx
```

Copy the release library as `tower_pcfx_libretro.so`, `.dylib` or `.dll`, as
above, and install
[`tower_pcfx_libretro.info`](info/tower_pcfx_libretro.info) alongside your
frontend's core info files.

PC-FX ships as its own `tower_pcfx` core, not as a joint NEC core with the
PC Engine, because libretro cores are built one per system (#275).

**Content.** CUE or CHD discs, or an M3U listing them in disc order. Disk
Control swaps discs. A PC-FXGA disc selects the card. `HuEXE001` files (`.ex`,
`.huexe`), alone or listed in an M3U in upload order with the executable last,
also run on the card.

**Firmware.** Place your 1 MiB BIOS in the frontend system directory:
`pcfx.rom` (or `pcfxbios.bin`, `pcfxv101.bin`) for the console and
`pcfxga.rom` for PC-FXGA. Images are identified by SHA-1.

**Saves.** The console has two save memories, the internal backup RAM and the
optional FX-BMP card (core option `pcfx_fxbmp`). Libretro offers one save RAM
and names it after the game, while both of these are shared by every game.
The core therefore writes `pcfx-internal.bkp` and `pcfx-fxbmp.bkp` itself in
the save directory, with the same names and contents as the TopEmu desktop
application.

Each port takes a pad or a mouse. L2 and R2 are the MODE switches. No memory
is exposed for achievements or cheats, because no PC-FX memory map has been
verified.
