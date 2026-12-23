#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
"""Measure what one field of every system costs, and print the table.

    tools/system-census.py run --binary topemu --bios DIR --out rows.jsonl MEDIA
    tools/system-census.py table rows.jsonl

MEDIA is a folder. Without --list every file in it is one workload. A list has
one JSON object per line, in the order to run:

    {"path": "relative/game.zip", "system": "sms", "input": "start.json",
     "options": {"KEY": "value"}, "warmup": 900, "scene": "in game"}

Only `path` is required; it may hold a glob. `input` is relative to the list.
`scene` is what the measured fields show, for the reader of the table: the
census cannot tell a game from a BIOS screen. `options` are per-game settings,
by their settings-file keys. A zip with one file is unpacked first; any other
zip is a set and stays whole.

--copy copies one workload at a time to a scratch folder and deletes it after
the run, for media on a network mount. The firmware folder may have subfolders
and zips: the tool gives TopEmu a flat copy.

The runs use the release `topemu --census`, which opens no window and plays no
sound. Rows are appended as they finish. They name media by SHA-1 only.
See docs/tools/system-census.md.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import threading
import zipfile

COMPANIONS = {".cue", ".gdi", ".toc"}
# Above this load the times of a row are not to be trusted.
BUSY = 2
TRACKS = {".bin", ".iso", ".wav", ".img", ".sub"}


def digest(path, name):
    """`hashlib.file_digest` needs Python 3.11; macOS comes with an older one."""
    hash_ = hashlib.new(name)
    with path.open("rb") as data:
        while block := data.read(1 << 20):
            hash_.update(block)
    return hash_.hexdigest()


def flat_firmware(source, target):
    """Every firmware image in one folder, zips unpacked beside the original."""
    def put(name, write):
        path = target / name
        count = 1
        while path.exists():
            path = target / f"{count}-{name}"
            count += 1
        write(path)

    for path in sorted(p for p in source.rglob("*") if p.is_file()):
        put(path.name, lambda to, path=path: shutil.copyfile(path, to))
        if zipfile.is_zipfile(path):
            with zipfile.ZipFile(path) as archive:
                for member in archive.infolist():
                    if not member.is_dir():
                        put(Path(member.filename).name,
                            lambda to, data=archive.read(member): to.write_bytes(data))


def workloads(media, listing):
    if listing is None:
        files = sorted(p for p in media.rglob("*")
                       if p.is_file() and not p.name.startswith("."))
        sheets = {p.parent for p in files if p.suffix.lower() in COMPANIONS}
        for path in files:
            if not (path.parent in sheets and path.suffix.lower() in TRACKS):
                yield {"path": str(path.relative_to(media))}, path
        return
    for line in listing.read_text().splitlines():
        if not line.strip():
            continue
        work = json.loads(line)
        exact = media / work["path"]
        if exact.exists() or Path(work["path"]).is_absolute():
            found = [exact] if exact.exists() else []
        else:
            found = sorted(media.glob(work["path"]))
        yield work, found[0] if len(found) == 1 else None


def staged(path, scratch, copy):
    """The file to open: unpacked or copied to scratch when needed."""
    if zipfile.is_zipfile(path):
        with zipfile.ZipFile(path) as archive:
            members = [m for m in archive.infolist() if not m.is_dir()]
            if len(members) == 1:
                target = scratch / Path(members[0].filename).name
                with archive.open(members[0]) as data, target.open("wb") as out:
                    shutil.copyfileobj(data, out)
                return target
    if not copy:
        return path
    if path.suffix.lower() in COMPANIONS:
        # The sheet names its tracks, with quotes when a name has spaces.
        text = path.read_text(errors="replace")
        shutil.copyfile(path, scratch / path.name)
        for track in path.parent.iterdir():
            if track.name in text and track != path and track.is_file():
                shutil.copyfile(track, scratch / track.name)
        return scratch / path.name
    shutil.copyfile(path, scratch / path.name)
    return scratch / path.name


def settings(media, options, scratch):
    """A settings file with per-game options, which are keyed by SHA-256."""
    lines = [f'[game_options."{digest(media, "sha256")}"]']
    lines += [f"{json.dumps(key)} = {json.dumps(value)}" for key, value in options.items()]
    path = scratch / "census-settings.toml"
    path.write_text("\n".join(lines) + "\n")
    return path


def load():
    """One-minute load average of the host."""
    return round(os.getloadavg()[0], 1)


def census(command, timeout):
    """Its rows, each with the load when it started and ended, and its error."""
    rows = []
    late = threading.Event()
    with tempfile.TemporaryFile("w+") as messages, \
            subprocess.Popen(command, stdout=subprocess.PIPE, stderr=messages, text=True) as run:
        timer = threading.Timer(timeout, lambda: (late.set(), run.kill()))
        timer.start()
        started = load()
        for line in run.stdout:
            if line.endswith("}\n"):
                ended = load()
                rows.append(json.loads(line) | {"load": [started, ended]})
                started = ended
        code = run.wait()
        timer.cancel()
        messages.seek(0)
        if late.is_set():
            return rows, f"no result in {timeout} s"
        return rows, None if code == 0 else messages.read().strip()


def measure(args, work, path, firmware):
    with tempfile.TemporaryDirectory(dir=args.scratch, prefix="census-") as folder:
        folder = Path(folder)
        media = staged(path, folder, args.copy)
        command = [str(args.binary), "--census", str(media), "--bios-dir", str(firmware),
                   "--warmup", str(work.get("warmup", args.warmup)),
                   "--fields", str(work.get("fields", args.fields))]
        if "system" in work:
            command += ["--system", work["system"]]
        if "input" in work:
            command += ["--input", str(args.list.parent / work["input"])]
        if "options" in work:
            command += ["--config", str(settings(media, work["options"], folder))]
        if args.stages:
            command.append("--stages")
        rows, error = census(command, args.timeout)
        if error is not None:
            # The message of the program can hold a path; the rows are shared.
            for place, name in ((media, "MEDIA"), (folder, "SCRATCH"), (firmware, "FIRMWARE"),
                                (args.list and args.list.parent, "LIST")):
                if place and str(place) != ".":
                    error = error.replace(str(place), name)
            rows.append({"system": work.get("label", work.get("system", "?")),
                         "sha1": digest(media, "sha1"), "error": error})
        for row in rows:
            for key in ("label", "note", "options", "input", "scene"):
                if key in work:
                    row[key] = work[key]
        return rows


def run(args):
    with tempfile.TemporaryDirectory(dir=args.scratch, prefix="census-bios-") as folder:
        firmware = Path(folder)
        flat_firmware(args.bios, firmware)
        with args.out.open("a") as out:
            for number, (work, path) in enumerate(workloads(args.media, args.list), 1):
                if path is None:
                    print(f"workload {number}: no single file matches", file=sys.stderr)
                    continue
                for row in measure(args, work, path, firmware):
                    out.write(json.dumps(row) + "\n")
                    out.flush()
                    print(f"workload {number}: " + (row.get("error") or summary(row)),
                          file=sys.stderr, flush=True)


def summary(row):
    ms = row["field"]["ms"]
    return (f"{row['system']} rewind {'on' if row['rewind'] else 'off'}: "
            f"p50 {ms['p50']:.2f} p99 {ms['p99']:.2f} of {row['budget_ms']:.2f} ms")


def host(row):
    """The host's load around the row. The census itself is a load of one."""
    started, ended = row["load"]
    return f"{started} → {ended}" + (" busy" if max(started, ended) > BUSY else "")


