#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
"""Which crates can a pull request break? Used by `.github/workflows/ci.yml`.

    affected.py <base commit>   compare it with HEAD and print the crates, why
                                each changed file selects them, and the
                                cargo-nextest filter

In GitHub Actions the filter also goes to `GITHUB_OUTPUT` as `selection` and
the explanation to the job summary. The rules are in docs/process/MERGE-GATE.md.
"""

from collections import defaultdict
import os
from pathlib import Path, PurePosixPath
import re
import subprocess
import sys
import tomllib

ROOT = Path(__file__).resolve().parents[2]
#: A path in a string literal: `../` from the file or the crate, or from the root.
PATH = re.compile(r'"([^"\s]*(?:\.\./|crates/|apps/|tools/)[^"\s]*)"')


def git(*args):
    return subprocess.run(("git", *args), cwd=ROOT, check=True, capture_output=True, text=True).stdout


class Workspace:
    def __init__(self, root):
        workspace = tomllib.loads((root / "Cargo.toml").read_text(encoding="utf-8"))["workspace"]
        folders = [
            folder.relative_to(root).as_posix()
            for member in workspace["members"]
            for folder in root.glob(member)
            if (folder / "Cargo.toml").is_file()
        ]
        self.root = root
        excluded = workspace.get("exclude", [])
        self.name, manifests = {}, {}
        for folder in folders:
            if folder not in excluded:
                manifest = tomllib.loads((root / folder / "Cargo.toml").read_text(encoding="utf-8"))
                self.name[folder] = manifest["package"]["name"]
                manifests[self.name[folder]] = manifest
        self.users = defaultdict(set)  #: crate -> crates that build with it
        self.testers = defaultdict(set)  #: crate -> crates that only test with it or read its files
        for name, manifest in manifests.items():
            for table in (manifest, *manifest.get("target", {}).values()):
                for kind, users in (
                    ("dependencies", self.users),
                    ("build-dependencies", self.users),
                    ("dev-dependencies", self.testers),
                ):
                    for key, value in table.get(kind, {}).items():
                        crate = value.get("package", key) if isinstance(value, dict) else key
                        if crate in manifests:
                            users[crate].add(name)

    def owner(self, path):
        return self.name.get("/".join(PurePosixPath(path).parts[:2]))

    def read_sources(self, paths):
        """Find the crates whose sources name a file of another crate."""
        for path in paths:
            reader = self.owner(path)
            if not reader:
                continue
            text = (self.root / path).read_text(encoding="utf-8")
            folder = "/".join(PurePosixPath(path).parts[:2])
            for literal in PATH.findall(text):
                for base in (os.path.dirname(path), folder, "."):
                    crate = self.owner(os.path.normpath(os.path.join(base, literal.lstrip("/"))))
                    if crate and crate != reader:
                        self.testers[crate].add(reader)

    def affected(self, crate):
        """The crate, everything built with it, and everything that tests with one of those."""
        built, todo = {crate}, [crate]
        while todo:
            new = self.users[todo.pop()] - built
            built |= new
            todo += new
        return built.union(*(self.testers[one] for one in built))


def full_reason(path):
    """Why this file, inside a crate or not, asks for every test. None if it does not."""
    parts = PurePosixPath(path)
    if parts.name in ("Cargo.toml", "Cargo.lock"):
        return "a manifest"
    if parts.name == "build.rs":
        return "a build script"
    return None


def select(workspace, changed, named):
    """Return (crates or None for all, a reason per changed file)."""
    crates, reasons, full = set(), [], False
    for path in changed:
        why, owner = full_reason(path), workspace.owner(path)
        if not why and owner:
            found = workspace.affected(owner)
            crates |= found
            reasons.append((path, f"`{owner}` and {len(found) - 1} crates that depend on it"))
        elif not why and path.endswith(".md") and not named(path):
            reasons.append((path, "nothing: text that no source names"))
        else:
            full = True
            reasons.append((path, f"every test: {why or 'outside the crates'}"))
    return (None if full or not crates else crates), reasons


def explain(crates, reasons):
    lines = ["### Selected tests", ""]
    if crates is None:
        lines.append("Every test of the workspace.")
    else:
        lines.append(f"The tests of {len(crates)} crates: " + ", ".join(f"`{c}`" for c in sorted(crates)))
    # One line per reason and folder keeps a large change readable.
    grouped = defaultdict(list)
    for path, why in reasons:
        grouped[why].append(path)
    lines += ["", "| Changed files | Selects |", "| --- | --- |"]
    for why, paths in grouped.items():
        more = f" and {len(paths) - 3} more" if len(paths) > 3 else ""
        lines.append(f"| {', '.join(f'`{path}`' for path in paths[:3])}{more} | {why} |")
    return "\n".join(lines)


def main(args):
    if len(args) != 1:
        sys.exit(__doc__)
    changed = git("diff", "--name-only", "--no-renames", args[0], "HEAD", "--").splitlines()
    workspace = Workspace(ROOT)
    workspace.read_sources(git("ls-files", "*.rs").splitlines())

    def named(path):
        """A source or a script names the file outside a comment, as in needs-code.sh."""
        found = subprocess.run(
            ("git", "grep", "-hF", "-e", path, "--", "*.rs", "*.py", "*.sh", ":!tools/tests"),
            cwd=ROOT, capture_output=True, text=True,
        )
        return any(not line.lstrip().startswith(("//", "#")) for line in found.stdout.splitlines())

    crates, reasons = select(workspace, changed, named)
    chosen = "all()" if crates is None else " or ".join(f"package(={c})" for c in sorted(crates))
    text = explain(crates, reasons)
    print(text, chosen, sep="\n\n")
    if "GITHUB_OUTPUT" in os.environ:
        with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as output:
            print(f"selection={chosen}", file=output)
        with open(os.environ["GITHUB_STEP_SUMMARY"], "a", encoding="utf-8") as summary:
            print(text, file=summary)


if __name__ == "__main__":
    main(sys.argv[1:])
