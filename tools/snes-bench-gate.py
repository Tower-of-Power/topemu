#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
"""Report SNES host-instruction budgets from the captures in docs/tools/SNES-PERF.md."""

import argparse
from fractions import Fraction
import json
from pathlib import Path
import statistics

ENGINES = ("topemu", "mesen2", "ares", "bsnes", "snes9x")
ACCURACY = ("mesen2", "ares", "bsnes")
PINS = {"mesen2": "20ba206cef5ba207c21203176d02cb9f43dda9fb", "bsnes": "v115"}
COMPONENTS = ("CPU", "PPU", "SMP", "DSP", "coordination", "unresolved")


def integer(value, label, minimum=1):
    if type(value) is not int or value < minimum:
        raise ValueError(f"{label} must be an integer >= {minimum}")
    return value


def budgets(capture):
    engines = capture["engines"]
    if set(engines) != set(ENGINES):
        raise ValueError("supply one capture or exclusion for each of " + ", ".join(ENGINES))

    replay = engines["topemu"]["replay"]
    if replay["scenario"] not in ("snes-light-lorom", "snes-hdma-heavy"):
        raise ValueError("unknown or pending SNES fixture")
    if replay["board"] not in ("ntsc-3chip-213", "ntsc-3chip-213-32040"):
        raise ValueError("unknown SNES benchmark board")
    hash_value = replay["cartridge_sha256"]
    if len(hash_value) != 64 or any(c not in "0123456789abcdef" for c in hash_value):
        raise ValueError("the cartridge must have a lowercase SHA-256 identity")
    start = integer(replay["start_tick"], "start_tick")
    end = integer(replay["end_tick"], "end_tick", start + 1)
    if (replay["master_hz_num"], replay["master_hz_den"]) != (236_250_000, 11):
        raise ValueError("use the common exact NTSC frequency")
    if (replay["warmup_fields"], replay["fields"]) != (120, 600):
        raise ValueError("the gate requires 120 warmup fields and 600 measured fields")
    if replay["ipl"] != "stock":
        raise ValueError("the gate uses the owner-supplied stock IPL")
    seconds = Fraction((end - start) * 11, 236_250_000)

    rates = {}
    print(f'{replay["scenario"]} · {replay["board"]} · {float(seconds):.6f} emulated s')
    for name in ENGINES:
        row = engines[name]
        revision = row["revision"]
        qualified = row["qualified"]
        if not isinstance(revision, str) or not revision.strip() or type(qualified) is not bool:
            raise ValueError(f"{name}: supply a revision and a boolean qualification")
        if name in PINS and revision != PINS[name]:
            raise ValueError(f"{name}: expected revision {PINS[name]}")
        if not qualified:
            reason = row["reason"]
            if not isinstance(reason, str) or not reason.strip():
                raise ValueError(f"{name}: give the reason for exclusion")
            print(f"{name:10} excluded — {reason}")
            continue
        if row["replay"] != replay:
            raise ValueError(f"{name}: replay settings or emulated interval differ")
        counts = row["instructions"]
        if len(counts) != 5:
            raise ValueError(f"{name}: supply five independent instruction counts")
        counts = [integer(n, f"{name} instruction count") for n in counts]
        rates[name] = statistics.median(counts) / seconds
        print(f"{name:10} {float(rates[name]):15,.0f} host instructions/emulated s"
              f" (counts {min(counts):,}–{max(counts):,})")
    if "topemu" not in rates:
        raise ValueError("TopEmu must qualify for the comparison")
    return rates


def components(weights, rate):
    if set(weights) != set(COMPONENTS):
        raise ValueError("profile requires weights for " + ", ".join(COMPONENTS))
    total = sum(integer(n, component, minimum=0) for component, n in weights.items())
    if not total:
        raise ValueError("the measured profile has no samples")
    print("TopEmu component estimates in host instructions/emulated s")
    for component in COMPONENTS:
        estimate = rate * Fraction(weights[component], total)
        print(f"  {component:14} {float(estimate):15,.0f}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("capture", type=Path)
    args = parser.parse_args()
    try:
        capture = json.loads(args.capture.read_text(encoding="utf-8"))
        rates = budgets(capture)
        components(capture["profile_weights"], rates["topemu"])
        references = [name for name in ACCURACY if name in rates]
        if not references:
            print("Pending — no accuracy reference qualified")
            return 2
        cheapest = min(references, key=rates.__getitem__)
        ratio = rates["topemu"] / rates[cheapest]
        print(f"TopEmu / {cheapest}: {float(ratio):.6f}x")
        if ratio <= 1:
            print("Done")
            return 0
        if ratio <= Fraction(3, 2):
            print("Open a performance issue with the profile and owner component")
            return 1
        print("Block the next core cut on an architecture review")
        return 3
    except (OSError, KeyError, TypeError, ValueError, AttributeError) as error:
        parser.exit(2, f"{parser.prog}: {error}\n")


if __name__ == "__main__":
    raise SystemExit(main())
