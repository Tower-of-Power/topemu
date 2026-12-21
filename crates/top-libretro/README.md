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
