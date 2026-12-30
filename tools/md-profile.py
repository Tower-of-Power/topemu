#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
"""Count and profile one md-bench workload under `Play` (Linux, x86-64).

Instruction counts are the comparison metric (prior discussion): they repeat to
five digits under any host load. Cycles and wall time mean something only
when the pinned CPU's SMT sibling is idle. The optional sampler records an
instruction-weighted program counter, and with --callchain the kernel's
frame-pointer call chain, then charges each sample to a component.

The gate protocol (4c-0, MD cost gate):
`md-bench hold WORKLOAD 3` warms up one emulated second in each process,
then this tool counts the main thread's retired user-space instructions
over exactly three emulated seconds of unobserved `Play`, nine times, and
reports the median:

    tools/md-profile.py full --binary target/release/md-bench \\
        --seconds 3 --repeat 9 --cpu 5 --json full.json

The synthetic svp-* workloads count 60 complete NTSC fields per nominal
second and report instructions per field. No external media is required.

Other tools import the same counter instead of re-implementing it:

    spec = importlib.util.spec_from_file_location("md_profile", "tools/md-profile.py")
    md_profile = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(md_profile)
    md_profile.gate_count(binary, "full", cpu=5)   # {"median": ..., "runs": [...]}
    md_profile.count(binary, "full", 3, cpu=5)     # one run: instructions

Every count is checked: the counter must have run for its whole enabled
time (no multiplexing), the read must be complete and the count nonzero,
md-bench must follow the READY/DONE protocol exactly and exit 0. Any
failure raises ProfileError; the child is killed and reaped, and every
descriptor is closed.

Breakdown (a diagnostic, never a gate input):

    CARGO_PROFILE_RELEASE_DEBUG=line-tables-only \\
    RUSTFLAGS="-C force-frame-pointers=yes" \\
    cargo build --release -p md-bench
    TOP_MD_TESTROM_DIR=... tools/md-profile.py full --cpu 3 --seconds 8 \\
        --sample 200003 --callchain

Without --sample only the counters run, and the binary needs no debug info.
--cpu pins md-bench alone, so the sampler's drain thread does not share its
CPU; wall time is still only a quiet-host figure.
"""
import argparse
import collections
import ctypes
import fcntl
import hashlib
import json
import mmap
import os
import platform
import re
import statistics
import struct
import subprocess
import sys
import threading
import time

PAGE = mmap.PAGESIZE
RING_PAGES = 512
USER_CONTEXT = 0xFFFF_FFFF_FFFF_F000
MAX_CHAIN = 64

INSTRUCTIONS, CYCLES = 1, 0  # PERF_COUNT_HW_*
TOTAL_TIME_ENABLED, TOTAL_TIME_RUNNING = 1, 2  # PERF_FORMAT_*
RECORD_LOST, RECORD_THROTTLE, RECORD_SAMPLE = 2, 5, 9
ENABLE, DISABLE, RESET = 0x2400, 0x2401, 0x2403

# `md-bench hold` warms up this many emulated seconds before READY.
WARMUP_SECONDS = 1
# The 4c-0 gate protocol: counted interval and runs per workload.
GATE_SECONDS = 3
GATE_RUNS = 9
FIELDS_PER_SECOND = 60  # Field-counted session, resolver and SVP workloads.
WORKLOADS = ("idle", "main", "both", "both-three", "zexall", "full", "ordinary",
             "game", "game-nosram", "full-sinks", "game-sinks", "full-session",
             "full-field-sinks", "game-session", "game-field-sinks", "h40-resolver", "h32-resolver",
             "full-refill", "full-fresh", "full-chunked", "full-whole", "game-chunked", "game-whole",
             "dma", "game-h32", "game-pal", "svp-plain", "svp-halt", "svp-rom",
             "svp-mac", "svp-load", "svp-pm", "svp-dram")
MIN_SAMPLE_PERIOD = 10_000


class ProfileError(RuntimeError):
    """A run that cannot be trusted: no partial result is returned."""


