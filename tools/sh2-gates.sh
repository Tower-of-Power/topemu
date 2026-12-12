#!/bin/sh
# SPDX-License-Identifier: MPL-2.0
# Run from the repository root on the pinned profiling CPU.
set -eu
python3 tools/sh2-bench.py --mode count
exec python3 tools/sh2-pair-bench.py
