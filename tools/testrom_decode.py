#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
"""Decode a Tower of Power hardware test-ROM save to JSON."""

import argparse
import json
import struct
from pathlib import Path

MAGIC = b"TOPR"
HEADER = struct.Struct(">4sBB5H")
ROW = struct.Struct(">2H3h3H")
LAYOUTS = {"compact": slice(None), "odd": slice(1, None, 2), "even": slice(0, None, 2)}
FLAGS = {
    1: "invalid_timer_or_mailbox_timeout",
    2: "unexpected_initial_or_control_state",
    4: "auxiliary_observation_seen",
    8: "status_edge_timeout",
    16: "fifo_pending_and_blank",
    32: "fifo_pending_and_active",
}
PROBES = {
    (1, 5): ("refresh", ("harness", "register_only", "rom_reads", "ram_reads")),
    (2, 5): ("z80-bank", ("launch_and_mailbox", "local_reads", "banked_rom_reads")),
    (3, 1): (
        "vdp-blank",
        ("harness", "display_on_control", "turn_off", "turn_on_empty",
         "turn_on_preloaded", "display_off_control"),
    ),
    (5, 1): ("32x-boot", ("both_sh_signatures_verified",)),
    # One row whose ID names the first failing check; 0 means all passed.
    (4, 1): (
        "game-like",
        ("all_checks_passed", "sat_dma_y", "fill_word", "copy_word", "hint_ran",
         "z80_bank_mailbox", "pad_th_levels", "dma_burst_destination"),
    ),
}


def parse_record(record):
    if len(record) < HEADER.size:
        raise ValueError("truncated result header")
    magic, schema, console, rom_id, test_id, size, count, checksum = HEADER.unpack_from(record)
    if magic != MAGIC:
        raise ValueError("missing result magic")
    if schema != 1:
        raise ValueError(f"unsupported schema version {schema}")
    if not count or size != HEADER.size + ROW.size * count:
        raise ValueError("invalid result length or row count")
    if size > len(record):
        raise ValueError(f"truncated result: expected {size} logical bytes")
    if (sum(record[:14]) + sum(record[16:size])) & 0xFFFF != checksum:
        raise ValueError("result checksum mismatch")
    test, labels = PROBES.get((rom_id, test_id), (None, ()))
    rows = []
    seen_ids = set()
    for row_id, valid, low, med, high, baseline, flags, aux in ROW.iter_unpack(record[16:size]):
        if row_id in seen_ids:
            raise ValueError(f"duplicate row ID {row_id}")
        seen_ids.add(row_id)
        if valid and not (0 <= low + baseline <= med + baseline <= high + baseline <= 32767):
            raise ValueError(f"invalid timing statistics in row {row_id}")
        rows.append({
            "id": row_id,
            "name": labels[row_id] if row_id < len(labels) else None,
            "valid_samples": valid,
            "adjusted_ticks": {"min": low, "median": med, "max": high} if valid else None,
            "harness_median_subtracted_ticks": baseline,
            "raw_ticks": (
                {"min": low + baseline, "median": med + baseline, "max": high + baseline}
                if valid else None
            ),
            "flags": flags,
            "flag_names": [name for mask, name in FLAGS.items() if flags & mask],
            "auxiliary_samples": aux,
        })
    return {
        "schema_version": schema,
        "rom_id": rom_id,
        "test_id": test_id,
        "probe": test,
        "console_version_register": console,
        "video_standard": "PAL" if console & 0x40 else "NTSC",
        "market": "overseas" if console & 0x80 else "domestic",
        "version_nibble": console & 0x0F,
        "unit": "h32_hv_tick",
        "master_clocks_per_tick": 20,
        "checksum": checksum,
        "record_bytes": size,
        "calibration_available": any(row["id"] == 0 and row["valid_samples"] for row in rows),
        "rows": rows,
    }


def decode(dump, layout="auto"):
    """Find a checksum-valid record on a packed or byte-interleaved SRAM lane."""
    results = []
    errors = []
    layouts = LAYOUTS if layout == "auto" else {layout: LAYOUTS[layout]}
    for name, lane in layouts.items():
        logical = dump[lane]
        for offset in (1, 0):  # full SRAM, or a dump trimmed to the record
            record = logical[offset:]
            if not record.startswith(MAGIC):
                continue
            try:
                result = parse_record(record)
            except ValueError as exc:
                errors.append(f"{name} offset {offset}: {exc}")
                continue
            if not any(result == prior[0] for prior in results):
                results.append((result, name, offset))
    if len(results) > 1:
        raise ValueError("multiple different valid records; specify --layout")
    if not results:
        raise ValueError("; ".join(errors) or "result magic not found in the selected SRAM layouts")
    result, name, offset = results[0]
    return dict(result, layout=name, logical_offset=offset)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("dump", type=Path, help="raw cartridge SRAM dump")
    parser.add_argument("--layout", choices=("auto", *LAYOUTS), default="auto")
    parser.add_argument("--source", choices=("hardware", "emulator", "unspecified"),
                        default="unspecified", help="provenance supplied by the operator")
    args = parser.parse_args()
    try:
        result = decode(args.dump.read_bytes(), args.layout)
    except (OSError, ValueError) as exc:
        parser.exit(1, f"{parser.prog}: {exc}\n")
    print(json.dumps(dict(result, source=args.source), indent=2))


if __name__ == "__main__":
    main()