def perf_open(pid, config, period=0, callchain=False):
    """perf_event_attr v0: hardware event, disabled, user space only."""
    sample_type = (1 | (32 if callchain else 0)) if period else 0
    read_format = TOTAL_TIME_ENABLED | TOTAL_TIME_RUNNING
    # disabled, exclude_kernel, exclude_hv, exclude_callchain_kernel
    flags = 1 | 1 << 5 | 1 << 6 | 1 << 21
    attr = struct.pack("=IIQQQQQIIQ", 0, 64, config, period, sample_type, read_format, flags,
                       0, 0, 0)
    syscall = {"x86_64": 298, "aarch64": 241}.get(platform.machine())
    if syscall is None:
        raise ProfileError(f"unsupported host architecture {platform.machine()}")
    libc = ctypes.CDLL(None, use_errno=True)
    fd = libc.syscall(syscall, attr, pid, -1, -1, 0)
    if fd < 0:
        errno = ctypes.get_errno()
        raise ProfileError(f"perf_event_open: {os.strerror(errno)} (errno {errno}); "
                           "is a PMU available and kernel.perf_event_paranoid <= 2?")
    return fd


def parse_count(data):
    """The value of one counter read, or ProfileError if it is not exact.

    The read must hold value, time enabled and time running. A counter that
    was multiplexed (running < enabled) is scaled by the kernel's estimate,
    not counted, so it is rejected rather than scaled.
    """
    if len(data) != 24:
        raise ProfileError(f"short counter read: {len(data)} of 24 bytes")
    value, enabled, running = struct.unpack("=QQQ", data)
    if enabled == 0:
        raise ProfileError("counter was never enabled")
    if running != enabled:
        raise ProfileError(f"counter multiplexed: ran {running} of {enabled} ns")
    if value == 0:
        raise ProfileError("empty count")
    return value


def read_count(fd):
    return parse_count(os.read(fd, 24))


def parse_ready(line, pid):
    match = re.fullmatch(r"READY (\d+)\n", line)
    if not match:
        raise ProfileError(f"md-bench did not start: {line!r}")
    if int(match.group(1)) != pid:
        raise ProfileError(f"md-bench reported pid {match.group(1)}, expected {pid}")
    return pid


def check_options(binary, workload, seconds, *, cpu=None, sample=0, callchain=False, repeat=1):
    """Validate a run before anything is spawned."""
    if workload not in WORKLOADS:
        raise ProfileError(f"unknown workload {workload!r}; one of {', '.join(WORKLOADS)}")
    if not isinstance(seconds, int) or seconds < 1:
        raise ProfileError(f"seconds must be a positive integer, not {seconds!r}")
    if not isinstance(repeat, int) or repeat < 1:
        raise ProfileError(f"repeat must be a positive integer, not {repeat!r}")
    if sample and sample < MIN_SAMPLE_PERIOD:
        raise ProfileError(f"sample period {sample} is below {MIN_SAMPLE_PERIOD}")
    if sample < 0:
        raise ProfileError(f"sample period {sample} is negative")
    if callchain and not sample:
        raise ProfileError("--callchain needs --sample")
    if sample and repeat != 1:
        raise ProfileError("sampling runs once; use --repeat only for counts")
    if not (os.path.isfile(binary) and os.access(binary, os.X_OK)):
        raise ProfileError(f"{binary} is not an executable file")
    if cpu is not None and cpu not in os.sched_getaffinity(0):
        raise ProfileError(f"CPU {cpu} is not available to this process")


