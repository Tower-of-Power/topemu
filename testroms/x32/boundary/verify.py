#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
"""Replay frozen guest observations. Every invocation starts with cold power."""
import argparse
from concurrent.futures import ThreadPoolExecutor
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tempfile

HERE = Path(__file__).resolve().parent
MODES = ("interpreter", "recompiler")
BUTTONS = ("Start", "A", "B", "C", "Up", "Down", "Left", "Right")
MEMORIES = {"VDP VRAM", "VDP CRAM", "32X DRAM", "32X CRAM"}


def button_mask(chord):
    if chord == "-":
        return 0
    return sum(1 << BUTTONS.index(button) for button in set(chord.split("+")))


def read(name):
    return json.loads((HERE / name).read_text())


def same(where, observed, expected):
    if observed != expected:
        raise ValueError(f"{where}: observed {observed!r}, expected {expected!r}")


def system_resources(stderr, expected):
    resources = {}
    streams = []
    for line in stderr.splitlines():
        if line.startswith("resource "):
            _, name, size, fnv = line.split()
            resources[name] = [int(size), fnv]
        if line.startswith("audio "):
            streams.append(line.removeprefix("audio "))
    same("pinned MIA system resources", resources, expected)
    same("audio callback order", streams, ["PSG PSG", "YM2612 YM2612", "Mega 32X PWM"])


def litmus(args):
    signatures = read("signatures.json")
    resources = read("movies.json")["resource_fnv64"]
    with tempfile.TemporaryDirectory(dir=args.scratch) as work:
        movie = Path(work) / "neutral"
        movie.touch()

        def run(job):
            mode, case, pad, expected = job
            fixture = args.images / f"{case}-{pad}"
            result = subprocess.run(
                [args.oracle, fixture / "probe.32x", mode, "5", movie, fixture],
                capture_output=True, text=True, timeout=90, check=True,
            )
            system_resources(result.stderr, resources)
            rows = [line.split()[1:] for line in result.stdout.splitlines()
                    if line.startswith("result ")]
            same(f"{mode}/{case}/{pad}", [list(map(int, row)) for row in rows], [expected])

        jobs = []
        for mode in MODES:
            for case, groups in signatures[mode].items():
                for pad in range(50) if case == "access" else (0, 9):
                    rows = [g["words"] for g in groups if g["pads"][0] <= pad <= g["pads"][1]]
                    same(f"{case}/{pad} has one expectation", len(rows), 1)
                    jobs.append((mode, case, pad, rows[0]))
        with ThreadPoolExecutor(args.jobs) as pool:
            list(pool.map(run, jobs))
    print(f"{len(jobs)} cold cartridge signatures matched")


def apply_phase(case, state, phase):
    if "active" in state:
        same("active runner", phase["runner"], state["active"])
    for action in phase["actions"]:
        match action:
            case ["set", key, value]:
                state[key] = value
            case ["copy", dst, src]:
                state[dst] = state[src]
            case ["call", target]:
                state["stack"].append(phase["runner"])
                state["active"] = target
            case ["return", caller]:
                same("suspended caller", state["stack"].pop(), caller)
                state["active"] = caller
                state["returns"].append(caller)
            case ["pop", queue, latch]:
                state[latch] = state[queue].pop(0)
            case ["half", index]:
                state["halves"].append(case["bank_words"][state["bank"]][index])
            case ["join"]:
                high, low = state["halves"]
                state["sample"] = high << 16 | low
            case _:
                raise ValueError(f"unknown fixture action {action}")


def advance_cut(case, cursor, presentation, state, cut):
    while cursor < len(case["phases"]):
        phase = case["phases"][cursor]
        next_tick = max(presentation, phase["local"])
        if next_tick >= cut:
            break
        apply_phase(case, state, phase)
        cursor += 1
        presentation = next_tick
    return cursor, presentation


def cuts():
    count = resumed = 0
    for case in read("cuts.json")["scenarios"]:
        for index, (cut, expected) in enumerate(case["cuts"]):
            state = json.loads(json.dumps(case["initial"]))
            cursor, presentation = advance_cut(case, 0, 0, state, cut)
            same(f"{case['name']} at {cut}", state, expected)
            saved = json.dumps([cursor, presentation, state])
            cursor, presentation, restored = json.loads(saved)
            for later, wanted in case["cuts"][index + 1:]:
                cursor, presentation = advance_cut(case, cursor, presentation, restored, later)
                same(f"{case['name']} resumed from {cut} to {later}", restored, wanted)
                resumed += 1
            same(f"{case['name']} consumed all phases", cursor, len(case["phases"]))
            count += 1
    print(f"{count} exclusive presentation prefixes and {resumed} resumed cuts matched")


