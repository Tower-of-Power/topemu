# External test corpus

This tree contains hashes, expected results and project-authored stimulus
scripts. Supply any external test media through the environment variables for
the test being run. `TOP_CORPUS_DIR` points to the local corpus root.

Chip oracle tests look under `$TOP_CORPUS_DIR/oracles/`. See the
[trace format](../docs/specs/ORACLE-TRACE-FORMAT.md) and `corpus/oracles/*.sha256`.
