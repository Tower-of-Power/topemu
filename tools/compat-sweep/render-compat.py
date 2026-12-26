#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
"""Publish titles and sweep classifications, never private paths or captures."""

import argparse
from collections import Counter
import html
import json
from pathlib import Path
import re

STATUS = {
    "hypotheses": "Runs",
    "ok": "Runs",
    "device_stop": "Stops (VDP)",
    "stuck": "Stuck at boot",
    "no_picture": "No picture",
    "black": "Black screen",
    "load_error": "Load error",
    "needs_board_profile": "Needs board profile",
    "skipped": "Not run",
}
# Hypotheses reported by the native replay. HACK-0013 is retired and only
# appears in older result files.
HACKS = {
    "U-0292": "HACK-0004", "U-0109": "HACK-0006", "U-0003": "HACK-0009",
    "U-0002": "HACK-0013", "U-0197": "HACK-0010",
}
# Idle controls in the sweep triage cleared these five black-tail flags (reference 369).
INPUT_SENSITIVE = {
    "a3db8661e160e07b09bca03ba0d20ba4e80a4c59",
    "9609f9934a80dba183dab603ae07f445f02b919d",
    "e2b5290d656219636e2422fcf93424ae602c4d29",
    "a9e23c79662949e465f0ac233203dc6039e54867",
    "ac7aa724d6464fbd8e3144a49f3821ff6e42f67a",
}


def records(path):
    with Path(path).open(encoding="utf-8") as source:
        for number, line in enumerate(source, 1):
            if not line.strip():
                continue
            row = json.loads(line)
            if not re.fullmatch(r"[0-9a-f]{40}", row.get("sha1", "")):
                raise ValueError(f"{path}:{number}: invalid SHA-1")
            yield row


def cell(value):
    """Keep file names literal inside a Markdown table, including pipes."""
    value = html.escape(str(value), quote=False)
    for char in "\\`*_[]|":
        value = value.replace(char, f"&#{ord(char)};")
    return value.replace("\n", " ").replace("\r", " ")


def md_status(row):
    if "idle" not in row:
        if row["class"] not in STATUS:
            raise ValueError(f"unsupported class: {row['class']}")
        return STATUS[row["class"]]
    idle = row["idle"]["class"]
    classes = {"ok", "stuck", "no_picture", "black", "silent", "panic",
               "device_stop", "run_error", "load_error", "needs_board_profile"}
    if idle not in classes | {"no_picture_yet"} or row["class"] not in classes | {"strict_stop", "hypotheses"}:
        raise ValueError("unsupported MD class")
    if "environment" in row:
        return {"exercise_peripheral": "Needs exercise peripheral",
                "receiver_service": "Needs receiver service"}[row["environment"]]
    return "Idle " + idle.replace("_", " ")


def notes(row, build):
    hacks = set()
    for event in row.get("strict", {}).get("hypotheses", []):
        for unknown in event.get("unknowns", []):
            if unknown not in HACKS:
                raise ValueError(f"unmapped replay hypothesis: {unknown}")
            if unknown == "U-0003" and event.get("debug_write"):
                hacks.add("HACK-0011")
            else:
                hacks.add(HACKS[unknown])
    parts = sorted(hacks)
    if "idle" in row:
        mode = "Scripted" if row["scripted"] else "Normal"
        parts.append(f"{mode} {row['class']}")
        if row["input_sensitive"]:
            parts.append("Input-sensitive flag (idle control clears it)")
        if "environment" in row:
            parts.append(f"Idle {row['idle']['class']}")
    elif build == "fec6b405" and row["class"] == "black" and row["sha1"] in INPUT_SENSITIVE:
        parts.append("Input-sensitive flag (idle control clears it)")
    return "; ".join(parts) or "—"