def capture(scene, path):
    """Fingerprint public callbacks and four independent video memory views."""
    frames, memory = [], {}
    for line in path.read_text().splitlines():
        if line.startswith("memory-hash "):
            _, at, rest = line.split(maxsplit=2)
            name, value = rest.rsplit(" ", 1)
            memory.setdefault(int(at), {})[name] = f"{int(value):016x}"
        elif line[:1].isdigit():
            row = list(map(int, line.split()))
            same("field and video callback", row[:2], [len(frames), len(frames) + 1])
            same("three identified audio streams", len(row), 14)
            frames.append(row)
    same(scene["id"] + " fields", len(frames), scene["fields"])
    if not any(r[3] for r in frames) or not any(r[4] for r in frames):
        raise ValueError(scene["id"] + ": missing visible frame or pressed controller sample")
    windows = {}
    for a, b in scene["checkpoints"]:
        for at in (a, b - 1):
            same(f"video memory views at {at}", set(memory.get(at, {})), MEMORIES)
        rows = frames[a:b]
        windows[str(a)] = {
            "video_pcm": [f"{r[2]:016x}/{r[7]:016x}" for r in rows],
            "pictures": len({r[2] for r in rows}),
            "nonblack_fields": sum(bool(r[3]) for r in rows),
            "stream_frames": [sum(r[i] for r in rows) for i in (8, 10, 12)],
            "stream_peak_to_peak": [max(r[i] for r in rows) for i in (9, 11, 13)],
            "memory_at_ends": [memory[a], memory[b - 1]],
        }
    digest = hashlib.sha256()
    for r in frames:
        digest.update((" ".join(map(str, r)) + "\n").encode())
    return {
        "first_nonblack": next(r[0] for r in frames if r[3]),
        "first_pressed": next(r[0] for r in frames if r[4]),
        "sampled_pressed": sum(r[4] for r in frames),
        "callbacks_sha256": digest.hexdigest(),
        "windows": windows,
    }


def scene_replay(args):
    manifest = read("movies.json")
    scene = next(s for s in manifest["scenes"] if s["id"] == args.scene)
    expected = read("scene-signatures.json")[args.mode][args.scene]
    with tempfile.TemporaryDirectory(dir=args.scratch) as work:
        work = Path(work)
        media = (args.media / scene["cart"]).resolve()
        same(scene["id"] + " cartridge", hashlib.sha1(media.read_bytes()).hexdigest(), scene["cart"])
        cart = work / "cart.32x"
        cart.symlink_to(media)
        movie = work / "input"
        movie.write_text("".join(f"{f} {button_mask(k)}\n"
                                 for f, k in scene["movie"]))
        checks = work / "checks"
        checks.write_text(" ".join(str(f) for a, b in scene["checkpoints"] for f in (a, b - 1)))
        frames = work / "frames"
        with frames.open("w") as out:
            run = subprocess.run([args.oracle, cart, args.mode, str(scene["fields"]), movie],
                           stdout=out, env={**os.environ, "BOUNDARY_CHECKS": str(checks)},
                           stderr=subprocess.PIPE, text=True, check=True)
        system_resources(run.stderr, manifest["resource_fnv64"])
        if args.census:
            rows = [line.split()[1:] for line in run.stderr.splitlines()
                    if line.startswith("attempts ")]
            same("census fields", [int(row[0]) for row in rows], list(range(scene["fields"])))
            args.census.write_text("".join(" ".join(row) + "\n" for row in rows))
        actual = capture(scene, frames)
        for start, window in expected["windows"].items():
            for i, pair in enumerate(window["video_pcm"]):
                same(f"{args.scene} field {int(start) + i} video/PCM",
                     actual["windows"][start]["video_pcm"][i], pair)
        if actual != expected:
            raise ValueError(f"{args.scene}: callback, stream, input or memory signature changed")
    print(f"{args.scene} ({args.mode}), {scene['fields']} fields matched")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    commands.add_parser("cuts")
    for name in ("litmus", "scene"):
        cmd = commands.add_parser(name)
        cmd.add_argument("--oracle", type=Path, required=True)
        cmd.add_argument("--scratch", type=Path, required=True)
        if name == "litmus":
            cmd.add_argument("--images", type=Path, required=True)
            cmd.add_argument("--jobs", type=int, default=2)
        else:
            cmd.add_argument("--media", type=Path, required=True, help="directory of SHA-1 named cartridges")
            cmd.add_argument("--census", type=Path, help="write counted interpreter fields to scratch")
            cmd.add_argument("scene")
            cmd.add_argument("mode", choices=MODES)
    args = parser.parse_args()
    if args.command == "cuts":
        cuts()
    elif args.command == "litmus":
        litmus(args)
    else:
        scene_replay(args)


if __name__ == "__main__":
    main()
