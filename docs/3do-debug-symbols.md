# 3DO debugger symbols and source

Place sidecars beside the disc image with the same base name, following the
[Mega Drive convention](debug-symbols.md). For `demo.cue`, `demo.chd`, or
`demo.iso`, the candidates are:

| Sidecar | Accepted output |
| --- | --- |
| `demo.map`, `demo.sym` | TopEmu ARM text map, GNU ld link map (plain symbol rows), GNU nm BSD symbol list, or Arm linker Symdefs |
| `demo.elf`, `demo.axf` | Linked ARM ELF32 (`ET_EXEC`) with static or dynamic symbols and optional DWARF line programs |
| `demo.aif` | Uncompressed ARM Image Format with embedded ASD debug data |
| `demo.asd`, `demo.sym` | Bare ARM Symbolic Debugging (ASD) sections (`.sym` is sniffed by content between text maps and bare ASD) |

`top_probe::tdo_symbols::TdoSymbols::discover` takes a host file reader and
tries candidates in the order `.map`, `.sym`, `.elf`, `.axf`, `.aif`,
`.asd`. A CUE launch uses the CUE's name. Missing candidates are normal.
The host receives diagnostics for unreadable files and malformed data, and
discovery continues. The probe crate performs no file I/O and does not
inspect the disc. Use the same debug build that went into the image.

## Which files the tools produce

- **Community 3DO DevKit and ARM SDT.** The kit bundles Norcroft ARM C/C++
  and SDT 2.51. The kit links AIF applications such as `LaunchMe`, which can
  be kept outside the disc and named `demo.aif` for debugging. Use the
  compiler's `-g` and the linker's `-debug` (older Portfolio examples use
  `-d`) to retain source and low-level data. SDT 2.50 and 2.51 also document
  `-map -list FILE` for area sizes and bases, and `-symbols FILE` for names
  and values. The native SDT listing syntax was not verified. Prefer the
  debug AIF or convert the listing's symbol values to the text map below.
  [DevKit README][devkit], [SDT Reference Guide, ch. 6 and 13][sdt],
  [SDT to ADS migration guide][migration]
- **Portfolio SDK.** The MPW `Stripaif` tool separates debug data into an
  application-named binary `.sym`. The available SDK documentation does
  not specify its outer layout. A detached file imports if it consists of
  bare ASD sections. Keep the unstripped AIF if the export uses an
  unrecognized wrapper. [Portfolio Stripaif reference][stripaif],
  [ASD specification][asd]
- **GCC and Clang.** Keep an unstripped linked ELF32 with `-g` when using a
  custom ARM ELF workflow. If its code is repackaged into a 3DO AIF, retain
  the ELF as a debugger sidecar and account for any address changes.
  The community kit still documents modern compiler integration as future
  work. ELF import does not certify ARMv3 instruction compatibility or
  produce a runnable 3DO application. [DevKit README][devkit],
  [Arm ELF ABI][elf], [DWARF standard, §6.2][dwarf]
- **Text exports.** A GNU ld `-Map=demo.map` file supplies plain
  `0xADDRESS name` rows in its memory map. Use
  `arm-none-eabi-nm --defined-only -n demo.elf > demo.sym` for a standalone
  BSD-format list. Arm's later `armlink --symdefs=demo.sym` exports a
  `#<SYMDEFS>#` table with `A` (ARM) and `D` (data) rows; Thumb rows are
  ignored. These exports have names only.
  [GNU ld][ld], [GNU nm][nm], [Arm Symdefs format, §6.18][symdefs]

Confidence is high for the documented ELF, DWARF, AIF, ASD and text layouts
used below. The presence and framing of data in an actual MPW `Stripaif`
output and the native SDT map columns remain unverified. Format tests use
synthetic inputs.

## Addresses and source lines

A TopEmu text map can supply names for any ARM address. Use hexadecimal
with an optional `0x` prefix. A `#` starts a comment.

```text
arm 03000040 Start
arm 0x03400000 ClioRegisters
```

All importers preserve the full 32-bit ARM byte address. ELF values and ASD
code/data addresses are the addresses recorded by the linker. The AIF
header's linked base is already reflected in those values. For a relocatable
Portfolio application, determine the actual load address for this run and
pass its signed difference from the linked base to
`add_sidecar_with_bias` or `discover`. Use a separate table for an
independently loaded application. There is no automatic module relocation.
A sidecar with an overflowing address is rejected.

ELF source uses uncompressed DWARF 2–5 line programs referenced by compilation
units. Source spans end at the next row or at the sequence terminator, and
are confined to executable sections. Only statement rows at aligned ARM
addresses can install breakpoints. AIF imports the low-level code/data
symbol table and version 2 or 3 ASD file/fragment line increments. Compressed
and extended AIF, compressed and split DWARF, and source-level types and
variables are outside the importer. A DWARF read error preserves the ELF
names and produces a diagnostic. Parser limits bound sidecar size and
record counts.

Pass `file:line` to `TdoSymbols::break_at_source` with the 3DO debugger.
Use the recorded path or a basename that identifies one source file. Prefix
a file in the source root with `./` when its basename is shared.
The helper installs an ARM execute rule at each distinct statement start
for the exact line and returns the rule IDs. `line_for` maps a stopped PC
back to its file and line. Source paths are debugger metadata. A host that
shows source text resolves those paths itself.

[devkit]: https://github.com/trapexit/3do-devkit/blob/master/README.md
[sdt]: https://documentation-service.arm.com/static/604f2c8aefb1a112dce66ba1
[migration]: https://documentation-service.arm.com/static/5e959af8dbfe4826b648fc29#page=123
[stripaif]: https://3dodev.com/documentation/development/opera/pf25/tktfldr/dbgfldr/stripaif
[asd]: https://riscos.com/support/developers/dde/appe.html#asd
[elf]: https://github.com/ARM-software/abi-aa/blob/main/aaelf32/aaelf32.rst
[dwarf]: https://dwarfstd.org/doc/DWARF5.pdf
[ld]: https://sourceware.org/binutils/docs/ld.html
[nm]: https://sourceware.org/binutils/docs/binutils/nm.html
[symdefs]: https://documentation-service.arm.com/static/5ea19e9f9931941038de96c2#page=128
