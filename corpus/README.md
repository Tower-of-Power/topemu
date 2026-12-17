# External test corpus

This tree contains hashes, expected results and project-authored stimulus
scripts. Supply any external test media through the environment variables for
the test being run. `TOP_CORPUS_DIR` points to the local corpus root.

Chip oracle tests look under `$TOP_CORPUS_DIR/oracles/`. See the
[trace format](../docs/specs/ORACLE-TRACE-FORMAT.md), the
[CPU vector format](../docs/specs/CPU-VECTOR-FORMAT.md) and `corpus/oracles/*.sha256`.

## NES test ROMs

The [NES manifest](testroms/nes.sha256) lists third-party test ROMs and the
`nestest` reference log. Under `$TOP_CORPUS_DIR/testroms/nes/`, keep each
source in its named subdirectory (`nes-test-roms/`, `AccuracyCoin/`, and
`holy-mapperel/`). Preserve the upstream paths within each subdirectory,
including `testroms/` from the Holy Mapperel release archive.

Verify the files from the repository root:

```sh
(cd "$TOP_CORPUS_DIR" && sha256sum --strict -c -) < corpus/testroms/nes.sha256
```

## NES SingleStepTests

M-NES uses the [`nes6502` vectors from SingleStepTests/65x02](https://github.com/SingleStepTests/65x02/tree/2f6980a2d95757486c7bee24355c360e40e2a224/nes6502),
pinned at commit `2f6980a2d95757486c7bee24355c360e40e2a224`. Cut C1 will
download the vectors and add their hash manifest under `corpus/singlestep/`.
