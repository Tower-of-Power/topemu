#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
"""Profile the shipping 32X Play executable on the reference 715 cold replay."""
import argparse
import bisect
import collections
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import subprocess


def group(symbol):
    if "top_sh7604::" in symbol:
        return "SH cores"
    boundary = (
        # On the serial board these functions drive grants, handoffs and input delivery.
        "top_core::x32::driver::", "top_core::x32::pair::", "top_core::x32::input::",
        "top_core::x32::S32xMachine>::", "top_core::x32::devices::sh_ready",
        "top_core::x32::turn::", "::direct_turn", "XIsland>::catch_up",
        "XIsland>::offer", ">::md_wait", ">::run_cooperative",
        "::cooperative::Board<",
    )
    if any(fragment in symbol for fragment in boundary):
        # Board register/stream handlers are device work. Clock contains both
        # the receiver calendar and its event dispatch; charge it all to coordination.
        if ("::cooperative::Board<" in symbol and ">::clock" not in symbol
                and ">::dispatch" not in symbol):
            return "32X devices/output"
        return "Coordination"
    if any(fragment in symbol for fragment in (
        "top_core::x32::", "top_session::video::mars::", "top_session::x32_video::",
        "top_session::palette::", "top_bus::av::", "top_audio::pwm::")):
        return "32X devices/output"
    if any(fragment in symbol for fragment in (
        "top_core::md::", "top_m68000::", "top_z80::", "top_vdp::", "top_opn2::",
        "top_psg::", "top_svp::", "top_cart::", "top_io::", "top_audio::fm::",
        "top_audio::psg::")):
        return "MD island"
    return "Other"


def profile(args):
    spec = importlib.util.spec_from_file_location("md_profile", Path(__file__).with_name("md-profile.py"))
    md = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(md)
    md.WORKLOADS += ("after-burner", "virtua-racing", "corpus")
    os.environ["TOP_X32_WARMUP"] = str(args.warmup)
    os.environ["TOP_X32_REPORT"] = str(args.guest)
    fields = args.fields or (240 if args.row == "virtua-racing" else 300)
    result = md.measure(str(args.binary.resolve()), args.row, fields, cpu=args.cpu, sample=2_000_003)
    raw = subprocess.check_output(["nm", "-nS", "-C", "--defined-only", args.binary], text=True)
    symbols = []
    for line in raw.splitlines():
        bits = line.split(maxsplit=3)
        if len(bits) == 4 and bits[2] in ("t", "T", "w", "W"):
            symbols.append((int(bits[0], 16), int(bits[1], 16), bits[3]))
    starts = [s[0] for s in symbols]
    counts = collections.Counter()
    for (ip,), n in result.pop("samples").items():
        name = "outside ELF"
        for low, high, offset in result["segments"]:
            if low <= ip < high:
                va = ip - low + offset + result["delta"]
                index = bisect.bisect_right(starts, va) - 1
                name = "unattributed ELF"
                if index >= 0:
                    start, size, symbol = symbols[index]
                    if va < start + size:
                        name = symbol
                break
        counts[name] += n
    del result["segments"], result["delta"], result["seconds"], result["warmup"]
    result.update(fields=fields, warmup_fields=args.warmup, sample_period=2_000_003)
    groups = collections.Counter()
    for symbol, count in counts.items():
        groups[group(symbol)] += count
    samples = sum(counts.values())
    # Admission attempts alone can return false. A hit inside a CPU's adapter
    # PlayPort instantiation requires an admitted slice to execute guest work.
    result["md_play_port_samples"] = sum(
        count for symbol, count in counts.items()
        if ("play::PlayPort<top_core::md::attached::Attached<"
            "top_core::md::adapter::AdapterEdge") in symbol
        and "top_core::exec::Play," in symbol
    )
    result.update(samples=samples, samples_by_component=groups, top_symbols=counts.most_common(45),
                  binary_sha256=hashlib.sha256(args.binary.read_bytes()).hexdigest(),
                  millions_per_field={g: n / samples * result["instructions"] / (fields * 1e6) for g, n in groups.items()},
                  guest=json.loads(args.guest.read_text()))
    print(json.dumps(result, indent=2))


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("binary", type=Path)
    cli.add_argument("guest", type=Path)
    cli.add_argument("--cpu", type=int, required=True)
    cli.add_argument("--row", choices=("after-burner", "virtua-racing", "corpus"), default="after-burner",
                     help="corpus: the cartridge TOP_X32_CART names by SHA-1; see TOP_X32_MOVIE and TOP_X32_FAST_ROM")
    cli.add_argument("--warmup", type=int, default=720)
    cli.add_argument("--fields", type=int)
    profile(cli.parse_args())
