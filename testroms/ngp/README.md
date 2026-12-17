# Neo Geo Pocket fixtures

Run `make -C testroms ngp` to build `hello.ngc` and its paired
`reset.bin` under `~/.cache/topemu/ngp/fixtures`. Run
`make -C testroms/ngp check` to compare the images and instruction vectors
and run the Rust emitter test. The build needs GNU Make, GCC, curl, tar and
GNU coreutils. The check also needs Python 3 and Rust. All generated images
stay outside version control. See the [test-only boot contract](../../firmware/ngp-testboot/README.md)
before wiring up a runner.

## Assembler pin and qualification

[Macro Assembler AS 1.42 Beta build 318][4] is GPL-licensed and redistributable
under its upstream license. The [build script](../../tools/build-ngp-asl.sh)
checks the SHA-256 of the exact upstream release tarball, builds only AS and
P2BIN, and retains the license alongside the installed tools. It puts the
installation and transient build under `~/.cache/topemu/ngp`.

Build 318 documents `96C141` (900) and `93C141` (900/L), and its CPU list
has no dedicated 900/H target [4]. These fixtures use `93C141` with
`MAXMODE ON` because Toshiba's 900/H uses maximum mode [1]. The directive
sets AS's operand checking mode. The results here qualify the listed 900/H
encodings only.

The expected byte columns in [coverage.asm](coverage.asm) come from
Toshiba's March 2001 data book. All 45 assembled vectors match (136 bytes).
Confidence is **official** for the selected encodings and **tool-measured**
for build 318's output. No CPU execution was performed.

| Coverage | Derivation |
| --- | --- |
| Register and immediate loads | [2] pp. 42, 45 and [3] p. 158. `LD R,#` takes the `20/30/40` width base plus the compact register number. An extended register uses `C7/D7/E7` followed by its register-map byte and the operation byte. Bank 1 WA uses `10`, and previous-bank QWA uses `D2`. |
| Memory operands | [2] pp. 43, 45 and [3] pp. 158, 168, 171. The byte source forms use `84` for (XIX), `8C` for (XIX+d8), `C0/C1/C2` for absolute addresses, and `C3` for extended base/index addressing. In extended forms, `F1` is the XIX code with the displacement selector set, and `03/07` select byte/word register index. The pre/post step uses the operand-width selector in the low two bits of the register byte. The destination form uses its own `F3` prefix and the store operation byte. |
| Relative operands | [1] p. 22 and [3] pp. 158, 166, 168. LDAR uses the instruction address plus 4 as the displacement base, so targeting itself gives `FFFC`. JR and JRL use the address plus 2 and plus 3 respectively. AS warns that the deliberate JRL example could use a short jump. |
| Control and bank selection | [3] pp. 164, 166, 168. SWI adds the vector number to `F8` and defaults to 7. EI emits its mask after `06` and defaults to 0. DI encodes mask 7. LDF, INCF, DECF, HALT and RETI use their fixed opcodes. LDX uses `F7` with interleaved zero bytes. |
| Block, multiply, divide and BCD | [3] pp. 159–161, 169. LDIR uses the XHL or XIY source prefix with subopcode `11`. Register MUL/DIV use a sized source-register prefix plus a destination code. Immediate MULS/DIVS use the register prefix of the low half and append the immediate after `09/0B`. DAA uses byte register A's prefix and subopcode `10`. |
| Boot path | [2] p. 43 and [3] pp. 158, 164, 166, 168, 171. DI uses `06 07`, XSP immediate uses `47`, and the mailbox stores use a 16-bit destination address and the byte immediate store selector. The cart entry load uses a 24-bit source and the longword source prefix (`E2`). The jump through XWA uses the compact destination prefix (`B0`) and true-condition jump selector (`D8`). |

## Rejected forms

The two low-word previous-bank transfers below are valid in the Toshiba 900/H
tables. AS rejects both forms using the backtick spelling described in its
manual. The literal apostrophe also fails, and adding the absolute-bank
`R` prefix to the previous-bank name does not make it work. Explicit bank
word names such as `RWA1` and the previous-bank upper word `QWA` with a
backtick work, as tested in the positive coverage. AS treats `PC` in
ordinary `LD A,(PC+3)` as an assembly-time address expression. Use LDAR for
the 900/H relative address form listed in [1].

| AS input | Build 318 diagnostic | Toshiba bytes |
| --- | --- | --- |
| ``ld wa`,wa`` | Undefined operand size | `D7 D0 98` |
| ``ld wa,wa` `` | Invalid symbol name | `D7 D0 88` |

For both forms, `D7` selects a word with an extended register byte, and
`D0` selects the low word of previous-bank XWA [2]. The load table adds
the compact WA index (zero) to `98` for the store into the extended
register and `88` for the load from it [3]. [emit.rs](emit.rs) provides
only these two directions, checked against the Toshiba vectors. It lives with
the fixture tests and is built by `rustc --test` from the opt-in Makefile.
Future integration tests can import it by path without bringing the assembler
or the emitter into a production crate.

## References and provenance

1. [Toshiba, *TLCS-900/H CPU*, core and addressing modes][1], pp. 3, 8, 14–22.
2. [Toshiba, *TLCS-900/H CPU*, Appendix A][2], pp. 42–45.
3. [Toshiba, *TLCS-900/H CPU*, Appendices B and C][3], pp. 156–171.
4. [Alfred Arnold, *Macro Assembler AS*][4], build 318 source distribution,
   English manual (`doc_EN/as.tex`), CPU selection and “TLCS-900(L)”
   sections, and the tools' command-line help.

Consulted Toshiba's data book and AS documentation for the instruction
qualification, and the Toshiba MCU data sheet and SNK programming manual
for the test boot layout. No emulator source was consulted. The tested
assembler differences are reproducible tool behavior, with no hardware
unknown filed.

[1]: https://toshiba.semicon-storage.com/info/docget.jsp?did=7755&prodName=TMP95C001FG
[2]: https://toshiba.semicon-storage.com/info/docget.jsp?did=7759&prodName=TMP95C001FG
[3]: https://toshiba.semicon-storage.com/info/docget.jsp?did=7765&prodName=TMP95C001FG
[4]: http://john.ccac.rwth-aachen.de:8000/as/download.html
