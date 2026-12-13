# vasm Motorola 68000 listing fixture

`game.s`, `helper part.s`, and `high.s` are project-authored assembly. The
listings cover absolute origins, scoped locals with the same spelling, an
included source path with a space, a macro expansion, and lines whose bytes
occupy multiple listing records. The high-origin example also produces
sign-extended byte addresses and a `$`-suffixed local label.

The listing was generated with vasm **2.0f**, M68k backend **2.8c**,
Motorola syntax module **3.19f**, and binary output module **2.4**. The official
release tarball is [archived by SlackBuilds.org][archive]. Its SHA-256 is
`c84b2de1cbb87831795fe64a85c5d9a7002a766e3a7c30b0a2d7d5e99d878f49`.

Run from this fixture directory:

```sh
vasm_build="$HOME/.cache/m2-4b-vasm"
mkdir "$vasm_build"
curl -fL https://slackware.uk/sbosrcarch/by-name/development/vasm/vasm2_0f.tar.gz \
    -o "$vasm_build/vasm2_0f.tar.gz"
tar xf "$vasm_build/vasm2_0f.tar.gz" -C "$vasm_build"
make -C "$vasm_build/vasm" CPU=m68k SYNTAX=mot
for fixture in game high; do
    "$vasm_build/vasm/vasmm68k_mot" -m68000 -Fbin -Lfmt=old \
        -L "$vasm_build/$fixture.lst" -o "$vasm_build/$fixture.bin" "$fixture.s"
    sed 's/[[:blank:]]*$//' "$vasm_build/$fixture.lst" > "$fixture.lst"
done
rm -r "$vasm_build"
```

[archive]: https://slackware.uk/sbosrcarch/by-name/development/vasm/vasm2_0f.tar.gz