class Ring:
    """Drains PERF_RECORD_SAMPLE records from the kernel's ring buffer."""

    def __init__(self, fd, callchain):
        self.map = mmap.mmap(fd, (1 + RING_PAGES) * PAGE)
        self.size = RING_PAGES * PAGE
        self.callchain = callchain
        self.samples = collections.Counter()
        self.lost = 0
        self.throttled = 0

    def read(self, at, length):
        at %= self.size
        first = self.map[PAGE + at:PAGE + min(at + length, self.size)]
        return first + self.map[PAGE:PAGE + length - len(first)]

    def drain(self):
        head = struct.unpack_from("=Q", self.map, 1024)[0]
        tail = struct.unpack_from("=Q", self.map, 1032)[0]
        while tail < head:
            kind, _, size = struct.unpack("=IHH", self.read(tail, 8))
            record = self.read(tail, size)
            if kind == RECORD_SAMPLE:
                ip = struct.unpack_from("=Q", record, 8)[0]
                chain = ()
                if self.callchain:
                    count = struct.unpack_from("=Q", record, 16)[0]
                    ips = struct.unpack_from(f"={count}Q", record, 24)
                    chain = tuple(x for x in ips[1:] if x < USER_CONTEXT and x != ip)[:MAX_CHAIN]
                self.samples[(ip, *chain)] += 1
            elif kind == RECORD_LOST:
                self.lost += struct.unpack_from("=Q", record, 16)[0]
            elif kind == RECORD_THROTTLE:
                self.throttled += 1
            tail += size
        struct.pack_into("=Q", self.map, 1032, tail)

    def close(self):
        self.map.close()


class Hold:
    """One `md-bench hold` child: spawned, checked and always reaped."""

    def __init__(self, binary, workload, seconds, cpu=None):
        self.timeout = 120 + 30 * (WARMUP_SECONDS + seconds)
        env = None
        if workload == "game-nosram":
            workload = "game"
            if not (root := os.environ.get("TOP_MD_TESTROM_DIR")):
                raise ProfileError("assemble game-workloads and set TOP_MD_TESTROM_DIR")
            env = dict(os.environ, TOP_MD_TESTROM_DIR=os.path.join(root, "game-nosram"))
        self.child = subprocess.Popen(
            [binary, "hold", workload, str(seconds)],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True,
            env=env,
            preexec_fn=None if cpu is None else lambda: os.sched_setaffinity(0, {cpu}))
        # A hung child is killed, which turns the blocking readline into EOF.
        self.watchdog = threading.Timer(self.timeout, self.child.kill)
        self.watchdog.start()

    def __enter__(self):
        return self

    def __exit__(self, *_):
        self.watchdog.cancel()
        if self.child.poll() is None:
            self.child.kill()
        self.child.wait()
        for stream in (self.child.stdin, self.child.stdout):
            try:
                stream.close()
            except OSError:
                pass

    def ready(self):
        return parse_ready(self.child.stdout.readline(), self.child.pid)

    def run(self):
        """Release the counted interval and wait for DONE."""
        self.child.stdin.write("\n")
        self.child.stdin.flush()
        line = self.child.stdout.readline()
        if line != "DONE\n":
            raise ProfileError(f"md-bench did not finish: {line!r}")

    def finish(self):
        self.child.stdin.write("\n")
        self.child.stdin.flush()
        try:
            code = self.child.wait(timeout=30)
        except subprocess.TimeoutExpired as error:
            raise ProfileError("md-bench did not exit after DONE") from error
        if code != 0:
            raise ProfileError(f"md-bench exited with status {code}")


def measure(binary, workload, seconds, *, cpu=None, sample=0, callchain=False):
    """One checked run: counts, wall time and, with `sample`, the raw samples."""
    check_options(binary, workload, seconds, cpu=cpu, sample=sample, callchain=callchain)
    fds, ring = [], None
    with Hold(binary, workload, seconds, cpu) as hold:
        try:
            pid = hold.ready()
            fds = [perf_open(pid, INSTRUCTIONS), perf_open(pid, CYCLES)]
            if sample:
                fds.append(perf_open(pid, INSTRUCTIONS, sample, callchain))
                ring = Ring(fds[-1], callchain)
                segments, delta = executable_segments(pid, binary)
            for fd in fds:
                fcntl.ioctl(fd, RESET, 0)
                fcntl.ioctl(fd, ENABLE, 0)
            done = threading.Event()

            def drain():
                while not done.is_set():
                    ring.drain()
                    time.sleep(0.002)

            thread = threading.Thread(target=drain) if ring else None
            if thread:
                thread.start()
            start = time.perf_counter()
            try:
                hold.run()
            finally:
                wall = time.perf_counter() - start
                for fd in fds:
                    fcntl.ioctl(fd, DISABLE, 0)
                done.set()
                if thread:
                    thread.join()
            instructions, cycles = read_count(fds[0]), read_count(fds[1])
            report = {"workload": workload, "seconds": seconds, "warmup": WARMUP_SECONDS,
                      "cpu": cpu, "instructions": instructions, "cycles": cycles, "wall": wall}
            if ring:
                ring.drain()
                read_count(fds[2])
                report.update(samples=ring.samples, lost=ring.lost, throttled=ring.throttled,
                              segments=segments, delta=delta)
            hold.finish()
            return report
        finally:
            if ring:
                ring.close()
            for fd in fds:
                os.close(fd)


