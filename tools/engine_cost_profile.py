#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
"""Split sampled TopEmu costs between shared engine and system implementation."""

import argparse
from collections import Counter
from functools import lru_cache
import json
import math
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import time
import tomllib

ROOT = Path(__file__).resolve().parents[1]
SCHEMA = "engine_cost_profile_v1"
RUNTIME = "runtime_alloc_std"
UNKNOWN = "unattributed"
GROUPS = ("engine", "system")
BUCKETS = (
    *GROUPS, RUNTIME, UNKNOWN,
    "engine.kernel", "engine.bus_state", "engine.block_jit",
    "engine.runtime_host", "engine.instrumentation",
    "system.cpu", "system.video", "system.audio", "system.board_io",
)

# top-arch declares ownership but doesn't distinguish the jobs of chips.
# Prefer explicit roles for mixed chips, then use the package description.
ROLES = {
    "engine.kernel": "core time",
    "engine.bus_state": "bus state state_derive probe io content cheats",
    "engine.block_jit": "block jit",
    "engine.runtime_host": "families audio",
    "system.cpu": """
        cpu arm cortexm dsp16 f8 hg51b jrisc m68000 m6801 m68020 mcs48
        r4600 scc68070 score7 sh7604 sh7750 sh_int sm85 svp tms34010 tms320c3x
        tms9995 upd77c25 v60 x86 z80 softfloat hostfloat""",
    "system.video": """
        video gpu ppu vdp aga antic cl450 ef934x gles1 gsu gte gtia huc6270
        huc6271 huc6272 huc6273 i8244 k2ge lspc maria mb86233 mc6847 mcd212
        mdec mpeg1 pvr2 pvr2_format rdp rsp sppu stic suzy tia tom vdp1 vdp2 vip""",
    "system.audio": """
        sound apu spu adsp21xx aica awacs ay dcs dspp hucpsg ima_adpcm
        mb87078 mpeg1_audio msm5205 msm6295 multipcm opn2 opnb paula pokey psg qsound
        scsp sdsp smf sp0256 spc700 vsu xa_adpcm ym2151 ym2413""",
    "system.board_io": "clio holly jerry madam spg290",
}
ROLE = {name: bucket for bucket, names in ROLES.items() for name in names.split()}


def crate_bucket(name, layer, description):
    short = name.removeprefix("top_")
    if short in ROLE:
        return ROLE[short]
    if layer == "foundation":
        return "engine.bus_state"
    if layer in ("family", "machine", "os"):
        return "system.board_io"
    if layer in ("chip", "library"):
        if re.search(r"\b(cpu|microprocessor|microcontroller|mips|instruction set)\b", description, re.I):
            return "system.cpu"
        if re.search(r"\b(audio|sound|synthesizer|adpcm|speech)\b", description, re.I):
            return "system.audio"
        if re.search(r"\b(video|graphics|display|pixel|picture|renderer|gpu)\b", description, re.I):
            return "system.video"
        return "system.board_io"
    return "engine.runtime_host"


