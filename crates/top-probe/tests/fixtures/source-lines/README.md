# GCC 68000 source-line fixtures

`source.c` is project-authored freestanding C. The ELF files contain its
linked 68000 code and debug information. They use no game data or SGDK code.
The fixtures were built for SGDK v2.11
(`ef9292c03fe33a2f8af3a2589ab856a53dcef35c`) with m68k-elf GCC 15.2.0.

Run from this directory to regenerate the four ELF files:

```sh
for version in 2 3 4 5; do
    /opt/toolchains/mars/m68k-elf/bin/m68k-elf-gcc \
        -m68000 -O0 -gdwarf-$version -gno-as-loc-support -gno-variable-location-views \
        -ffreestanding -ffunction-sections -nostdlib -fdebug-prefix-map="$PWD"=/build/source-lines \
        -Wl,-n,-Ttext=0x200,-e,entry,--build-id=none -o dwarf$version.elf source.c
    chmod 644 dwarf$version.elf
done
```

`-gno-as-loc-support` makes GCC emit the requested line-program version
directly. The installed assembler otherwise emits a version 3 line program
for all four compilation-unit versions.
The compilation directory is remapped so the fixtures contain no local
paths and the host can exercise its fallback to the ELF's directory.
