# TopEmu open SNES IPL

This 64-byte SPC700 program implements the public upload protocol documented in
`crates/top-spc700/src/lib.rs` §5. It is the ordinary-play default and has a
distinct boot identity under ADR-0028. The program clears direct page through
`$EF`, announces `AA/BB`, acknowledges the `CC` command, and accepts indexed
blocks and an execute command. Re-entry at `$FFC0` restarts initialization.

Build with WLA-DX at revision `a8880e7`.

```sh
output=$(mktemp -d "$HOME/.cache/topemu-scratch/snes-ipl-check.XXXXXXXX")
firmware/snes-ipl/build.sh "$output/ipl.bin"
sha256sum "$output/ipl.bin"
rm -r "$output"
```

Compare the digest with `sha256`. The core embeds the resulting bytes in
`crates/top-core/src/snes/ipl.rs`. The stock boot option uses a caller-supplied
dump matched to the hash inventory. Its mapped bytes, internal entry points,
and exact polling cadence are specific to that image. Open IPL is ineligible
for Hardcore, Ranked and Verify.