def render(inputs, build):
    games = {}
    counts = {}
    for label, results, index in inputs:
        titles = {}
        for row in records(index):
            name = row["file_name"]
            if not name or Path(name).name != name or "\\" in name:
                raise ValueError("private index must contain basenames only")
            title = Path(name).stem
            digest = row["sha1"]
            titles[digest] = min(titles.get(digest, title), title)
        for row in records(results):
            digest = row["sha1"]
            md_status(row)
            title = titles[digest]  # Missing titles must fail, never silently omit a game.
            if digest not in games:
                games[digest] = {"title": title, "sets": set(), "row": row}
            game = games[digest]
            previous = game["row"]
            if previous != row:
                if previous["class"] == "skipped":
                    game["row"] = row
                elif row["class"] != "skipped":
                    raise ValueError(f"conflicting results for SHA-1 {digest}")
            game["title"] = min(game["title"], title)
            game["sets"].add(label)
        counts.setdefault(label, Counter())
    totals = Counter()
    for game in games.values():
        status = md_status(game["row"])
        totals[status] += 1
        for label in game["sets"]:
            counts[label][status] += 1
    labels = sorted(counts)
    if any("idle" in game["row"] for game in games.values()):
        statuses = sorted(totals)
        description = [
            f"Automated sweep of build `{cell(build)}`. Idle results describe boot coverage.",
            "Notes give the requested run's class and strict replay hypotheses.",
            "Rows without an idle control retain their historical status. Playability is unverified.",
        ]
    else:
        statuses = list(dict.fromkeys(STATUS.values()))
        description = [
            f"Automated sweep: build `{cell(build)}` (stale). Budget: 2,700 fields (~45 s), early NTSC.", "",
            "Runs means picture and audio were detected during the automated run; playability is unverified.",
            "Results will be regenerated after the current fixes. Notes list the registered hacks needed by strict replay.",
            "Input-sensitive flags retain the original sweep status and link to the control-run investigation.",
        ]
    lines = [
        "# Mega Drive / Genesis compatibility", "", "[Compatibility index and legend](README.md)", "",
        *description, "",
        f"{len(games):,} distinct SHA-1 hashes. One row per hash; aliases use the alphabetically first title.", "",
        "| Status | " + " | ".join(map(cell, labels)) + " | Total |",
        "| --- | " + " | ".join("---:" for _ in labels) + " | ---: |",
    ]
    for status in statuses:
        values = [counts[label][status] for label in labels]
        # Cross-set hashes count in each set, but only once in the total.
        total = totals[status]
        lines.append(f"| {status} | " + " | ".join(map(str, values)) + f" | {total} |")
    lines += [
        "| **Total** | " + " | ".join(str(sum(counts[label].values())) for label in labels)
        + f" | {len(games)} |", "", "| Title | Set | Status | Notes | SHA-1 |",
        "| --- | --- | --- | --- | --- |",
    ]
    for digest, game in sorted(games.items(), key=lambda item: (
        item[1]["title"].casefold(), item[1]["title"], item[0]
    )):
        row = game["row"]
        lines.append(f"| {cell(game['title'])} | {cell(', '.join(sorted(game['sets'])))} | "
                     f"{md_status(row)} | {notes(row, build)} | `{digest[:12]}` |")
    return "\n".join(lines) + "\n"


def failure_32x(row):
    if row["class"] == "host_timeout":
        return "timeout (host)"
    if row["class"] != "device_stop":
        return row["class"]
    codes = sorted({fault["code"] for stop in row["normal"].get("faults", [])
                    for fault in stop.get("device_errors", [])})
    # Native host-API codes; do not infer a CPU/VDP diagnosis from an empty stop.
    return "device_stop:" + (",".join(map(str, codes)) if codes else "unspecified")


