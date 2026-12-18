# Neo Geo debugger symbol fixtures

Project-authored. Nothing here is third-party game data.

| File | What | Source |
| --- | --- | --- |
| `sound.noi`, `sound.cdb` | SDCC NoICE and SDCDB output for the Z80 | `testroms/neogeo/sound.s`, assembled and linked by the pinned ngdevkit toolchain |
| `cart.elf` | Debug-only 68000 ELF with DWARF 5 lines (`.text` has no bytes) | `testroms/neogeo/cart.s`, assembled and linked by the same toolchain |
| `c-sample.cdb` | A C-style SDCDB file | **Hand-written** from the format description. The installed toolchain cannot compile C, so it is not compiler output |

Regenerate the first two groups with the toolchain of `testroms/neogeo/README.md`
(`T` is its `bin` directory, run in a scratch directory with a copy of the source):

```sh
"$T"/z80-neogeo-ihx-sdasz80 -alosjy sound.s
"$T"/z80-neogeo-ihx-sdld -n -i -m -j -y sound.ihx sound.rel   # writes sound.noi, sound.cdb

"$T"/m68k-neogeo-elf-as -m68000 --register-prefix-optional --gdwarf-5 \
    --debug-prefix-map "$PWD=/neo" -I . -o cart.o cart.s
"$T"/m68k-neogeo-elf-ld -Ttext=0 -e start -o full.elf cart.o
"$T"/m68k-neogeo-elf-objcopy --only-keep-debug full.elf cart.elf
```

The prefix map keeps the build directory out of the DWARF: the compilation
directory is `/neo` and the source is `cart.s`.