def count(binary, workload, seconds=GATE_SECONDS, *, cpu=None):
    """Retired user-space instructions of md-bench's main thread over
    `seconds` emulated seconds of unobserved `Play`, after the warm-up."""
    return measure(binary, workload, seconds, cpu=cpu)["instructions"]


def gate_count(binary, workload, *, seconds=GATE_SECONDS, runs=GATE_RUNS, cpu=None):
    """The 4c-0 protocol: median of `runs` checked counts, one process each."""
    check_options(binary, workload, seconds, cpu=cpu, repeat=runs)
    values = [count(binary, workload, seconds, cpu=cpu) for _ in range(runs)]
    return {"workload": workload, "seconds": seconds, "warmup": WARMUP_SECONDS, "cpu": cpu,
            "runs": values, "median": statistics.median_low(values)}


def executable_segments(pid, binary):
    real = os.path.realpath(binary)
    segments = []
    with open(f"/proc/{pid}/maps") as maps:
        for line in maps:
            fields = line.split()
            if len(fields) >= 6 and "x" in fields[1] and os.path.realpath(fields[5]) == real:
                low, high = (int(x, 16) for x in fields[0].split("-"))
                segments.append((low, high, int(fields[2], 16)))
    program = subprocess.run(["readelf", "-lW", binary], capture_output=True, text=True,
                             check=True).stdout
    delta = next(int(f[2], 16) - int(f[1], 16) for f in (l.split() for l in program.splitlines())
                 if f and f[0] == "LOAD" and "E" in f[-2])
    return segments, delta


def symbolize(binary, addresses):
    addresses = sorted(addresses)
    out = subprocess.run(["llvm-symbolizer", "--inlining", "--output-style=JSON", f"--obj={binary}"],
                         input="\n".join(hex(a) for a in addresses), capture_output=True,
                         text=True, check=True).stdout
    frames = {}
    for line, address in zip(out.splitlines(), addresses):
        frames[address] = [(s.get("FileName", ""), s.get("FunctionName", ""), s.get("Line", 0))
                           for s in json.loads(line).get("Symbol", [])]
    return frames


def repo_frames(frames):
    """(crate, path in crate, function) for the frames inside this repository."""
    out = []
    for file, function, _ in frames:
        m = re.search(r"/(?:crates|tools)/([^/]+)/(.*)", file)
        if m and "tests/support" not in file:
            out.append((m.group(1), m.group(2), function))
    return out


def plain(function):
    """A function name without generic arguments."""
    previous = None
    while previous != function:
        previous, function = function, re.sub(r"(?<=\w)<[^<>]*>", "", function)
    return function


def core_bucket(path, function):
    if path.endswith("chips.rs"):
        if "sound_to" in function:
            return "sound: mixer and glue"
        if re.search(r"render_dots|Dots|dot", function):
            return "VDP: dot loop glue"
        return "device hooks"
    if path.endswith(("board.rs", "decode.rs")):
        return "bus: board decode, storage, lines"
    if path.endswith("effects.rs") or re.search(r"effect_entry|can_look_ahead|covered", function):
        return "bus: effect lookahead"
    if path.endswith("scheduler.rs"):
        if re.search(r"Port<|as top_bus::Bus>|Effect>|sample_effect|storage_rom|Responses"
                     r"|InterruptLine", function):
            return "bus: port, cycle, effect"
        if re.search(r"scheduler::(timing|earliest)|Arbiter", function):
            return "bus: arbitration and timing"
        return "scheduler: Runtime loop"
    return f"other top-core ({path})"


