#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
"""Capture PCFXemu fixture observations and compare them offline."""

import argparse
import csv
import hashlib
import itertools
import json
import os
from pathlib import Path
import re
import shutil
import signal
import struct
import subprocess
import sys
import wave


PIN = "46e09734a9204c0bee09736bc54c68ba358abf55"
PROFILE = "pcfxemu-accurate-v1"
SCENARIOS = {"mailbox": 0xFFF00030, "mailbox-io": 0xFFF00040}
MAILBOX = (0x58464350, 1, 42)
OPTIONS = [
    "--pcfx", "--disable-3d-hardware", "--no-fxbmp", "--game-patches-off", "all",
    "--horizontal", "dots", "--analog", "off", "--chroma-filter", "off",
    "--vdc-phase", "18", "--seek-audio-delay", "--pad", "0x0000",
]


def sha256(data):
    return hashlib.sha256(data).hexdigest()


def write_json(path, value):
    with path.open("x", encoding="ascii") as output:
        json.dump(value, output, indent=2, sort_keys=True)
        output.write("\n")


def validate_trace(trace, scenario):
    lines = trace.read_text(encoding="ascii").splitlines()
    if not lines or lines[0] != "pcfx-trace-v1":
        raise ValueError("missing trace header")
    rows = [json.loads(line) for line in lines[1:]]
    cpu = [row for row in rows if row["kind"] == "cpu"]
    if (not cpu or rows[-1] != cpu[-1] or cpu[0]["pc"] != 0xFFFFFFF0
            or cpu[-1]["pc"] != SCENARIOS[scenario]):
        raise ValueError("trace lacks the reset-to-completion window")
    for row in cpu:
        if len(row["gpr"]) != 32 or len(row["sys"]) != 32 or row["gpr"][0] != 0:
            raise ValueError("invalid V810 register snapshot")
    actual = [
        (row["space"], row["direction"], row["width"], row["address"], row["value"])
        for row in rows if row["kind"] == "bus"
    ]
    expected = []
    if scenario == "mailbox-io":
        expected.extend([
            ("io", "w", 2, 0xC80, 1),
            ("io", "r", 2, 0xC80, 1),
            ("mem", "r", 4, 0x1000, 0),
        ])
    expected.extend([
        ("mem", "w", 4, 0x1004, 0), ("mem", "w", 4, 0x1000, MAILBOX[0]),
        ("mem", "w", 4, 0x1008, MAILBOX[2]), ("mem", "w", 4, 0x1004, MAILBOX[1]),
    ])
    if actual != expected:
        raise ValueError(f"unexpected fixture accesses: {actual!r}")
    return len(rows)


def video_frames(path, count):
    with path.open(encoding="ascii", newline="") as stream:
        reader = csv.DictReader(stream)
        if reader.fieldnames != [
            "frame", "region_width", "region_height", "changed_pixels", "fnv64",
        ]:
            raise ValueError("unexpected frame CSV format")
        frames = []
        for index, row in enumerate(reader):
            width, height = int(row["region_width"]), int(row["region_height"])
            if (int(row["frame"]) != index or min(width, height) <= 0
                    or not re.fullmatch(r"[0-9a-f]{16}", row["fnv64"])):
                raise ValueError(f"invalid video digest at field {index}")
            frames.append({"width": width, "height": height, "fnv64": row["fnv64"]})
    if len(frames) != count:
        raise ValueError("video digest count differs from requested fields")
    return frames


def audio_digest(path):
    with wave.open(str(path), "rb") as wav:
        if (wav.getframerate(), wav.getnchannels(), wav.getsampwidth()) != (44100, 2, 2):
            raise ValueError("expected 44.1 kHz stereo s16le audio")
        count = wav.getnframes()
        data = wav.readframes(count)
    if count == 0 or len(data) != count * 4:
        raise ValueError("missing or truncated PCM audio")
    return {"sample_frames": count, "sha256": sha256(data)}


