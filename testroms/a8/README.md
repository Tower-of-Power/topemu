# Atari 8-bit test fixtures

Use ca65 and ld65 from cc65 as external build tools. TopEmu links no cc65 code.

```sh
make -C testroms/a8 OUT=/absolute/output/path
```

The Makefile writes objects and XEX files to the output directory. With no
override, it uses the user's cache. The smoke fixture loads at `$2000`,
sets the run vector at `$02E0`, writes `$A5` to `$0600` and loops at its
entry segment. Use the mailbox write as a witness when XEX loading is available.