OUTSIDE = "outside the binary (unattributed leaf)"
NO_REPO_FRAME = "no repository frame (unattributed leaf)"


def bucket(frames):
    """Charge a sample to the innermost frame of this repository."""
    for crate, path, function in repo_frames(frames):
        if crate == "top-opn2":
            return "sound: OPN2"
        if crate == "top-psg":
            return "sound: PSG"
        if crate == "top-audio":
            return "sound: mixer and glue"
        if crate == "top-vdp":
            return "VDP: render" if "render" in path else "VDP: slots, FIFO, DMA, ports"
        for cpu, name in (("top-m68000", "68000"), ("top-z80", "Z80")):
            if crate == cpu:
                if not re.search(r"engine\.rs|state\.rs|lib\.rs", path) or function.endswith("::dispatch"):
                    return f"{name}: micro-op actions"
                return f"{name}: phases and sequencing"
        if crate == "top-cart":
            return "bus: cartridge"
        if crate == "top-core":
            return core_bucket(path, function)
    # Inlined standard-library code (memcpy, slice helpers) has no
    # repository frame of its own; charge it by its outer function.
    outer = frames[-1][1] if frames else ""
    if "Runtime<" in outer:
        return "scheduler: Runtime loop"
    if "top_core::" in outer:
        return "bus: port, cycle, effect"
    return NO_REPO_FRAME


UNATTRIBUTED = "unattributed"


def context(chain_frames):
    """Which activity the sample belongs to, from its call chain.

    The scheduler is charged only when a top-core frame is on the chain; a
    chain with none (truncated, or wholly outside the image) is reported as
    unattributed instead of defaulting to the scheduler.
    """
    scheduler = False
    for frames in chain_frames:
        for file, function, _ in frames:
            if "/top-m68000/" in file:
                return "68000"
            if "/top-z80/" in file:
                return "Z80"
            if "sound_to" in function:
                return "sound"
            if re.search(r"render_dots|render_before", function):
                return "VDP"
            if "/top-core/" in file or "top_core::" in function:
                scheduler = True
    return "scheduler" if scheduler else UNATTRIBUTED


def component(name):
    """The headline roll-up of one `[activity] bucket` row (docs §1).

    Chip work is charged to its chip whoever called it: a VDP or sound leaf
    goes to the VDP or sound even under scheduler activity (device changes).
    Everything else goes to its activity: bus port, board and in-entry
    scheduler code under a CPU go to that CPU, the rest to the scheduler.
    Unattributed leaves follow their activity; their volume is printed
    separately and is never silently dropped.
    """
    activity, leaf = name[1:].split("] ", 1)
    if leaf.startswith("VDP:"):
        return "VDP"
    if leaf.startswith("sound:"):
        return "sound"
    if activity in ("68000", "Z80", "VDP", "sound", UNATTRIBUTED):
        return activity
    return "scheduler"


def attribute(report, binary, by="bucket", callchain=False):
    """The breakdown table, in samples, with unattributed volume kept visible."""
    segments, delta = report["segments"], report["delta"]

    def vaddr(address):
        for low, high, offset in segments:
            if low <= address < high:
                return address - low + offset + delta
        return None

    keys = collections.Counter()
    for sample, n in report["samples"].items():
        # Return addresses point after the call; step back into it.
        leaf = vaddr(sample[0])
        callers = tuple(a - 1 for a in map(vaddr, sample[1:]) if a)
        keys[(leaf, *callers)] += n
    frames = symbolize(binary, {a for chain in keys for a in chain if a is not None})
    frames[None] = []
    table = collections.Counter()
    outside = no_context = 0
    for chain, n in keys.items():
        inner = frames[chain[0]]
        if chain[0] is None:
            name = OUTSIDE
            outside += n
        elif by == "bucket":
            name = bucket(inner)
        else:
            repo = repo_frames(inner)
            if not repo:
                name = NO_REPO_FRAME
            elif by == "file":
                name = f"{repo[0][0]}/{repo[0][1]}"
            else:
                name = f"{repo[0][0]} {plain(repo[0][2])[-100:]}"
        if callchain:
            activity = context([frames[a] for a in chain])
            no_context += n if activity == UNATTRIBUTED else 0
            name = f"[{activity}] {name}"
        table[name] += n
    return table, {"outside_binary": outside, "no_activity": no_context}


