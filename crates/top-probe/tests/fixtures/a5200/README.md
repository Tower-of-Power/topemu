# Atari 5200 debugger sidecar fixtures

Nothing here is a ROM or a dump.

- `cc65/game.c` is an original program. `cc65/game.dbg` is what cc65 2.19
  wrote for it, with the toolchain's install prefix shortened to `cc65/`:

  ```sh
  cc65 -t atari5200 -g -O -o game.s game.c
  ca65 -t atari5200 -g -o game.o game.s
  ld65 -t atari5200 --dbgfile game.dbg -o game.bin game.o atari5200.lib
  ```

  The image is not committed (SHA-256 `fc9ea3ac3e2a3339b3b9b13fff5daec751be3b58c0e88e52211431926a14fe32`).

The MADS, xasm, ATasm and DASM samples are inline in
`tests/a5200_symbols.rs`. They were written by hand from the public
documentation, not by those assemblers, which were not run; U-1958 lists what
they assume.