def verdict(row):
    """Against the budget of the row's own field rate, at p50 and p99."""
    ms, budget = row["field"]["ms"], row["budget_ms"]
    if ms["p50"] > budget:
        return "OVER"
    if ms["p99"] > budget:
        return "over at p99"
    return "over half" if ms["p50"] > budget / 2 else "fits"


def millions(spread, key="p50"):
    return "–" if spread is None or spread.get("instructions") is None \
        else f"{spread['instructions'][key] / 1e6:.2f}"


def capture(row):
    """The capture's cost, or `None` when the session made no rewind cut."""
    return row["rewind_capture"] if row["rewind_cut_bytes"] else None


def decimal(spread):
    return "–" if spread is None else f"{spread['p50']:.2f}"


def part(spread):
    return decimal(spread and spread["ms"])


def size(count):
    return "–" if count is None else f"{count / 1024:,.0f}"


def table(args):
    rows = [json.loads(line) for path in args.rows for line in path.read_text().splitlines()]
    head = ["System", "Media SHA-1", "On screen", "Warm-up", "Rewind", "Budget ms", "Field p50 ms", "p99", "worst",
            "Machine", "Disc reads", "Rewind capture", "Audio", "Other", "M instr p50", "p99", "worst",
            "Rewind M instr", "Other threads M instr", "PCM/field", "State KiB",
            "Rewind cut KiB", "Host load", "Verdict"]
    print("| " + " | ".join(head) + " |")
    print("|---|---|---|---|---|" + "---:|" * (len(head) - 6) + "---|")
    failed = []
    split = []
    for row in rows:
        name = row.get("label", row["system"])
        if row.get("profile"):
            name += f", {row['profile']}"
        if row.get("note"):
            name += f" ({row['note']})"
        if "error" in row:
            failed.append(f"- {name} `{row['sha1'][:12]}`: {row['error']}")
            continue
        if row.get("stages"):
            shares = ", ".join(f"{stage} {share}%" for stage, share in row["stages"][:8])
            split.append(f"- {name} `{row['sha1'][:12]}`: {shares}")
            continue
        field, ms = row["field"], row["field"]["ms"]
        other = row["other_threads_instructions"]
        cells = [name, f"`{(row['data_sha1'] or row['sha1'])[:12]}`",
                 row.get("scene", "not checked"), f"{row['warmup']}" + (" + input" if "input" in row else ""),
                 "on" if row["rewind"] else "off",
                 f"{row['budget_ms']:.2f}", f"{ms['p50']:.2f}", f"{ms['p99']:.2f}",
                 f"{ms['worst']:.2f}", part(row["machine"]), decimal(row["disc_ms"]),
                 part(capture(row)), part(row["audio"]), part(row["other"]), millions(field), millions(field, "p99"),
                 millions(field, "worst"), millions(capture(row)),
                 "–" if other is None else f"{other / 1e6:.2f}",
                 f"{row['audio_frames_per_field']:.0f}", size(row["state_bytes"]) if row["state_bytes"] else "refused",
                 size(row["rewind_cut_bytes"]) + (" (limit)" if row["rewind_limited"] else ""),
                 host(row), verdict(row)]
        print("| " + " | ".join(cells) + " |")
    print("\nThe parts are medians in ms. Machine holds the copy of the picture. Audio goes to a null device; the time of a real "
          "device is not included. A disc is named by its data track. Host load is the "
          "one-minute average when the row started and ended; do not trust the times of a busy row, "
          "only its instructions.")
    for title, lines in (("Not measured", failed), ("Stages, share of the field", split)):
        if lines:
            print(f"\n{title}:\n")
            print("\n".join(lines))


def main():
    parser = argparse.ArgumentParser(description=__doc__,
                                     formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = parser.add_subparsers(required=True)
    runs = commands.add_parser("run", help="measure the media of a folder")
    runs.add_argument("media", type=Path, metavar="MEDIA")
    runs.add_argument("--binary", type=lambda p: Path(p).resolve(), required=True)
    runs.add_argument("--bios", type=Path, required=True)
    runs.add_argument("--out", type=Path, required=True)
    runs.add_argument("--list", type=Path)
    runs.add_argument("--warmup", type=int, default=600)
    runs.add_argument("--fields", type=int, default=1200)
    runs.add_argument("--timeout", type=int, default=900, help="seconds per workload")
    runs.add_argument("--scratch", type=Path, help="where to unpack (default: the system's)")
    runs.add_argument("--copy", action="store_true", help="copy each workload to scratch")
    runs.add_argument("--stages", action="store_true", help="also split the field by stage")
    runs.set_defaults(action=run)
    tables = commands.add_parser("table", help="print the rows as Markdown")
    tables.add_argument("rows", type=Path, nargs="+")
    tables.set_defaults(action=table)
    args = parser.parse_args()
    args.action(args)


if __name__ == "__main__":
    main()