def main():
    parser = argparse.ArgumentParser(description=__doc__,
                                     formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("workload")
    parser.add_argument("--binary", default="target/release/md-bench")
    parser.add_argument("--cpu", type=int, help="pin md-bench to this CPU")
    parser.add_argument("--seconds", type=int, default=GATE_SECONDS,
                        help="emulated seconds counted after the one-second warm-up")
    parser.add_argument("--repeat", type=int, default=1,
                        help="independent counted runs; reports the median (gate: 9)")
    parser.add_argument("--sample", type=int, default=0, metavar="PERIOD",
                        help="sample every PERIOD user instructions")
    parser.add_argument("--callchain", action="store_true",
                        help="charge samples to 68000, Z80, VDP, sound or scheduler activity")
    parser.add_argument("--by", choices=("bucket", "file", "function"), default="bucket")
    parser.add_argument("--top", type=int, default=40)
    parser.add_argument("--json", help="write counts and the table here")
    args = parser.parse_args()

    try:
        check_options(args.binary, args.workload, args.seconds, cpu=args.cpu,
                      sample=args.sample, callchain=args.callchain, repeat=args.repeat)
        with open(args.binary, "rb") as image:
            digest = hashlib.sha256(image.read()).hexdigest()
        s = args.seconds
        if args.repeat > 1:
            report = gate_count(args.binary, args.workload, seconds=s, runs=args.repeat,
                                cpu=args.cpu)
            table = None
        else:
            report = measure(args.binary, args.workload, s, cpu=args.cpu, sample=args.sample,
                             callchain=args.callchain)
            table = None
            if args.sample:
                table, missing = attribute(report, args.binary, args.by, args.callchain)
        if args.workload.startswith("svp-") or args.workload.endswith(
                ("-resolver", "-refill", "-fresh", "-whole", "-chunked")):
            count = report["median"] if args.repeat > 1 else report["instructions"]
            print(f"{args.workload}: {count / (s * FIELDS_PER_SECOND):,.0f} instructions/field "
                  f"over {args.repeat} runs")
        elif args.repeat > 1:
            for value in report["runs"]:
                print(f"{args.workload}: {value / s / 1e9:.4f} G instructions")
            print(f"{args.workload}: median {report['median'] / s / 1e9:.4f} G instructions "
                  f"per emulated s over {args.repeat} runs")
        else:
            print(f"{args.workload}: {report['instructions'] / s / 1e9:.4f} G instructions, "
                  f"{report['cycles'] / s / 1e9:.4f} G cycles, "
                  f"{report['wall'] / s:.4f} wall s per emulated s")
        report["binary_sha256"] = digest
    except ProfileError as error:
        sys.exit(f"md-profile: {error}")
    if table is not None:
        total = sum(table.values())
        instructions = report["instructions"]
        print(f"{total} samples; {report['lost']} lost, {report['throttled']} throttle records; "
              f"{missing['outside_binary']} with a leaf outside the binary, "
              f"{missing['no_activity']} with no activity on the chain")
        print("share of sampled instructions, G instructions per emulated s (scaled)")
        for name, n in table.most_common(args.top):
            print(f"{100 * n / total:6.2f}% {instructions * n / total / s / 1e9:7.3f}  {name}")
        rollup = collections.Counter()
        if args.callchain and args.by == "bucket":
            for name, n in table.items():
                rollup[component(name)] += n
            print("roll-up by component")
            for name, n in rollup.most_common():
                print(f"{100 * n / total:6.2f}% {instructions * n / total / s / 1e9:7.3f}  {name}")
        for key in ("samples", "segments", "delta"):
            del report[key]
        report.update(sampled=total, unattributed=missing, table=dict(table),
                      rollup=dict(rollup))
    if args.json:
        with open(args.json, "w") as out:
            json.dump(report, out, indent=1)


if __name__ == "__main__":
    main()