def capture(args):
    emulator = args.emulator.resolve(strict=True)
    source = emulator.parent
    head = subprocess.check_output(["git", "-C", source, "rev-parse", "HEAD"], text=True)
    if head.strip() != PIN or subprocess.check_output(
        ["git", "-C", source, "status", "--porcelain", "--untracked-files=no"]
    ):
        raise ValueError(f"expected a clean source checkout at {PIN} beside the executable")
    image = args.boot.read_bytes()
    if len(image) != 0x100000:
        raise ValueError("expected a 1 MiB synthetic boot ROM")
    gdb = shutil.which("gdb")
    if gdb is None:
        raise ValueError("GDB with Python support is required")

    out = args.output.resolve()
    out.mkdir()
    (out / "home").mkdir()
    (out / "save").mkdir()
    (out / "pcfx.rom").write_bytes(image)
    boot_hash = sha256(image)
    probe = Path(__file__).with_name("pcfx_oracle_gdb.py").resolve()
    env = {
        "HOME": str(out / "home"), "PATH": os.defpath, "LC_ALL": "C", "TZ": "UTC",
        "TOP_PCFX_STOP_PC": f"{SCENARIOS[args.scenario]:08x}",
        "TOP_PCFX_BOOT_SHA256": boot_hash,
    }
    command = [
        gdb, "-nx", "-batch", "--return-child-result", "-iex", "set auto-load off",
        "-ex", "set disable-randomization off", "-x", probe, "--args", emulator,
        "--bios-dir", "./pcfx.rom", "--save-dir", "./save", *OPTIONS,
        "--frames", str(args.frames), "--frame-csv", "frames.csv", "--wav", "audio.wav",
        "--dump", "ram", "ram.bin",
    ]
    log_path = out / "runner.log"
    with log_path.open("wb") as log, subprocess.Popen(
        command, cwd=out, env=env, stdout=log, stderr=subprocess.STDOUT,
        start_new_session=True,
    ) as runner:
        try:
            status = runner.wait(timeout=60)
        except (KeyboardInterrupt, subprocess.TimeoutExpired):
            os.killpg(runner.pid, signal.SIGKILL)
            runner.wait()
            raise
        if status:
            raise ValueError(f"GDB/PCFXemu exited with status {status}. See {log_path}")

    trace = out / "trace.jsonl"
    row_count = validate_trace(trace, args.scenario)
    ram = (out / "ram.bin").read_bytes()
    if len(ram) != 0x200000 or struct.unpack_from("<3I", ram, 0x1000) != MAILBOX:
        raise ValueError("fixture failed the mailbox or RAM size check")
    audio = audio_digest(out / "audio.wav")
    report = re.search(
        rb"^ran_frames=(\d+) audio_frames=(\d+) final_pad=0x0000"
        rb" video_backend=upstream huc6273=disabled$",
        (out / "runner.log").read_bytes(), re.MULTILINE,
    )
    if not report or tuple(map(int, report.groups())) != (args.frames, audio["sample_frames"]):
        raise ValueError("runner reported a different capture configuration or length")

    write_json(out / "run.json", {
        "scenario": args.scenario, "profile": PROFILE, "source": PIN,
        "binary_sha256": sha256(emulator.read_bytes()), "boot_sha256": boot_hash,
        "observations": {
            "trace_rows": row_count, "trace_sha256": sha256(trace.read_bytes()),
            "ram_sha256": sha256(ram), "mailbox": list(MAILBOX),
            "video": video_frames(out / "frames.csv", args.frames), "audio": audio,
        },
    })


def read_run(directory):
    return json.loads((directory / "run.json").read_text(encoding="ascii"))


def compare(left, right):
    a, b = read_run(left), read_run(right)
    for key in ("scenario", "profile", "boot_sha256"):
        if a[key] != b[key]:
            raise ValueError(f"incompatible {key}: {a[key]!r} and {b[key]!r}")
    if a["observations"].keys() != b["observations"].keys():
        raise ValueError("observation fields differ")
    keys = sorted(a["observations"], key=lambda key: key != "trace_sha256")
    for key in keys:
        value = a["observations"][key]
        other = b["observations"][key]
        if value == other:
            continue
        if key == "trace_sha256":
            with (left / "trace.jsonl").open() as lhs, (right / "trace.jsonl").open() as rhs:
                for number, (x, y) in enumerate(itertools.zip_longest(lhs, rhs), 1):
                    if x != y:
                        raise ValueError(f"trace line {number}: {x!r} != {y!r}")
        raise ValueError(f"{key}: {value!r} != {other!r}")
    print(f"{a['scenario']}: observations agree")


def manifest(args):
    runs = []
    for left, right in args.pair:
        if left.resolve() == right.resolve():
            raise ValueError("golden candidates require two separate captures")
        compare(left, right)
        a, b = read_run(left), read_run(right)
        if a != b or a["source"] != PIN or a["profile"] != PROFILE:
            raise ValueError("golden candidates must agree and use the same pinned build")
        if len(a["observations"]["video"]) != 2:
            raise ValueError("golden candidates must capture two fields")
        runs.append(a)
    if sorted(run["scenario"] for run in runs) != sorted(SCENARIOS):
        raise ValueError("supply one independent capture pair for each fixture")
    write_json(args.output, {
        "schema": 1, "evidence": "differential-agreement",
        "runs": sorted(runs, key=lambda run: run["scenario"]),
    })


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    modes = parser.add_subparsers(dest="mode", required=True)
    run = modes.add_parser("capture")
    run.add_argument("--emulator", type=Path, required=True)
    run.add_argument("--boot", type=Path, required=True)
    run.add_argument("--scenario", choices=SCENARIOS, required=True)
    run.add_argument("--frames", type=int, default=2, choices=range(1, 9), metavar="1..8")
    run.add_argument("output", type=Path)
    diff = modes.add_parser("compare")
    diff.add_argument("left", type=Path)
    diff.add_argument("right", type=Path)
    record = modes.add_parser("manifest")
    record.add_argument("--pair", nargs=2, action="append", type=Path, required=True)
    record.add_argument("output", type=Path)
    args = parser.parse_args()
    try:
        if args.mode == "capture":
            capture(args)
        elif args.mode == "compare":
            compare(args.left, args.right)
        else:
            manifest(args)
    except (OSError, ValueError, KeyError, subprocess.SubprocessError, wave.Error) as error:
        print(f"pcfx-oracle: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
