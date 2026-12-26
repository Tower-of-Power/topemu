#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
"""Let Cargo reuse a target directory from another checkout. For `.github/workflows/ci.yml`.

    save          record every tracked file, with its content hash, beside the build
    restore       give an old time to what is the same as in the record
    check <log>   check selected packages (-p NAME, repeated, or --workspace)
                  for missed rebuilds and all new build scripts for folders
                  that WATCHED does not name

Cargo compares times, and a checkout writes every file and folder now. After
`restore`, only what differs from the recorded build looks new. Any doubt about
the record, such as another compiler, leaves everything new.
"""

import argparse
import os
from pathlib import Path
import re
import subprocess
import sys

#: Folders that a build script watches. Cargo looks at the time of the folder too,
#: and a checkout always renews it. Listed in docs/process/MERGE-GATE.md.
WATCHED = {
    "top-app": ["apps/top-app/src/family"],
    "top-families": ["crates/top-families/src/family", "crates/top-families/src/listed"],
    "top-i18n": ["locales"],
    "top-music": ["firmware/md-sound", "firmware/ngcd-sound", "firmware/sms-sound"],
    "top-rcheevos": ["crates/top-rcheevos/vendor/rcheevos"],
    "top-runtime": ["crates/top-runtime/src/family"],
    "top-state": ["schemas"],
}
RECORD = Path("target/ci-tree")
#: Raise it when the record changes its meaning.
FORMAT = "1"
OLD = 946684800  # 2000-01-01


def run(*command):
    return subprocess.run(command, check=True, capture_output=True, text=True).stdout


def tools():
    return " | ".join([FORMAT, *run("rustc", "-vV").split("\n"), run("cargo", "-V").strip()])


def tree():
    """Path -> mode and content hash, for every tracked file."""
    rows = (row.split("\t", 1) for row in run("git", "ls-files", "-s", "-z").split("\0") if row)
    return {path: entry for entry, path in rows}


def recorded(version):
    """The tree of the recorded build. Empty when there is any doubt about it."""
    try:
        head, *rows = RECORD.read_text(encoding="utf-8").split("\0")
        if head != version:
            print(f"The recorded build is not usable: it is from\n  {head[:200]}\nand this is\n  {version}")
            return {}
        return {path: entry for entry, path in (row.split("\t", 1) for row in rows)}
    except (OSError, ValueError) as error:
        print(f"The recorded build is not usable: {error}")
        return {}


def inside(files, folder):
    return {path: entry for path, entry in files.items() if path.startswith(f"{folder}/")}


def changed_folders(before, now):
    """Crate -> its watched folders whose list of names and hashes is not the recorded one."""
    found = {}
    for crate, folders in WATCHED.items():
        for folder in folders:
            files = inside(now, folder)
            if not files or files != inside(before, folder):
                found.setdefault(crate, []).append(folder)
    return found


def save():
    rows = [f"{entry}\t{path}" for path, entry in sorted(tree().items())]
    RECORD.write_text("\0".join([tools(), *rows]), encoding="utf-8")


def restore():
    before, now = recorded(tools()), tree()
    same = [path for path, entry in now.items() if before.get(path) == entry]
    for path in same:
        os.utime(path, (OLD, OLD), follow_symlinks=False)
    changed = changed_folders(before, now)
    for crate, folders in WATCHED.items():
        for folder in set(folders) - set(changed.get(crate, [])):
            for parent, _, _ in os.walk(folder):
                os.utime(parent, (OLD, OLD))
    print(f"Files that differ from the recorded build: {len(now) - len(same)}. Watched folders: {changed or 'none'}")


def compiled(log):
    plain = re.sub(r"\x1b\[[0-9;]*m", "", log)
    return set(re.findall(r"^\s*(?:Compiling|Checking) (\S+) v", plain, re.M))


def unlisted(build):
    """Folders of the repository that a build script told Cargo to watch and WATCHED does not name."""
    found = set()
    checked = RECORD.stat().st_mtime if RECORD.exists() else 0
    for output in build.glob("*/output"):
        # An older one was checked by the run that recorded the build, and may be of an earlier build script.
        if output.stat().st_mtime <= checked:
            continue
        crate = output.parent.name.rpartition("-")[0]
        home = next((home for home in (Path("crates", crate), Path("apps", crate), Path("tools", crate)) if home.is_dir()), None)
        if not home:
            continue
        for path in re.findall(r"^cargo::?rerun-if-changed=(.+)$", output.read_text(encoding="utf-8"), re.M):
            # The path is relative to the crate, or absolute.
            path = os.path.relpath(os.path.realpath(home / path))
            listed = any(path == folder or path.startswith(f"{folder}/") for folder in WATCHED.get(crate, []))
            if os.path.isdir(path) and not path.startswith("..") and not listed:
                found.add((crate, path))
    return sorted(found)


def check(log, packages=None):
    """Return the faults, and the number of crates that compiled."""
    crates = compiled(log)
    faults = [
        f"{crate} watches {', '.join(folders)}, which changed, and it did not compile again"
        for crate, folders in changed_folders(recorded(tools()), tree()).items()
        if (packages is None or crate in packages) and crate not in crates
    ]
    faults += [
        f"the build script of {crate} watches {folder}: add it to WATCHED in tools/ci/target_times.py"
        for crate, folder in unlisted(Path("target/debug/build"))
    ]
    return faults, len(crates)


def main(args):
    if args == ["save"]:
        save()
    elif args == ["restore"]:
        restore()
    elif args[:1] == ["check"]:
        parser = argparse.ArgumentParser()
        parser.add_argument("log", type=Path)
        scope = parser.add_mutually_exclusive_group()
        scope.add_argument("--workspace", action="store_true")
        scope.add_argument("-p", dest="packages", action="append")
        options = parser.parse_args(args[1:])
        faults, count = check(options.log.read_text(encoding="utf-8"), options.packages)
        print(f"{count} crates compiled.")
        for fault in faults:
            print(f"::error::{fault}")
        sys.exit(bool(faults))
    else:
        sys.exit(__doc__)


if __name__ == "__main__":
    main(sys.argv[1:])
