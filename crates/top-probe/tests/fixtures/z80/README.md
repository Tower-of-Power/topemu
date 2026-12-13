# Z80 assembler fixtures

These original programs exercise Z80 labels, a source include, a bank-window
label, and the difference between linked and object-relative addresses.
Only assembler text output is checked in.

From a directory containing the fixture sources, run:

```sh
sjasmplus --nologo --sym=sj-driver.sym --sld=sj-driver.sld --raw=sj-driver.bin sj-driver.asm
z88dk-z80asm -b -m -s z88-driver.asm
```

- SjASMPlus 1.24.1 was built from the [v1.24.1 source
  archive][sj] with `make USE_LUA=0`. The test program defines a virtual
  device because the assembler emits SLD instructions only in device mode.
  The high ORG intentionally creates a separate logical address for a
  bank-window symbol. SjASMPlus warns about this ORG and the relative paths.
- z88dk 2.4 (assembler banner `23854-4d530b6eb7-20251002`) was built from the
  [2.4 source distribution][z88dk] with `make bin/z88dk-z80asm`. The linked
  map places `entry` at $0100, and the standalone symbol table records it at
  section offset $0000.

[sj]: https://github.com/z00m128/sjasmplus/archive/refs/tags/v1.24.1.tar.gz
[z88dk]: https://github.com/z88dk/z88dk/releases/tag/v2.4