def render_32x(inputs, build):
    games = {}
    indexed_names = set()
    for _label, results, index in inputs:
        titles = {}
        for entry in records(index):
            name = entry["file_name"]
            if not name or Path(name).name != name or "\\" in name:
                raise ValueError("private index must contain basenames only")
            digest = entry["sha1"]
            title = Path(name).stem
            titles[digest] = min(titles.get(digest, title), title)
            indexed_names.add((digest, name))
        for row in records(results):
            digest = row["sha1"]
            title = titles[digest]
            if row["state"] not in {"nothing", "loads", "intro"}:
                raise ValueError("unsupported 32X evidence state")
            if row["state"] == "intro" and not any(p["picture_changed"] for p in row["start_probes"]):
                raise ValueError("intro requires an input-specific picture change")
            if digest in games and games[digest][1] != row:
                raise ValueError(f"conflicting results for SHA-1 {digest}")
            games[digest] = (title, row)
    builds = Counter(row.get("build", "unknown") for _, row in games.values())
    counts = Counter(row["state"] for _, row in games.values())
    failures = Counter(failure_32x(row) for _, row in games.values())
    lines = ["# 32X compatibility", "", "[Compatibility index and legend](README.md)", "",
             f"Automated sweep: build `{cell(build)}`. Budget: up to 1,800 fields; 1,200 when neither Start probe shows a response.", "",
             f"{len(indexed_names)} indexed names from the retail No-Intro Sega - 32X set; BIOS, aftermarket, beta, prototype, demo, SDK and program archives excluded.",
             "Europe-only editions use overseas PAL; Japan-only editions use domestic NTSC; other editions use overseas NTSC.",
             "The three USA adapter BIOS were supplied privately. No initial save. No owner-verified results.", "",
             "`nothing` means no spatially varying native picture was detected. `loads` means an image signal appeared.",
             "`intro` additionally requires a native picture change after a scripted Start press that does not occur in a replay omitting that press.",
             "Start is held for six fields at inputs 300 and 900. Each control branches from a RAM-only savestate immediately before the press; the no-press branch runs 60 fields, then the state is restored and the Start branch continues.",
             "Up to three cartridge processes ran concurrently, depending on host load. Normal rates measure main-path field work, including software video delivery, native rendering and digests, but exclude branches, strict probing and capture writes. Total rates divide main-path fields by full process wall time, including those costs. Neither is an isolated benchmark.",
             "A 900-second host deadline is labelled timeout (host), never an emulation failure. Such rows preserve only completed 60-field checkpoints; their states and rates are lower-bound observations.",
             "A state_error is a software savestate failure: only the verified main-path prefix is retained, and the control branch is never used as a continuation. A missing rate (—) is unavailable, not zero.",
             "Per-attempt executable hashes appear in the notes and below. Different harness revisions share the emulator core identified above; rates are observations under their recorded host conditions.",
             "These are conservative automated evidence states, not confirmation of a correct menu, gameplay, audio or playability. No row claims ingame or higher.",
             "A row can show intro evidence and subsequently stop. Failure classes describe the normal pass; the strict probe reports its first stop with all hypotheses disabled (up to 60 fields).",
             "Incomplete A/V fields have null canonical digests and do not establish input response; execution continues. The incomplete_output class records that observation, not an execution stop.",
             "Image signal means spatial colour variation in the active native composite. Audio signal means PCM peak at least 32. Uniform scenes and later input responses may be missed.", "",
             f"{len(games)} distinct SHA-1 hashes. One row per payload hash; aliases use the alphabetically first indexed title. Full hashes identify exact editions.", "",
             "| State | Total |", "| --- | ---: |"]
    lines += [f"| {state} | {counts[state]} |" for state in ("nothing", "loads", "intro")]
    lines += [f"| **Total** | **{len(games)}** |", "", "| Title | Region | State | Normal fields/s | Total fields/s | Observations / hypotheses | SHA-1 |", "| --- | --- | --- | ---: | ---: | --- | --- |"]
    for digest, (title, row) in sorted(games.items(), key=lambda item: item[1][0].casefold()):
        region = re.search(r"\(([^)]+)\)", title).group(1)
        normal = row["normal"]
        notes = [failure_32x(row), f"{normal['fields']} observed fields", "audio signal" if row.get("audio_signal", False) else "no audio signal"]
        if normal.get("incomplete_fields"):
            notes.append(f"{len(normal['incomplete_fields'])} incomplete A/V fields")
        notes += normal.get("fired_hypotheses", [])
        if row.get("build"):
            notes.append("harness " + row["build"][:8])
        strict = row["strict"]
        if strict["status"] != "completed":
            codes = [str(d["code"]) for f in strict.get("faults", []) for d in f.get("device_errors", [])]
            notes.append("strict " + strict["status"] + (" (device codes " + ", ".join(codes) + ")" if codes else ""))
        normal_rate = row.get("normal_fields_per_host_second")
        total_rate = row.get("fields_per_host_second")
        normal_text = "—" if normal_rate is None else f"{normal_rate:.2f}"
        total_text = "—" if total_rate is None else f"{total_rate:.2f}"
        lines.append(f"| {cell(title)} | {cell(region)} | {row['state']} | {normal_text} | {total_text} | {cell('; '.join(notes))} | `{digest}` |")
    lines += ["", "## Failure classes", "", "Normal-pass observations; `ok` means only that the budget completed with image and audio signals.", "Device-stop suffixes are native host-API fault codes; unspecified stops carry no device diagnosis.", "", "| Class | Count | Example SHA-1 |", "| --- | ---: | --- |"]
    for failure, count in failures.most_common():
        example = next(d for d, (_, r) in games.items() if failure_32x(r) == failure)
        lines.append(f"| {failure} | {count} | `{example}` |")
    lines += ["", "| Harness executable SHA-256 | Attempts |", "| --- | ---: |"]
    for executable, count in sorted(builds.items()):
        lines.append(f"| `{cell(executable)}` | {count} |")
    return "\n".join(lines) + "\n"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--set", action="append", nargs=3, required=True,
                        metavar=("LABEL", "RESULTS", "PRIVATE_INDEX"))
    parser.add_argument("--system", choices=("md", "32x"), default="md")
    parser.add_argument("--build", required=True, help="sweep build identifier")
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    try:
        output = (render_32x if args.system == "32x" else render)(args.set, args.build)
    except (OSError, ValueError, KeyError, TypeError) as error:
        parser.error(str(error))
    args.output.write_text(output, encoding="utf-8")


if __name__ == "__main__":
    main()
