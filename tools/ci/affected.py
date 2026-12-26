#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
"""Which crates can a pull request break? Used by `.github/workflows/ci.yml`.

    affected.py <base commit>   compare it with HEAD and print the crates, why
                                each changed file selects them, and the
                                cargo-nextest filter

    affected.py --full          select the whole workspace

In GitHub Actions the build and test plan goes to `GITHUB_OUTPUT` and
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
                name = manifest["package"]["name"]
                # Names become Cargo arguments, nextest expressions and single-line outputs.
                if not re.fullmatch(r"[a-zA-Z0-9_][a-zA-Z0-9_-]*", name):
                    raise ValueError(f"unsupported package name in {folder}")
                self.name[folder] = name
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
                        if isinstance(value, dict) and value.get("workspace"):
                            value = workspace.get("dependencies", {}).get(key, value)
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


def member_changes(workspace, before):
    """Compare parsed manifests so a change anywhere except members forces a full check."""
    after = tomllib.loads((workspace.root / "Cargo.toml").read_text(encoding="utf-8"))
    old = set(before["workspace"].pop("members"))
    new = set(after["workspace"].pop("members"))
    if before != after:
        return None
    return {name for folder, name in workspace.name.items()
            if any(PurePosixPath(folder).match(pattern) for pattern in old ^ new)}


def local_lock(workspace, before, selected, manifests):
    """Allow selected local rows and new dependency trees private to edited manifests."""
    after = tomllib.loads((workspace.root / "Cargo.lock").read_text(encoding="utf-8"))
    old, new = before.pop("package"), after.pop("package")
    if before != after:
        return False

    def key(row):
        return row["name"], row["version"], row.get("source")

    previous = {key(row): row for row in old}
    current = {key(row): row for row in new}
    # A removal, upgrade, source change or new version of an existing dependency
    # can change resolution for the rest of the workspace.
    if previous.keys() - current.keys():
        return False
    known = {row["name"] for row in old}
    added = set()
    for identity, row in current.items():
        name = row["name"]
        if previous.get(identity) == row:
            continue
        if identity not in previous and name in known:
            return False
        if "source" not in row and name in selected:
            continue
        if "source" not in row or identity in previous or name in added:
            return False
        added.add(name)

    # Follow only new packages. Crossing an existing dependency or an
    # untouched workspace manifest must never justify a new lock entry.
    edges = defaultdict(set)
    for row in new:
        deps = {dep.split()[0] for dep in row.get("dependencies", [])} & added
        if deps and row["name"] not in added and ("source" in row or row["name"] not in manifests):
            return False
        edges[row["name"]].update(deps)
    seen, todo = set(), list(manifests)
    while todo:
        fresh = edges[todo.pop()] - seen
        seen |= fresh
        todo.extend(fresh)
    return seen == added


def select(workspace, changed, readers, base=None):
    """Return (crates or None for all, a reason per changed file)."""
    crates, reasons, full = set(), [], False
    manifests = set()

    def previous(path):
        return tomllib.loads(git("show", f"{base}:{path}"))

    for path in changed:
        owner = workspace.owner(path)
        if path == "Cargo.lock":
            continue  # Check after all other paths have selected their packages.
        if owner and PurePosixPath(path).name != "Cargo.lock":
            if path.endswith("/Cargo.toml") and path.count("/") == 2:
                manifests.add(owner)
            found = workspace.affected(owner)
            crates |= found
            reasons.append((path, f"`{owner}` and {len(found) - 1} crates that depend on it"))
        elif path == "Cargo.toml" and base:
            members = member_changes(workspace, previous(path))
            if members is None:
                full = True
                reasons.append((path, "every test: workspace configuration"))
            else:
                for member in members:
                    crates.update(workspace.affected(member))
                reasons.append((path, "changed workspace members and their dependents"))
        elif re.fullmatch(r"schemas/[^/]+[.]lock", path):
            family = PurePosixPath(path).stem
            witnesses = workspace.root / "crates/top-systems/tests/standalone_ids"
            if family == "shared":
                found = {"top-core", "top-systems"}
            elif family == "format":
                found = {"top-state", "top-core", "top-systems"}
            elif (witnesses / f"{family}.rs").is_file():
                found = {"top-systems"}
            else:
                found = {"top-core"}
            crates |= found
            reasons.append((path, "identity tests in " + ", ".join(sorted(found))))
        elif path == "locales/sources.lock" or re.fullmatch(r"locales/[^/]+/[^/]+[.]ftl", path):
            crates.add("top-i18n")
            ui = path.startswith("locales/en-US/") or path == "locales/sources.lock"
            if ui:
                crates.add("top-ui")
            reasons.append((path, "translations and UI" if ui else "translations"))
        elif path.endswith(".md"):
            owners = readers(path)
            if None in owners:
                full = True
                reasons.append((path, "every test: a reader outside the workspace"))
            elif owners:
                for reader in owners:
                    crates.update(workspace.affected(reader))
                reasons.append((path, "read by " + ", ".join(sorted(owners)) + " and their dependents"))
            else:
                reasons.append((path, "nothing: text that no source names"))
        else:
            full = True
            reasons.append((path, "every test: unrecognized input"))
    if "Cargo.lock" in changed:
        if base and local_lock(workspace, previous("Cargo.lock"), crates, manifests):
            reasons.append(("Cargo.lock", "only selected packages and their new dependencies"))
        else:
            full = True
            reasons.append(("Cargo.lock", "every test: workspace resolution"))
    # Removing a member can leave no current package to pass to Cargo.
    # Only an understood membership edit may suppress an otherwise empty build.
    if full or (not crates and "Cargo.toml" not in changed):
        return None, reasons
    return crates, reasons


PROGRAMS = {"top-core", "top-app", "compat-sweep", "top-gfx-gl", "top-probe"}
FEATURES = {
    "top-core": ["span-coverage", "m68000-fold-coverage", "psg-coverage", "opn2-coverage"],
    "top-sh7604": ["fold-coverage"],
}


def outputs(workspace, crates):
    full = crates is None
    selected = sorted(crates or ())
    features = [f"{crate}/{feature}" for crate, names in FEATURES.items()
                if full or crate in crates for feature in names]
    # top-md and top-music run assemblers in build.rs even as transitive
    # dependencies. The other users run assembled fixtures or RGBDS in tests.
    sdk = PROGRAMS | {"top-session", "top-systems", "top-machine-sega"}
    if not full:
        for builder in ("top-md", "top-music"):
            sdk.update(workspace.affected(builder))
    return {
        "scope": "full" if full else "targeted",
        "selection": "all()" if full else " or ".join(f"package(={c})" for c in selected) or "none()",
        "packages": " ".join(f"-p {c}" for c in selected),
        "features": "--features " + ",".join(features) if features else "",
        "needs_sdk": str(full or bool(crates & sdk)).lower(),
        "needs_programs": str(full or bool(crates & PROGRAMS)).lower(),
        "needs_sdl_tests": str(full or bool(crates & {"top-platform-sdl", "top-gfx-sdl"})).lower(),
        "needs_doc_tests": str(full or "top-state" in crates).lower(),
    }


def explain(crates, reasons):
    lines = ["### Selected tests", ""]
    if crates is None:
        lines.append("Every test of the workspace.")
    elif not crates:
        lines.append("No changed members remain in the workspace.")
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


def plan(base):
    if base == "--full":
        return outputs(None, None), explain(None, [])
    changed = git("diff", "--name-only", "--no-renames", base, "HEAD", "--").splitlines()
    workspace = Workspace(ROOT)
    workspace.read_sources(git("ls-files", "*.rs").splitlines())

    def readers(path):
        """Owners of non-comment references, or None for a global script."""
        found = subprocess.run(
            ("git", "grep", "-zF", "-e", path, "--", "*.rs", "*.py", "*.sh", ":!tools/tests"),
            cwd=ROOT, capture_output=True, text=True,
        )
        if found.returncode not in (0, 1):
            found.check_returncode()
        owners = set()
        for row in found.stdout.splitlines():
            source, _, line = row.partition("\0")
            if not line.lstrip().startswith(("//", "#")):
                owners.add(workspace.owner(source))
        return owners

    crates, reasons = select(workspace, changed, readers, base)
    return outputs(workspace, crates), explain(crates, reasons)


def main(args):
    if len(args) != 1:
        sys.exit(__doc__)
    values, summary = plan(args[0])
    lines = [f"{key}={value}" for key, value in values.items()]
    print(summary, *lines, sep="\n")
    if "GITHUB_OUTPUT" in os.environ:
        with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as output:
            print(*lines, sep="\n", file=output)
    if "GITHUB_STEP_SUMMARY" in os.environ:
        with open(os.environ["GITHUB_STEP_SUMMARY"], "a", encoding="utf-8") as output:
            print(summary, file=output)


if __name__ == "__main__":
    main(sys.argv[1:])