@lru_cache(maxsize=32768)
def normalize(symbol):
    """Keep the defining type of trait impls. Drop unstable suffixes and offsets."""
    symbol = symbol.strip().removesuffix("_[i]")
    symbol = re.sub(r"\+0x[\da-fA-F]+(?:/0x[\da-fA-F]+)?$", "", symbol)
    symbol = re.sub(r"\.llvm\.\d+$", "", symbol)
    # Simple v0 nested paths (complex impls and generics require demangled input).
    if match := re.fullmatch(r"_*R((?:N[a-z])+)C(?:s[0-9a-zA-Z]*_)?(.*)", symbol):
        rest = match[2]
        parts = []
        for _ in range(len(match[1]) // 2 + 1):
            size = re.match(r"(\d{1,8})_?", rest)
            if not size or size.end() + int(size[1]) > len(rest):
                break
            end = size.end() + int(size[1])
            parts.append(rest[size.end():end])
            rest = rest[end:]
        else:
            if not rest:
                symbol = "::".join(parts)
    # Legacy Rust has decimal-length-prefixed components and escaped impl names.
    if match := re.fullmatch(r"_*ZN(.+)E", symbol):
        rest = match[1]
        parts = []
        while size := re.match(r"\d{1,8}", rest):
            start = size.end()
            end = start + int(size[0])
            if end > len(rest):
                break
            part = rest[start:end]
            parts.append(part[1:] if part.startswith("_$") else part)
            rest = rest[end:]
        if parts and not rest:
            symbol = "::".join(parts).replace("..", "::")
            for key, value in (("LT", "<"), ("GT", ">"), ("u20", " "), ("C", ","), ("RF", "&")):
                symbol = symbol.replace("$" + key + "$", value)
    symbol = re.sub(r"::h[0-9a-f]{16}$|\[[0-9a-f]{5,16}\](?=::)", "", symbol)
    return symbol.replace("_[k]", " [kernel]").strip()


INSTRUMENTATION = re.compile(
    r"^(?:performance|perf_panel|profile|profiling|profiler|structural|"
    r"measurement|stage_marks?|mark_stage|debug|debugger|telemetry|(?:access_)?observer|"
    r"\w*Observer|trace|cdl)(?:_|$)"
)
LIBRARY = re.compile(r"(?:^|/)(?:lib(?:c|m|pthread)(?:[-.]|$)|libsystem_|libSystem|"
                     r"\[kernel|vmlinux|\[vdso\])")
RUNTIME_FN = re.compile(
    r"^_*(?:(?:GI_|libc_)?(?:memcpy|memmove|memset|memcmp|bzero|bcopy|malloc|calloc|"
    r"realloc|free|posix_memalign|strlen|pthread\w*|rust_alloc|rust_dealloc|rust_realloc|"
    r"rdl_alloc|rdl_dealloc|rdl_realloc|clock_gettime|mach_absolute_time))(?:\b|_)"
)


def owner_path(symbol):
    """Keep the implementing type and method, excluding generic and trait paths."""
    path = symbol.lstrip("<& ").removeprefix("mut ")
    pieces = []
    start = depth = 0
    # In <Type<T> as Trait<U>>::method, skip both <T> and ' as Trait<U>>'.
    # A function pointer's return arrow does not close a generic argument.
    for token in re.finditer(r"<|(?<!-)>| as ", path):
        if not depth:
            pieces.append(path[start:token.start()])
        if token[0] == ">":
            depth = max(0, depth - 1)
        elif token[0] == "<" or not depth:
            depth += 1
        start = token.end()
    if not depth:
        pieces.append(path[start:])
    return "".join(pieces)


class Taxonomy:
    def __init__(self, root=ROOT):
        self.crates = {}
        # Some legacy in-core modules have no corresponding family crate.
        self.families = {"jag", "pcfx", "x32cd", "atari8_bus"}
        for directory in ("crates", "apps", "tools"):
            for path in sorted((root / directory).glob("*/Cargo.toml")):
                manifest = tomllib.loads(path.read_text(encoding="utf-8"))
                package = manifest.get("package")
                if not package:
                    continue
                name = package["name"].replace("-", "_")
                layer = package.get("metadata", {}).get("top-arch", {}).get("layer")
                if layer == "family":
                    self.families.add(name.removeprefix("top_"))
                bucket = crate_bucket(name, layer, package.get("description", ""))
                self.crates[name] = bucket
                for target in [manifest.get("lib", {}), *manifest.get("bin", [])]:
                    if "name" in target:
                        self.crates[target["name"].replace("-", "_")] = bucket

    def classify(self, symbol):
        symbol = normalize(symbol)
        crate, *parts = owner_path(symbol).replace("-", "_").split("::")
        if crate in ("std", "core", "alloc", "libc", "libm", "kernel", "compiler_builtins"):
            return RUNTIME
        if symbol.endswith((" [kernel]", " [runtime]")) or LIBRARY.match(symbol):
            return RUNTIME
        # stackcollapse prefixes chains with the process name (e.g. top-bench).
        if not parts:
            return RUNTIME if RUNTIME_FN.match(symbol) else UNKNOWN
        bucket = self.crates.get(crate)
        if not bucket:
            # A capture can be from a newer branch than this checkout.
            if crate.startswith(("top_machine_", "top_arcade_")):
                return "system.board_io"
            return ROLE.get(crate[4:], UNKNOWN) if crate.startswith("top_") else UNKNOWN
        if any(INSTRUMENTATION.match(part) for part in parts):
            return "engine.instrumentation"
        if crate == "top_gfx" and parts[0] == "pvr2":
            return "system.video"
        if crate == "top_core" and parts[0] in self.families:
            for part in parts[1:]:
                # An in-core audio module is device work. The separate top-audio
                # crate is shared output plumbing.
                prefix = part.split("_")[0]
                if prefix == "audio":
                    return "system.audio"
                role = self.crates.get("top_" + part) or ROLE.get(prefix)
                if role in ("system.video", "system.audio", "system.cpu"):
                    return role
            return "system.board_io"
        return bucket


def frame(symbol, image=""):
    symbol = normalize(symbol)
    if LIBRARY.search(image) and not RUNTIME_FN.match(symbol):
        return symbol + " [runtime]"
    return symbol


def folded(lines):
    """Yield (root-to-leaf stack, weight). Folded stacks already carry counts."""
    for number, line in enumerate(lines, 1):
        if not line.strip() or line.lstrip().startswith("#"):
            continue
        match = re.fullmatch(r"(.+?)\s+(\d+)", line.strip())
        if not match:
            raise ValueError(f"invalid folded stack at line {number}")
        yield [normalize(s) or "[unknown]" for s in match[1].split(";")], int(match[2])


PERF_ADDRESS = re.compile(r"^\s*(?:0x)?[0-9a-fA-F]+\s+")
PERF_HEADER = re.compile(r"\b\d+(?:\.\d+)?:\s+(?:\d+\s+)?\S+:\s*(.*)$")


def perf_frame(line):
    """Split the final balanced image group, leaving Rust function types intact."""
    line = line.rstrip()
    address = PERF_ADDRESS.match(line)
    if not address or not line.endswith(")"):
        return None
    depth = 0
    for i in range(len(line) - 1, address.end(), -1):
        if line[i] == ")":
            depth += 1
        elif line[i] == "(":
            depth -= 1
            if not depth:
                if line[i - 1].isspace():
                    return frame(line[address.end():i], line[i + 1:-1])
                break
    return None


def perf_script(lines):
    """Default perf script output lists the sampled instruction first."""
    stack = []
    pending = False
    for line in lines:
        if line.lstrip().startswith("#"):
            continue
        header = PERF_HEADER.search(line)
        if header or not line.strip():
            if stack or pending:
                yield stack[::-1] or ["[unknown]"], 1
            stack = []
            pending = bool(header)
            if not header:
                continue
            line = header[1]  # Single-line sample without a call chain.
        if symbol := perf_frame(line):
            stack.append(symbol)
    if stack or pending:
        yield stack[::-1] or ["[unknown]"], 1


def mac_sample(lines):
    """Convert sample's inclusive tree to exclusive weights, per thread."""
    stack = []

    def pop():
        names = [entry[1] for entry in stack]
        _, _, remaining = stack.pop()
        if remaining < 0:
            raise ValueError("sample child counts exceed parent count")
        if remaining:
            yield names, remaining

    active = False
    for line in lines:
        if line.strip() == "Call graph:":
            active = True
            continue
        if not active:
            continue
        if line.lstrip().startswith(("Total number in stack", "Sort by top", "Binary Images:")):
            break
        match = re.match(r"^([\s+!:|/-]*)(\d+)\s+(.+)", line.expandtabs())
        if not match:
            continue
        prefix, count, label = match.groups()
        depth = len(prefix)
        while stack and stack[-1][0] >= depth:
            yield from pop()
        if stack:
            stack[-1][2] -= int(count)
        symbol, _, image = label.partition("(in ")
        symbol = re.split(r"\s+\+ \d+|\s+\[0x", symbol)[0]
        if label.startswith("Thread_"):
            symbol = "[thread]"
        stack.append([depth, frame(symbol, image), int(count)])
    while stack:
        yield from pop()


def analyze(stacks, *, frames=None, wall_seconds=None, taxonomy=None):
    """Charge each sample once in each view, even for recursive stacks."""
    classify = lru_cache(maxsize=32768)((taxonomy or Taxonomy()).classify)
    counts = {view: Counter() for view in ("self", "caller")}
    for stack, weight in stacks:
        if not weight:
            continue
        if weight < 0 or not stack:
            raise ValueError("expected a nonempty stack with positive weight")
        leaf = stack[-1]
        owner = leaf
        if classify(leaf) == RUNTIME:
            for caller in reversed(stack[:-1]):
                if classify(caller) not in (RUNTIME, UNKNOWN):
                    owner = caller
                    break
        counts["self"][leaf] += weight
        counts["caller"][owner] += weight
    total = counts["self"].total()
    if not total:
        raise ValueError("no samples found, check the input format or record a longer run")
    buckets = {key: {"self": 0, "caller": 0} for key in BUCKETS}
    functions = {}
    for symbol in sorted(counts["self"].keys() | counts["caller"].keys()):
        bucket = classify(symbol)
        row = functions[symbol] = {"bucket": bucket}
        for view, values in counts.items():
            row[view] = values[symbol]
            buckets[bucket][view] += values[symbol]
            if "." in bucket:
                buckets[bucket.split(".")[0]][view] += values[symbol]
    return dict(schema=SCHEMA, samples=total, frames=frames, wall_seconds=wall_seconds,
                ms_per_frame=1000 * wall_seconds / frames if wall_seconds and frames else None,
                buckets=buckets, functions=functions)


def share(report, row, view):
    return row.get(view, 0) / report["samples"]


def compare(before, after):
    """Compare normalized shares and, where possible, absolute time per frame."""
    for report in (before, after):
        if report.get("schema") != SCHEMA or report.get("samples", 0) <= 0:
            raise ValueError(f"expected a nonempty {SCHEMA} report")
    for field in ("system", "workload", "event"):
        if before.get(field) and after.get(field) and before[field] != after[field]:
            raise ValueError(f"incompatible {field}: {before[field]} vs {after[field]}")
    old_ms, new_ms = before["ms_per_frame"], after["ms_per_frame"]
    timed = old_ms is not None and new_ms is not None

    def delta(old, new):
        result = {}
        for view in ("self", "caller"):
            a, b = share(before, old, view), share(after, new, view)
            result[view + "_pp"] = 100 * (b - a)
            if timed:
                result[view + "_ms"] = b * new_ms - a * old_ms
        return result

    buckets = {key: delta(before["buckets"][key], after["buckets"][key]) for key in BUCKETS}
    functions = {}
    for name in sorted(before["functions"].keys() | after["functions"].keys()):
        old, new = before["functions"].get(name, {}), after["functions"].get(name, {})
        changes = delta(old, new)
        if any(changes.values()):
            functions[name] = dict(bucket=(new or old)["bucket"], **changes)
    return dict(schema="engine_cost_diff_v1", buckets=buckets, functions=functions,
                ms_per_frame=new_ms - old_ms if timed else None)


def render(report, top):
    """One Markdown format for terminal output and review comments."""
    diff = report["schema"] != SCHEMA
    ms = report["ms_per_frame"]
    if diff:
        lines = ["## Candidate minus baseline", ""]
        heading = "Self Δ pp | Caller Δ pp"
        if ms is not None:
            lines += [f"Frame time change {ms:+.3f} ms", ""]
        else:
            lines += ["Share changes only. Absolute speed requires two timed reports.", ""]
    else:
        lines = ["## Engine vs system", "", f"{report['samples']:,} samples"]
        heading = "Self % | Caller %"
        if report.get("frames"):
            lines[-1] += f" · {report['frames']:,} frames"
        if ms is not None:
            lines[-1] += f" · {ms:.3f} ms/frame ({ms * 6:.1f}% of 16.67 ms at 60 Hz)"
        elif report.get("frames"):
            lines[-1] += " · ms/frame unavailable without elapsed time"
        if report.get("event"):
            lines[-1] += f" · {report['event']}"
        if report.get("wall_seconds"):
            lines[-1] += f" · {report['wall_seconds']:.6f} s wall"
        if report.get("timing"):
            lines += ["", report["timing"]]
        if report.get("counters"):
            lines += ["", " · ".join(f"{key} {value:,}" for key, value in sorted(report["counters"].items()))]
        lines.append("")
    if ms is not None:
        heading += " | Self Δ ms/frame | Caller Δ ms/frame" if diff else " | Self ms/frame | Caller ms/frame"

    def table(title, entries):
        lines.extend([f"| {title} | {heading} |", "| --- |" + " ---: |" * (heading.count("|") + 1)])
        for name, row in entries:
            if diff:
                cells = [f"{row[key]:+.3f}" for key in ("self_pp", "caller_pp", "self_ms", "caller_ms")
                         if key in row]
            else:
                shares = [share(report, row, view) for view in ("self", "caller")]
                cells = [f"{100 * value:.2f}" for value in shares]
                if ms is not None:
                    cells += [f"{ms * value:.3f}" for value in shares]
            label = name.replace("|", r"\|").replace("`", "'")
            lines.append(f"| `{label}` | " + " | ".join(cells) + " |")
        lines.append("")

    table("Owner", [(key, report["buckets"][key]) for key in BUCKETS[:4]])
    table("Component", [(key, report["buckets"][key]) for key in BUCKETS[4:]])
    for group in GROUPS:
        metric = "caller" if not diff else ("caller_ms" if ms is not None else "caller_pp")
        rows = [(name, row) for name, row in report["functions"].items()
                if row["bucket"].startswith(group + ".") and row[metric]]
        rows.sort(key=lambda pair: (-abs(pair[1][metric]), pair[0]))
        lines += [f"### {group.title()} " + ("top movers" if diff else "hot functions"), ""]
        if rows:
            table("Function", rows[:top])
        else:
            lines += ["None.", ""]
    return "\n".join(lines)


# Only map keys with a real synthetic workload. Other families need a cartridge
# hash or a separate runner. Never fall through to top-bench's default MD row.
FIXTURES = {
    "md": "dual", "gba": "gba-light", "gb": "gb", "snes": "snes-light-lorom",
    "nes": "nes-idle-nrom", "psx": "psx", "tdo": "tdo-cel", "ngcd": "ngcd-rewind",
    "n64": "n64-rewind", "channelf": "channelf", "mcd": "mcd-rotation-default",
    "coleco": "coleco-ntsc", "intv": "intv-ntsc", "wswan": "wswan", "vb": "vb-typical",
    "marty": "marty", "a5200": "a5200-blank", "a7800": "a7800-dma", "a8": "a8-spin",
    "lynx": "lynx", "ngp": "ngp", "ngpc": "ngpc", "odyssey2": "odyssey2", "jag": "jag-op",
}


def bench_command(args, output):
    workload = args.workload or FIXTURES.get(args.system)
    if not workload:
        raise ValueError("specify --system with a built-in fixture, --workload ROW or -- COMMAND ...")
    if workload == "ngcd-rewind" and args.frames and args.frames < 1200:
        raise ValueError("ngcd-rewind requires at least 1200 frames")
    fields = args.frames or (1200 if workload in ("ngcd-rewind", "n64-rewind") else 600)
    command = [args.binary, workload, "--fields", str(fields), "--json", str(output)]
    if not workload.startswith("snes-"):
        command.append("--wall-only")
    if re.fullmatch(r"[a-fA-F0-9]{40}", workload) and args.system and args.system != "md":
        command += ["--family", args.system]
    if args.bios_dir:
        command += ["--bios-dir", args.bios_dir]
    return command


HARDWARE = ("instructions", "cycles", "branches", "branch-misses", "cache-misses")


def parse_stat(lines):
    """perf stat -x ';' --no-big-num. Omit unsupported or uncounted events."""
    counters = {}
    for line in lines:
        fields = line.strip().split(";")
        if len(fields) < 3 or not re.fullmatch(r"\d+(?:\.\d+)?", fields[0]):
            continue
        event = fields[2].strip().split(":")[0]
        if event in HARDWARE:
            counters[event] = int(fields[0].split(".")[0])
        elif event == "cpu-clock":
            counters["cpu-clock_" + fields[1]] = float(fields[0])
        elif event == "duration_time":
            counters["wall_seconds"] = float(fields[0]) / 1e9
    if counters.get("cycles") and "instructions" in counters:
        counters["IPC"] = round(counters["instructions"] / counters["cycles"], 4)
    return counters


def stat_command(event):
    events = ("cpu-clock",) if event == "cpu-clock" else HARDWARE
    return ["perf", "stat", "-x", ";", "--no-big-num", "-e",
            ",".join(key + ":u" for key in events) + ",duration_time"]


def choose_event(event, env):
    # Probe an inert command first. Never retry a failed user command.
    choices = ("cycles", "cpu-clock") if event == "auto" else (event,)
    for choice in choices:
        probe = subprocess.run([*stat_command(choice), "--", "true"], env=env,
                               capture_output=True, text=True)
        counters = parse_stat(probe.stderr.splitlines())
        if not probe.returncode and any(key.startswith(choice) for key in counters):
            return choice
        print(f"perf {choice} unavailable: {probe.stderr.strip()}", file=sys.stderr)
    raise ValueError("perf unavailable, check perf_event_paranoid and event support "
                     "or use analyze with an existing capture")


def capture(args, directory):
    if not sys.platform.startswith("linux") or not shutil.which("perf"):
        raise ValueError("live capture requires Linux perf on PATH, or use analyze with saved stacks")
    bench = directory / "bench.json"
    command = args.command[1:] if args.command else bench_command(args, bench)
    if not command:
        raise ValueError("missing command after --")
    env = dict(os.environ, LC_ALL="C")
    event = choose_event(args.event, env)
    stats, data, script = (directory / name for name in ("stat", "perf.data", "script"))
    print(f"Running stat and record separately ({event}:u)", file=sys.stderr)

    def run(argv, stdout=sys.stderr):
        result = subprocess.run(argv, env=env, stdout=stdout)
        if result.returncode:
            raise ValueError(f"perf {argv[1]} or workload failed (status {result.returncode}), "
                             "check workload, perf_event_paranoid and --call-graph support")

    start = time.perf_counter()
    run([*stat_command(event), "-o", str(stats), "--", *command])
    elapsed = time.perf_counter() - start
    counters = parse_stat(stats.read_text().splitlines())
    wall = counters.pop("wall_seconds", None)
    if wall is None:
        print("duration_time unavailable, wall time includes perf stat overhead", file=sys.stderr)
        wall = elapsed
    if event == "cycles":
        missing = [key for key in HARDWARE if key not in counters]
        if missing:
            print("Unavailable counters: " + ", ".join(missing), file=sys.stderr)
    timing = "Whole-command wall time divided by supplied frames."
    frames = args.frames
    plain = None
    if not args.command:
        result = json.loads(bench.read_text())
        frames = result["fields"]
        plain = result.get("plain_ms_per_field")
        if plain is not None:
            timing = "Whole-process sample shares scaled to top-bench plain ms/field."
        else:
            # SNES and rewind rows have no plain field timing. N64 runs both RAM sizes.
            frames += result.get("warmup", result.get("warmup_fields", 0))
            if command[1] == "n64-rewind":
                frames *= 2
            timing = "Whole-command wall time per field including warmup and setup."
    run(["perf", "record", "-e", event + ":u", "-F", str(args.frequency), "-g",
         "--call-graph", args.call_graph, "-o", str(data), "--", *command])
    with script.open("w") as out:
        run(["perf", "script", "-i", str(data), "--demangle"], stdout=out)
    with script.open(errors="replace") as source:
        report = analyze(perf_script(source), frames=frames, wall_seconds=wall)
    if plain is not None:
        report["ms_per_frame"] = plain
    if not args.command:
        report["workload"] = command[1]
        if "state" in result:
            report["state"] = result["state"]
    report.update(event=event, counters=counters, timing=timing if frames else None,
                  frequency=args.frequency, call_graph=args.call_graph)
    return report


def positive(value):
    number = int(value)
    if number <= 0:
        raise argparse.ArgumentTypeError("expected a positive integer")
    return number


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    modes = parser.add_subparsers(dest="mode", required=True)
    readers = {"folded": folded, "perf_script": perf_script, "sample": mac_sample}
    for mode, help_text in (
        ("profile", "run a repeatable command twice under Linux perf, or read saved stacks"),
        ("analyze", "read saved stacks on any platform"),
        ("compare", "compare two JSON reports, candidate minus baseline"),
    ):
        sub = modes.add_parser(mode, help=help_text, description=help_text)
        sub.add_argument("--json", type=Path, help="write the full report including all functions")
        sub.add_argument("--top", type=positive, default=10, help="functions per group (default 10)")
        if mode == "compare":
            sub.add_argument("baseline", type=Path)
            sub.add_argument("candidate", type=Path)
            continue
        source = sub.add_mutually_exclusive_group(required=mode == "analyze")
        for key in readers:
            source.add_argument("--" + key.replace("_", "-"), type=Path, metavar="FILE")
        sub.add_argument("--system", help="system label or top-bench family key")
        sub.add_argument("--frames", type=positive, help="frames in the capture or top-bench fields")
        sub.add_argument("--wall-seconds", type=float, help="elapsed time for offline stacks")
        if mode == "profile":
            sub.add_argument("--binary", default="top-bench", help="top-bench path (default PATH)")
            sub.add_argument("--workload", help="top-bench row or cartridge SHA-1")
            sub.add_argument("--bios-dir")
            sub.add_argument("--event", choices=("auto", "cycles", "cpu-clock"), default="auto")
            sub.add_argument("--frequency", type=positive, default=499, help="samples/s (default 499)")
            sub.add_argument("--call-graph", choices=("dwarf", "fp"), default="dwarf")
            sub.add_argument("command", nargs=argparse.REMAINDER, help="-- COMMAND [ARG ...]")
    args = parser.parse_args(argv)
    try:
        if args.mode == "compare":
            report = compare(json.loads(args.baseline.read_text()), json.loads(args.candidate.read_text()))
        else:
            reader = next((name for name in readers if getattr(args, name)), None)
            if args.mode == "profile" and args.command:
                if args.command[0] != "--" or reader or args.workload or args.bios_dir:
                    raise ValueError("use -- COMMAND ... separately from bench options or saved stacks")
            if reader:
                wall = args.wall_seconds
                if wall is not None and (not math.isfinite(wall) or wall <= 0):
                    raise ValueError("--wall-seconds must be positive and finite")
                with getattr(args, reader).open(encoding="utf-8", errors="replace") as lines:
                    report = analyze(readers[reader](lines), frames=args.frames, wall_seconds=wall)
                report["source"] = reader
                if args.mode == "profile" and args.workload:
                    report["workload"] = args.workload
            else:
                if args.wall_seconds is not None:
                    raise ValueError("--wall-seconds is only for offline stacks")
                with tempfile.TemporaryDirectory(prefix="engine-cost-") as directory:
                    report = capture(args, Path(directory))
            report["system"] = args.system
        if args.json:
            args.json.write_text(json.dumps(report, indent=2, sort_keys=True, allow_nan=False) + "\n",
                                 encoding="utf-8")
        print(render(report, args.top))
    except (OSError, ValueError, KeyError, TypeError, AttributeError) as error:
        parser.error(str(error))


if __name__ == "__main__":
    main()
