#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
"""Architecture and hack-registry lint for TopEmu.

Checks workspace dependencies, state invariants and the hack registry.
See docs/process/HACKS.md. Standard library only.

Register families, chips, libraries, operating-system layers and machines at the
end of their Cargo.toml under [package.metadata.top-arch], with layer = "family",
"chip", "library", "os" or "machine". The optional deps list names allowed
workspace edges beyond the foundation.
Libraries and chips may list only foundation crates and libraries.
Families may list only foundation crates, libraries, chips or top-audio.
A family whose console physically contains another family's hardware names that
family crate in contains = [...]: other family crates only, without cycles.
Entries become allowed workspace edges like deps.
Os crates may list only foundation crates and libraries. An os crate that uses
another os crate names it in contains = [...], by the same rules: other os crates
only, without cycles. Only families and os crates have this key.
A family can narrow its default foundation edges with foundation = [...].
Machines may also list top-core, family crates and os crates.

The rows that name one crate, family or file are data, in tools/arch_lint.d/,
not in this script. Two pull requests of different families then never edit
the same file. Where a new row goes:
  * A family, chip, library, os or machine crate: its own Cargo.toml, as above.
  * Any other crate: tools/arch_lint.d/<crate>.toml, table [crates.<crate>],
    with deps = [...], foundation = true for the four foundation crates,
    test_only_deps = [...] and test_only_external_deps = [...] for edges
    allowed as dev-dependencies only.
  * A row about one family's code, in whatever crate that code is:
    tools/arch_lint.d/<family>.toml, slug as in schemas/<family>.lock. Code
    that no family owns: tools/arch_lint.d/<crate>.toml. The tables are
    reserved_chips = [...]          -> RESERVED_CHIPS
    [dyn_allowlist]                 -> DYN_ALLOWLIST      Trait = "reason"
    [dyn_sites."<path>"]            -> DYN_SITES          Trait = "reason"
    [inspect_observers]             -> INSPECT_OBSERVERS  Observer = ["<path>"]
    [std_sites]                     -> STD_SITES          "<path>" = "reason"
    [island_local_cells."<path>"]   -> ISLAND_LOCAL_CELLS cell, reason
    [derived_power_on]              -> DERIVED_POWER_ON   "<path>" = ["Type"]
    [single_view_sinks."<path>"]    -> SINGLE_VIEW_SINKS  Type = "reason"
    [render_jobs]                   -> RENDER_JOBS        "<path>" = "reason"
    [host_float]                    -> HOST_FLOAT         "<path>" = ["<crate>"]
Create the file if it does not exist: the lint reads every *.toml there and
refuses unknown keys and a row that two files declare. Rules stay here.

Crate rules (the effective core layer and workspace edges are derived per run):
  * A library is shared, pure code below the chips: data formats, parsers,
    decoders, arithmetic. It depends only on the foundation crates and on
    other libraries. It owns no clock or time domain, implements no bus,
    takes no observer or tap, and names no chip, family or machine. It may
    define plain state types that a chip embeds in its own saved state. The
    lint checks the dependencies and the core-layer rules; review checks
    the rest.
  * Chip crates depend only on the foundation crates and libraries, and
    never on each other. That includes a chip that contains another chip (a
    sound chip hosting a CPU core, a processor built on another processor's
    core): the library layer does not cover it, on purpose. The family
    composes the two, or the shared part moves into a library.
    Dev-dependencies and build-dependencies count exactly
    like normal dependencies (ADR-0004 section 11: a chip crate cannot
    carry a JSON dependency even as a dev-dependency).
  * An os crate is a re-implemented operating environment. It depends only on
    the foundation crates, on libraries and on the os crates that its own
    declaration lists. It never names a chip, a family or a machine: what it
    needs from the hardware is a set of traits that it defines and the machine
    implements (ADR-0062 section 1). A chip, a library and a family never name
    an os crate; a machine may.
  * Everything up to and including top-core, libraries included, plus os crates,
    machines and the top-systems facade, is in CORE_LAYER: it must be
    `#![no_std]` + `#![forbid(unsafe_code)]` and may not depend on any
    std-only (external, non-workspace) crate. Verified-no_std external
    crates may be added to ALLOWED_EXTERNAL_DEPS explicitly. A chip crate's
    library root may consist entirely of module docs until implementation.
  * The facade may depend on the foundation, top-core and declared
    machines. Crates at or below top-core cannot name the facade or machines.
    Crates above the machine layer name the facade, never top-core itself.
  * The pure frontend crates use no_std, deny float arithmetic, and may
    not resolve a std feature or an unapproved non-workspace dependency.
    The check covers what links into them: it stops at a proc-macro and
    skips a build-only edge, because both run on the build host. Features
    are Cargo's union over the whole workspace, on purpose: a member that
    turns std on in a package the pure layer links fails the lint, even
    though `cargo build -p` on the pure crate would leave it off.
    Only explicitly allowed crates can opt out of the workspace unsafe lint.
  * top-enhance cannot name a mutable system: it must not depend on
    top-core (directly or transitively).
  * top-libretro, top-cli and top-mcp do not depend on top-runtime
    (directly or transitively).
  * top-state-derive is a proc-macro crate outside CORE_LAYER; only it
    may depend on syn / quote / proc-macro2 (ADR-0003 sections 12, 17).
  * top-vectors is a std crate outside CORE_LAYER that may depend on the
    chip crates (ADR-0004 section 11). tools/tablegen is a host tool in
    the workspace that depends on no top-* crate (ADR-0004 section 5.2).
    The SH-2 stage-reference crate and the SH-2 fold (top-sh7604) must
    not depend on each other (ADR-0004 sections 6.3, 17).

Manifest feature rules (ADR-0003 section 17, ADR-0004 section 12):
  * The `bench-nostamp` feature may be enabled only by a benchmark
    manifest (a manifest under a benches/ or benchmarks/ directory).
  * The hooks-removed configuration may be enabled by no shipped
    manifest (crates/ or tools/).

Core-layer source rules (ADR-0003 section 17, ADR-0004 sections 8-10, 17).
These are conservative textual checks over comment/string-stripped
source, not an AST analysis; each names the ADR rule it approximates:
  * No `dyn` outside DYN_ALLOWLIST; no `f32`/`f64`; no `*mut u8` and no
    `as_mut_ptr` (a MemBlock never lends out its storage).
  * Island state is owned. Reject interior mutability, atomics, mutable
    statics, thread-local storage and unsafe escape hatches (ADR-0012).
  * No hook call (`.probe(..)` or a `ProbeEvent` construction) outside an
    `OBSERVED` / `ENABLED` / `STEPPED` guard. A function whose signature
    names `ProbeEvent` converts or forwards one and is exempt.
  * In chip crates: no wildcard arm in an action `match`, and no
    assignment to `upc` outside the engine.
  * `Inspect` instantiated outside test crates only with `Mux` or a
    family's single observer (INSPECT_OBSERVERS).
  * Only the files in RENDER_JOBS ask a run policy for its executor or name
    `Workers` or `WithWorkers` (ADR-0068 section 3.1). A family's row arrives with its
    first render job and the proof of its shipped copies.
  * Only launch code names `render_pool` (ADR-0068 section 7.1). Sessions and
    machines take the executor as a parameter. Tests and examples may name it.

Views (ADR-0063 section 2):
  * A shipped `FrameSink` either defines `view_span` or is listed in
    SINGLE_VIEW_SINKS with the reason why one view is enough. The default
    method keeps the first view, so a sink that forwards to another one and
    forgets `view_span` drops an eye. A sink that forwards also has a test
    that calls `top_bus::av::assert_forwards_views`.

State and selector rules (ADR-0007 sections 9 and 12.2):
  * Resolve scalar types through workspace declarations and reject a
    derived Default on the structs of the bound state graph, plus struct
    updates in power_on.
  * Exhaustive selector dispatches and classified Act arms. Reject
    comparison traits, selector comparisons, aliases and raw dispatch.
    Generated selector definitions are indexed, and their bodies and
    test-only items are outside the selector checks.
  * Only the crate root names a directory that one processor's lock section
    leaves out (section 12.1), or an item re-exported from it, and it
    re-exports by name. A file that globs the crate root and reaches the
    directory's types by inference alone is not seen.

Lock files (ADR-0003 sections 6.1-6.3, 17): once a chip crate or
tools/tablegen exists, schemas/*.lock, actions.lock and continuations.lock
must be present at the repository root. Whether a rebuild leaves them
unchanged needs the generator and is not checked here.

Shipped dependencies (frontend plan section 2.6, ADR-0014 sections 2-3).
The graph is what Cargo resolves from the committed lock file, for each
target of tools/check-targets.txt, with default and with all features,
over normal and build dependencies:
  * No banned package anywhere in it, whatever brings it in.
  * Every package's licence expression is satisfied from the code
    allowlist. A package with no expression fails.
  * Every third-party package is in NOTICE's inventory, with the locked
    version and the licence expression.
  * `top-ui` and the crates that depend on it declare rust-version 1.95.
  * Host-only `top-content` and `top-run` use the archive MSRV of 1.93.
    No other workspace crate declares more than 1.85.
  * The fonts under crates/top-ui are exactly those of fonts/manifest.toml,
    each with a licence from the font allowlist and a matching SHA-256.
  * `PaintCallback` is not named in `top-ui` or `top-devtools`.

File names:
  * Every tracked path can be checked out on Windows: no device name (`aux`,
    `con`, ...) with any extension, no refused character, and no two paths
    that differ only in case.

Hack-registry rule:
  * Every `id` in docs/hacks/REGISTRY.toml has exactly one
    docs/hacks/HACK-NNNN-*.md file, and every such file (except
    TEMPLATE.md) is registered. An empty registry passes.
  * Every entry has a boolean `default` and a `status` of active,
    enhancement, replaced-by-model or removed. An `enhancement` (an
    intentional user option, docs/process/HACKS.md) has `default = false`.

Unknowns-ledger rule (docs/unknowns/README.md, tools/unknowns_index.py):
  * Every docs/unknowns/U-NNNN-*.md file has a valid metadata header and a
    unique number inside a range of docs/unknowns/RANGES.md whose systems
    include its own. The generated INDEX.md is not checked.

Rules whose target code does not exist yet pass vacuously: a rule scans
only the crates and files that are present. tools/tests/ holds fixture
tests (failing and passing trees) for every rule.

Usage: python3 tools/arch_lint.py [--root <repo-root>]
Exit code 0 = pass, 1 = violations found.
"""

from __future__ import annotations

import argparse
import functools
import hashlib
from dataclasses import dataclass, field
from array import array
from bisect import bisect_left
import json
import re
import subprocess
import sys
import tomllib
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import unknowns_index  # noqa: E402  (sibling tool, not a package)

# --------------------------------------------------------------------------
# Rules for foundation, frontend, host tools and other special cases.
# --------------------------------------------------------------------------

FOUNDATION = {"top-time", "top-state", "top-bus", "top-cheats"}

# Core layer: no_std, no unsafe, no std-only dependencies.
SHARED_HARDWARE = {"top-audio"}
ASSEMBLY_CRATES = {"top-systems"}
BASE_CORE_LAYER = FOUNDATION | SHARED_HARDWARE | ASSEMBLY_CRATES | {"top-core", "top-sound-rig"}

# Frontend plan §1.4. The resolved package/licence gate of §2.6 is F7.
PURE_FRONTEND = {"top-host-api", "top-probe", "top-session", "top-test-pattern", "top-workbench"}
# The locked runtime closure of the core's image hashing dependencies.
PURE_FRONTEND_EXTERNAL_ALLOWLIST = {
    "elf", "gimli",  # F13 (frontend Q45): byte-slice readers, default features off.
    "sha1", "sha2", "digest", "crypto-common", "block-buffer", "generic-array",
    "typenum", "cfg-if", "cpufeatures", "libc",
}
# ADR-0071 H8: top-session packs the rewind history with lz4_flex's block
# functions and asks for no default feature, but the host's 7z reader turns
# `std` and `frame` (which brings twox-hash) on for the whole build.
HISTORY_CODEC = {("top-session", "lz4_flex", "0.14.2"), ("top-session", "twox-hash", "2.1.5")}
UNSAFE_ALLOWLIST = {
    "top-libretro", "top-libretro-host", "top-rcheevos", "top-gfx-sdl", "top-gfx-gl", "top-platform-sdl",
    # Two audited macOS-only FFI sites (thread_priority.rs, macos_activity.rs).
    "top-runtime",
    # Host-only x86-64 and ARM64 W^X executable memory and block-entry trampoline (ADR-0095 §5).
    "top-jit",
    # macOS-only Metal calls, all in device.rs (ADR-0096 §2.1).
    "top-gfx-metal",
}
DEVICE_CRATES = {"top-gfx-sdl", "top-gfx-gl", "top-gfx-metal", "top-shader", "top-platform-sdl", "top-app", "top-rcheevos", "top-achievements"}
SDL_PACKAGES = {"sdl3", "sdl3-sys"}
# These declare package.links so that the graph has one version of them. They
# link no native library.
LINKS_FOR_ONE_VERSION = {"rayon-core", "wasm-bindgen-shared"}
# Bindings without Cargo's package.links declaration.
SYSTEM_BINDINGS = SDL_PACKAGES | {
    "ash", "gl", "glow", "metal", "objc2-metal", "windows", "windows-sys",
}

# The SH-2 fold (ADR-0004 section 6) and its independent stage reference
# (section 6.3) must not depend on each other.
FOLD_CRATE = "top-sh7604"

# The proc-macro derive crate of ADR-0003 section 12: outside CORE_LAYER,
# and the only crate that may use the proc-macro support crates.
DERIVE_CRATE = "top-state-derive"
DERIVE_ALLOWED_EXTERNAL = {"syn", "quote", "proc-macro2"}

# External (crates.io) dependencies verified as no_std and therefore allowed
# in CORE_LAYER crates. RustCrypto sha1 and sha2 0.10 declare #![no_std].
# Default std features are disabled for SHA-1 profile lookup and SHA-256
# cartridge/firmware identity at construction.
ALLOWED_EXTERNAL_DEPS = {"sha1", "sha2"}

# (crate, forbidden workspace dependency) pairs, checked transitively.
FORBIDDEN_TRANSITIVE: list[tuple[str, str, str]] = [
    ("top-core", "top-probe", "the core is independent of subscription policy"),
    ("top-enhance", "top-core", "top-enhance cannot name a mutable system"),
    ("top-libretro", "top-runtime", "front-ends use the session layer"),
    ("top-cli", "top-runtime", "front-ends use the session layer"),
    ("top-core", "top-i18n", "interface translation is host-only (ADR-0023)"),
    ("top-core", "top-activity", "host activity reads the host's clock"),
    ("top-session", "top-activity", "host activity reads the host's clock"),
    ("top-runtime", "top-i18n", "interface translation is host-only (ADR-0023)"),
    ("top-mcp", "top-runtime", "front-ends use the session layer"),
    ("top-sh2-reference", FOLD_CRATE,
     "the stage reference is independent of the fold (ADR-0004 section 6.3)"),
    (FOLD_CRATE, "top-sh2-reference",
     "the fold must not depend on its stage reference (ADR-0004 section 6.3)"),
]


def load_toml(path: Path) -> dict:
    with path.open("rb") as fh:
        return tomllib.load(fh)


DATA_DIR = Path(__file__).resolve().parent / "arch_lint.d"


@dataclass(frozen=True)
class DataTables:
    """Rows of tools/arch_lint.d/*.toml, merged."""

    # Planned chips without a manifest. Keep their existing registrations until
    # the crates exist and can carry these declarations themselves.
    reserved_chips: set[str] = field(default_factory=set)
    # Allowed workspace (top-*) dependencies for table-registered crates.
    # architecture_rules adds the edges supplied by layer declarations.
    allowed_workspace_deps: dict[str, set[str]] = field(default_factory=dict)
    # Edges a crate may have as a dev-dependency only. A backend's conformance
    # test draws the painter's page through the real painter (frontend plan F8a
    # and F8b, ADR-0006 section 3.4). The same edge as a normal or a build
    # dependency still fails: a backend that ships never links the UI.
    test_only_workspace_deps: dict[str, set[str]] = field(default_factory=dict)
    # External (crates.io) dependencies a non-chip CORE_LAYER crate may carry
    # as a dev-dependency only (chip crates always count dev-dependencies per
    # ADR-0004 section 11). The same dependency in a normal or build section
    # still fails.
    test_only_external_deps: dict[str, set[str]] = field(default_factory=dict)
    # `dyn` trait objects allowed in CORE_LAYER crates, with the reason each
    # is on the list (ADR-0004 section 8). Everything else is banned there.
    # Entries marked #1919 run on a hot path and are to be removed.
    dyn_allowlist: dict[str, str] = field(default_factory=dict)
    # Trait objects allowed in one file only: callbacks, and trait names too
    # common to allow everywhere.
    dyn_sites: dict[str, dict[str, str]] = field(default_factory=dict)
    # `Inspect` observers shipped beside `Mux`, one per family debugger, and
    # the files that may name them (ADR-0004 section 8, ADR-0013).
    inspect_observers: dict[str, set[str]] = field(default_factory=dict)
    # Files of a `no_std` crate that may import std, by exact path.
    std_sites: dict[str, str] = field(default_factory=dict)
    # Cells an island may own (ADR-0012): never machine state, never shared.
    # `Cell` and `RefCell` are Send but not Sync, so the Send assertion on each
    # island still holds and rustc refuses a second island's reference.
    island_local_cells: dict[str, tuple[str, str]] = field(default_factory=dict)
    # Shipped files that may ask for the executor of render jobs, or name the
    # policy that carries it (ADR-0068 section 3.1).
    render_jobs: dict[str, str] = field(default_factory=dict)
    # Bound state structs that still derive Default (ADR-0007 section 9,
    # #1919). Only shrink this list: state each power-on value and delete the
    # entry.
    derived_power_on: dict[str, set[str]] = field(default_factory=dict)
    # Shipped `FrameSink` types that keep one view only (ADR-0063 section 2).
    single_view_sinks: dict[str, dict[str, str]] = field(default_factory=dict)
    # The core-layer file that may name f32 and f64, and the crates that may
    # depend on its crate (ADR-0068 section 2.2).
    host_float: dict[str, set[str]] = field(default_factory=dict)


def load_data_tables(directory: Path, errors: list[str]) -> DataTables:
    """Merge the per-family and per-crate rows; report bad or repeated ones."""
    tables = DataTables()
    owner: dict[tuple[str, str], str] = {}

    def is_names(value) -> bool:
        return isinstance(value, list) and all(isinstance(item, str) for item in value)

    def is_text(value) -> bool:
        return isinstance(value, str) and bool(value)

    def is_reasons(value) -> bool:
        return isinstance(value, dict) and bool(value) and all(map(is_text, value.values()))

    def is_cell(value) -> bool:
        return is_reasons(value) and value.keys() == {"cell", "reason"}

    def is_crate(value) -> bool:
        return (isinstance(value, dict)
                and value.keys() <= {"foundation", "deps", "test_only_deps", "test_only_external_deps"}
                and isinstance(value.get("foundation", False), bool)
                and all(is_names(names) for key, names in value.items() if key != "foundation"))

    def add_crate(name: str, row: dict) -> None:
        tables.allowed_workspace_deps[name] = (
            set(row.get("deps", [])) | (FOUNDATION if row.get("foundation") else set()))
        for key, table in (("test_only_deps", tables.test_only_workspace_deps),
                           ("test_only_external_deps", tables.test_only_external_deps)):
            if key in row:
                table[name] = set(row[key])

    # Table name: (row check, expected form, how a valid row is stored).
    kinds = {
        "crates": (is_crate, "a table of foundation, deps, test_only_deps and test_only_external_deps",
                   add_crate),
        "dyn_allowlist": (is_text, "a reason", tables.dyn_allowlist.__setitem__),
        "dyn_sites": (is_reasons, "a table of trait = reason", tables.dyn_sites.__setitem__),
        "inspect_observers": (is_names, "a list of paths",
                              lambda name, row: tables.inspect_observers.update({name: set(row)})),
        "std_sites": (is_text, "a reason", tables.std_sites.__setitem__),
        "island_local_cells": (is_cell, "a table of cell and reason",
                               lambda name, row: tables.island_local_cells.update(
                                   {name: (row["cell"], row["reason"])})),
        "derived_power_on": (is_names, "a list of type names",
                             lambda name, row: tables.derived_power_on.update({name: set(row)})),
        "single_view_sinks": (is_reasons, "a table of type = reason",
                              tables.single_view_sinks.__setitem__),
        "render_jobs": (is_text, "a reason", tables.render_jobs.__setitem__),
        "host_float": (is_names, "a list of crate names",
                       lambda name, row: tables.host_float.update({name: set(row)})),
    }
    paths = sorted(directory.glob("*.toml"))
    if not paths:
        errors.append(f"{directory}: no lint data files")
    for path in paths:
        label = f"tools/arch_lint.d/{path.name}"
        try:
            data = load_toml(path)
        except (tomllib.TOMLDecodeError, UnicodeDecodeError) as error:
            errors.append(f"{label}: {error}")
            continue

        def claim(table: str, name: str) -> bool:
            first = owner.setdefault((table, name), label)
            if first != label:
                errors.append(f"{label}: {table} row '{name}' is already in {first}")
            return first == label

        for table, rows in data.items():
            if table == "reserved_chips":
                if not is_names(rows):
                    errors.append(f"{label}: reserved_chips must be a list of crate names")
                    continue
                tables.reserved_chips.update(name for name in rows if claim(table, name))
                continue
            if table not in kinds:
                errors.append(f"{label}: unknown table '{table}'")
                continue
            check, form, store = kinds[table]
            if not isinstance(rows, dict):
                errors.append(f"{label}: {table} must be a table")
                continue
            for name, row in rows.items():
                if not check(row):
                    errors.append(f"{label}: {table} row '{name}' must be {form}")
                elif claim(table, name):
                    store(name, row)
    return tables


# Checked-in generator lock files at the repository root (ADR-0003
# sections 6.1, 6.2, 6.3). Required once code exists that generates them.
LOCK_FILES = ("actions.lock", "continuations.lock")

# Directories whose manifests count as "the benchmark's" for the
# bench-nostamp rule (ADR-0003 sections 11, 17).
BENCH_MANIFEST_DIRS = {"benches", "benchmarks"}

FLOAT_RE = re.compile(r"\b(?:f32|f64)\b")
DYN_RE = re.compile(r"\bdyn\s+([A-Za-z_][\w]*(?:::[\w]+)*)")
MEM_PTR_RE = re.compile(r"\*mut\s+u8\b|\bas_mut_ptr\b")
# A hook call is a `.probe(..)` method call or the construction of a
# `ProbeEvent` variant. Declaring, importing or naming the type (or
# using it in a match pattern) is not a call.
HOOK_CALL_RE = re.compile(r"\.probe\s*\(|\btap\.(?:fetch|native|state)\s*\(|\bProbeEvent::\w+")
# Bus::ACCESS_PROBES defaults to Self::OBSERVED (top-bus) and is the guard
# the chip engines use at their probe sites (ADR-0004 section 9). STEPPED is
# false under Play too, and a composition also stops on it at a boundary.
HOOK_GUARD_PATH = r"(?:[A-Za-z_]\w*\s*::\s*)+(?:OBSERVED|ENABLED|ACCESS_PROBES|STEPPED)"
POSITIVE_GUARD_RE = re.compile(rf"(?:::\s*)?{HOOK_GUARD_PATH}")
NEGATED_GUARD_RE = re.compile(rf"!\s*{HOOK_GUARD_PATH}")
UPC_ASSIGN_RE = re.compile(r"(?:\bupc|\.upc)\s*(?:<<|>>|[+\-*/%])?=(?!=)")
INSPECT_RE = re.compile(r"\bInspect\s*<\s*([A-Za-z_][\w:]*)")
ACTION_SCRUTINEE_RE = re.compile(r"\b(?:act|action|Act|Action)\b")

HACK_ID_RE = re.compile(r"^HACK-\d{4}$")
HACK_FILE_RE = re.compile(r"^(HACK-\d{4})-.+\.md$")
#: `enhancement` is an intentional user option, not debt: docs/process/HACKS.md,
#: "Optional enhancements".
HACK_STATUSES = ("active", "enhancement", "replaced-by-model", "removed")


# Rows of tools/arch_lint.d. run_checks reports what is wrong with the files.
DATA_ERRORS: list[str] = []
_DATA = load_data_tables(DATA_DIR, DATA_ERRORS)
RESERVED_CHIPS = _DATA.reserved_chips
ALLOWED_WORKSPACE_DEPS = _DATA.allowed_workspace_deps
TEST_ONLY_WORKSPACE_DEPS = _DATA.test_only_workspace_deps
TEST_ONLY_EXTERNAL_DEPS = _DATA.test_only_external_deps
DYN_ALLOWLIST = _DATA.dyn_allowlist
DYN_SITES = _DATA.dyn_sites
INSPECT_OBSERVERS = _DATA.inspect_observers
STD_SITES = _DATA.std_sites
ISLAND_LOCAL_CELLS = _DATA.island_local_cells
DERIVED_POWER_ON = _DATA.derived_power_on
SINGLE_VIEW_SINKS = _DATA.single_view_sinks
RENDER_JOBS = _DATA.render_jobs
RENDER_JOBS_RE = re.compile(r"\b(?:With)?Workers\b|\bworkers\s*\(")
# Who may name the pool of the process: its module, the crate root that
# declares it, and launch code. Everybody else takes a `&'static dyn Workers`.
RENDER_POOL_FILES = {"crates/top-runtime/src/lib.rs", "crates/top-runtime/src/render_pool.rs"}
RENDER_POOL_LAUNCH = ("crates/top-runtime/src/launch/", "crates/top-runtime/src/family/arcade.rs",
                      "apps/top-app/src/launch/", "apps/top-app/src/launch.rs")
HOST_FLOAT = _DATA.host_float


def without_dev_dependencies(manifest: dict) -> dict:
    """The manifest as a build that ships sees it: no dev-dependencies."""
    shipped = {key: value for key, value in manifest.items() if key != "dev-dependencies"}
    shipped["target"] = {
        cfg: {key: value for key, value in tables.items() if key != "dev-dependencies"}
        for cfg, tables in (manifest.get("target") or {}).items() if isinstance(tables, dict)
    }
    return shipped


def dependency_names(manifest: dict, workspace_deps: dict) -> tuple[set[str], set[str]]:
    """Return (workspace crate names, external crate names) for a manifest.

    Normal, dev and build dependencies (including target-specific ones)
    all count: ADR-0004 section 11 relies on dev-dependencies counting,
    so a chip crate cannot hide a dependency in a dev-dependency.
    """
    workspace: set[str] = set()
    external: set[str] = set()
    sections: list[dict] = []
    for key in ("dependencies", "dev-dependencies", "build-dependencies"):
        if isinstance(manifest.get(key), dict):
            sections.append(manifest[key])
    for target in (manifest.get("target") or {}).values():
        if isinstance(target, dict):
            for key in ("dependencies", "dev-dependencies", "build-dependencies"):
                if isinstance(target.get(key), dict):
                    sections.append(target[key])
    for section in sections:
        for name, spec in section.items():
            package = name
            is_workspace = False
            if isinstance(spec, dict):
                package = spec.get("package", name)
                is_workspace = bool(spec.get("workspace"))
            if is_workspace:
                package = name
                resolved = workspace_deps.get(name)
                if isinstance(resolved, dict):
                    package = resolved.get("package", name)
            if package.startswith("top-"):
                workspace.add(package)
            else:
                external.add(package)
    return workspace, external


def enabled_features(manifest: dict) -> set[str]:
    """Feature names a manifest enables on its dependencies or itself."""
    enabled: set[str] = set()
    sections: list[dict] = []
    for key in ("dependencies", "dev-dependencies", "build-dependencies"):
        if isinstance(manifest.get(key), dict):
            sections.append(manifest[key])
    for target in (manifest.get("target") or {}).values():
        if isinstance(target, dict):
            for key in ("dependencies", "dev-dependencies", "build-dependencies"):
                if isinstance(target.get(key), dict):
                    sections.append(target[key])
    for section in sections:
        for spec in section.values():
            if isinstance(spec, dict) and isinstance(spec.get("features"), list):
                enabled.update(str(f) for f in spec["features"])
    features = manifest.get("features")
    if isinstance(features, dict):
        for key, value in features.items():
            if isinstance(value, list):
                # A feature enables the names in its value; naming the
                # feature itself only defines it.
                enabled.update(str(f) for f in value if str(f) != key)
            elif isinstance(value, str):
                enabled.add(value)
    return enabled


def find_crates(root: Path) -> list[Path]:
    crates_dir = root / "crates"
    if not crates_dir.is_dir():
        return []
    manifests = sorted(crates_dir.rglob("Cargo.toml"))
    # Skip manifests nested inside another crate's non-src directories only
    # if needed; the planned layout is crates/<name>/ and crates/chips/<name>/.
    return manifests


def find_app_manifests(root: Path) -> list[Path]:
    return sorted((root / "apps").rglob("Cargo.toml"))


def find_tool_manifests(root: Path) -> list[Path]:
    tools_dir = root / "tools"
    if not tools_dir.is_dir():
        return []
    return sorted(tools_dir.rglob("Cargo.toml"))


def all_manifests(root: Path) -> list[Path]:
    manifests = find_crates(root) + find_tool_manifests(root) + find_app_manifests(root)
    if (root / "Cargo.toml").is_file():
        manifests.append(root / "Cargo.toml")
    return sorted(set(manifests))


def crate_dirs(root: Path) -> dict[str, Path]:
    """Map package name (or directory name) to crate directory."""
    result: dict[str, Path] = {}
    for manifest_path in find_crates(root) + find_tool_manifests(root) + find_app_manifests(root):
        name = manifest_path.parent.name
        try:
            manifest = load_toml(manifest_path)
            name = (manifest.get("package") or {}).get("name") or name
        except Exception:  # noqa: BLE001 - a broken manifest is reported elsewhere
            pass
        result.setdefault(str(name), manifest_path.parent)
    return result


# Comments and literals, in the order Rust's lexer would meet them. A quote
# followed by anything but a closed character literal is a lifetime.
NONCODE_RE = re.compile(
    r"""(?P<comment>//[^\n]*|/\*.*?(?:\*/|\Z))"""
    r"""|(?:(?<!\w)[bc])?r(?P<hashes>#*)".*?(?:"(?P=hashes)|\Z)"""
    r"""|(?:(?<!\w)[bc])?"(?:\\.|[^"\\])*(?:"|\Z)"""
    r"""|(?:(?<!\w)b)?'(?:\\(?:u\{[^}']*\}|x[0-9A-Fa-f]{2}|.)|[^\\'\n])'""",
    re.S,
)
NOT_NEWLINE_RE = re.compile(r"[^\n]")


def blank(text: str) -> str:
    """Spaces of the same length, keeping line breaks."""
    return NOT_NEWLINE_RE.sub(" ", text)


@functools.lru_cache(maxsize=8)
def strip_noncode(text: str, *, keep_literal_tokens: bool = False) -> str:
    """Blank comments and literal contents, optionally masking literals as `0`.

    Every offset and line number of `text` is preserved.
    """
    def replace(match: re.Match) -> str:
        blanked = blank(match[0])
        if keep_literal_tokens and match["comment"] is None:
            return "0" + blanked[1:]
        return blanked

    return NONCODE_RE.sub(replace, text)


def rs_files(crate_dir: Path) -> list[Path]:
    src = crate_dir / "src"
    if not src.is_dir():
        return []
    return sorted(src.rglob("*.rs"))


@dataclass(frozen=True)
class ArchitectureRules:
    chip_crates: set[str]
    core_layer: set[str]
    allowed_workspace_deps: dict[str, set[str]]


def check_containment_cycles(contains: dict[str, set[str]], errors: list[str]) -> None:
    """Report cycles in the containment graph, naming the crates of each."""
    done: set[str] = set()

    def visit(name: str, trail: list[str]) -> None:
        if name in trail:
            cycle = trail[trail.index(name):] + [name]
            errors.append(f"top-arch contains cycle: {' -> '.join(cycle)}")
            return
        if name in done:
            return
        for dep in sorted(contains[name]):
            visit(dep, trail + [name])
        done.add(name)

    for name in sorted(contains):
        visit(name, [])


def architecture_rules(root: Path, errors: list[str]) -> ArchitectureRules:
    """Resolve declarations from the same package manifests the lint checks."""
    packages = {}
    for path in all_manifests(root):
        package = load_toml(path).get("package") or {}
        if name := package.get("name"):
            packages[name] = (path.relative_to(root), package)

    declarations = {}
    contains: dict[str, set[str]] = {}
    for name, (path, package) in packages.items():
        metadata = package.get("metadata") or {}
        if "top-arch" not in metadata:
            continue
        label = f"{path}: crate '{name}' [package.metadata.top-arch]"
        if name in ALLOWED_WORKSPACE_DEPS or name in RESERVED_CHIPS:
            errors.append(f"{label} is registered in both Cargo.toml and tools/arch_lint.d")
            continue
        declaration = metadata["top-arch"]
        if not isinstance(declaration, dict):
            errors.append(f"{label} must be a table")
            continue
        layer = declaration.get("layer")
        if layer not in ("chip", "family", "library", "machine", "os"):
            errors.append(f"{label} has unknown layer {layer!r}; "
                          "expected 'chip', 'family', 'library', 'machine' or 'os'")
            continue
        keys = {"layer", "deps"} | {"family": {"foundation", "contains"}, "os": {"contains"}}.get(layer, set())
        for key in sorted(declaration.keys() - keys):
            errors.append(f"{label} has unknown key '{key}' for layer '{layer}'")
        deps = declaration.get("deps", [])
        if not isinstance(deps, list) or not all(isinstance(dep, str) for dep in deps):
            errors.append(f"{label} deps must be a list of workspace crate names")
            deps = []
        foundation = declaration.get("foundation", sorted(FOUNDATION))
        if not isinstance(foundation, list) or not all(isinstance(dep, str) for dep in foundation):
            errors.append(f"{label} foundation must be a list of foundation crate names")
            foundation = []
        for dep in sorted(set(foundation) - FOUNDATION):
            errors.append(f"{label} foundation edge '{dep}' must name a foundation crate")
        declarations[name] = (layer, set(deps), set(foundation) & FOUNDATION)
        if "contains" in keys:
            contained = declaration.get("contains", [])
            if not isinstance(contained, list) or not all(isinstance(dep, str) for dep in contained):
                errors.append(f"{label} contains must be a list of {layer} crate names")
                contained = []
            contains[name] = set(contained)

    chips = RESERVED_CHIPS | {name for name, (layer, _, _) in declarations.items() if layer == "chip"}
    libraries = {name for name, (layer, _, _) in declarations.items() if layer == "library"}
    families = {name for name, (layer, _, _) in declarations.items() if layer == "family"}
    machines = {name for name, (layer, _, _) in declarations.items() if layer == "machine"}
    os_crates = {name for name, (layer, _, _) in declarations.items() if layer == "os"}
    library_deps = FOUNDATION | libraries
    family_deps = library_deps | chips | SHARED_HARDWARE
    machine_deps = family_deps | families | os_crates | {"top-core"}
    layer_deps = {
        "library": (library_deps, "foundation crates or libraries"),
        "chip": (library_deps, "foundation crates or libraries"),
        "family": (family_deps, "foundation crates, libraries, chips or top-audio"),
        "machine": (machine_deps, "top-core, foundation crates, libraries, chips, families, os crates or top-audio"),
        "os": (library_deps, "foundation crates or libraries"),
    }
    allowed = dict(ALLOWED_WORKSPACE_DEPS)
    allowed["top-core"] = allowed["top-core"] | libraries | chips | families
    allowed["top-systems"] = allowed["top-systems"] | machines
    allowed["top-vectors"] = allowed["top-vectors"] | libraries | chips
    allowed.update({name: set(FOUNDATION) for name in RESERVED_CHIPS})
    for name, (layer, deps, foundation) in declarations.items():
        path = packages[name][0]
        permitted, rule = layer_deps[layer]
        for dep in sorted(deps):
            if dep not in packages:
                errors.append(f"{path}: crate '{name}' top-arch deps edge '{dep}' is not a workspace crate")
            elif dep not in permitted:
                hint = ""
                if layer == "family" and dep in families - {name}:
                    hint = ("; a console that physically contains another family's hardware "
                            "declares it under `contains`")
                elif layer == "os" and dep in os_crates - {name}:
                    hint = "; an os crate that uses another os crate declares it under `contains`"
                errors.append(f"{path}: {layer} crate '{name}' top-arch deps edge '{dep}' "
                              f"is forbidden; {layer} declarations may name only {rule}{hint}")
        allowed[name] = foundation | (deps & permitted & packages.keys())
    for name, contained in contains.items():
        path = packages[name][0]
        layer = declarations[name][0]
        peers = os_crates if layer == "os" else families
        for dep in sorted(contained):
            if dep not in packages:
                errors.append(f"{path}: crate '{name}' top-arch contains edge '{dep}' is not a workspace crate")
            elif dep == name:
                errors.append(f"{path}: {layer} crate '{name}' top-arch contains itself")
            elif dep not in peers:
                errors.append(f"{path}: {layer} crate '{name}' top-arch contains edge '{dep}' "
                              f"is forbidden; contains may name only other {layer} crates")
        contains[name] = contained & peers - {name}
        allowed[name] |= contains[name]
    check_containment_cycles(contains, errors)
    return ArchitectureRules(chips, BASE_CORE_LAYER | libraries | chips | families | os_crates | machines, allowed)


def check_crates(root: Path, errors: list[str], rules: ArchitectureRules | None = None) -> dict[str, set[str]]:
    rules = rules if rules is not None else architecture_rules(root, errors)
    workspace_manifest = load_toml(root / "Cargo.toml") if (root / "Cargo.toml").is_file() else {}
    workspace_deps = (workspace_manifest.get("workspace") or {}).get("dependencies") or {}

    graph: dict[str, set[str]] = {}
    for manifest_path in find_crates(root) + find_tool_manifests(root) + find_app_manifests(root):
        manifest = load_toml(manifest_path)
        package = (manifest.get("package") or {}).get("name")
        if not package:
            errors.append(f"{manifest_path}: missing [package] name")
            continue
        rel = manifest_path.relative_to(root)
        if package not in rules.allowed_workspace_deps:
            errors.append(
                f"{rel}: crate '{package}' is not registered in "
                "tools/arch_lint.d; register a family, chip, library, os or machine crate "
                "with [package.metadata.top-arch] in its Cargo.toml"
            )
            continue
        workspace, external = dependency_names(manifest, workspace_deps)
        graph[package] = workspace

        allowed = rules.allowed_workspace_deps[package]
        test_only = TEST_ONLY_WORKSPACE_DEPS.get(package, set())
        if test_only:
            shipped_edges = dependency_names(without_dev_dependencies(manifest), workspace_deps)[0]
            allowed = allowed | (test_only - shipped_edges)
        # The libretro host identifies 32X system-directory firmware with the desktop catalog.
        firmware_catalog = {"top-content"} if package == "top-libretro" else set()
        for dep in sorted(workspace - allowed - firmware_catalog):
            errors.append(
                f"{rel}: '{package}' may not depend on '{dep}' "
                f"(allowed: {sorted(allowed) or 'none'})"
            )
        if package in rules.chip_crates:
            for dep in sorted(workspace & rules.chip_crates):
                errors.append(
                    f"{rel}: chip crate '{package}' may not depend on chip "
                    f"crate '{dep}' (chips depend only on foundation crates and libraries)"
                )
        if package in rules.core_layer:
            allowed_external = set(ALLOWED_EXTERNAL_DEPS)
            test_only_ext = TEST_ONLY_EXTERNAL_DEPS.get(package, set())
            if test_only_ext and package not in rules.chip_crates:
                shipped_ext = dependency_names(without_dev_dependencies(manifest), workspace_deps)[1]
                allowed_external = allowed_external | (test_only_ext - shipped_ext)
            for dep in sorted(external - allowed_external):
                errors.append(
                    f"{rel}: core-layer crate '{package}' may not depend on "
                    f"external crate '{dep}' (std-only or unverified; add a "
                    "verified no_std crate to ALLOWED_EXTERNAL_DEPS first)"
                )
            lib_rs = manifest_path.parent / "src" / "lib.rs"
            if not lib_rs.is_file():
                errors.append(f"{rel}: core-layer crate '{package}' has no src/lib.rs")
            else:
                text = lib_rs.read_text(encoding="utf-8")
                spec_only = (
                    package in rules.chip_crates
                    and text.startswith("//!")
                    and all(not line.strip() or line.startswith("//!") for line in text.splitlines())
                )
                if not spec_only:
                    if "#![no_std]" not in text:
                        errors.append(f"{lib_rs.relative_to(root)}: '{package}' must declare #![no_std]")
                    if "#![forbid(unsafe_code)]" not in text:
                        errors.append(
                            f"{lib_rs.relative_to(root)}: '{package}' must declare "
                            "#![forbid(unsafe_code)]"
                        )
        # Only the derive crate may use the proc-macro support crates
        # (ADR-0003 sections 12, 16, 17); they run at build time only.
        for dep in sorted(external & DERIVE_ALLOWED_EXTERNAL):
            if package != DERIVE_CRATE:
                errors.append(
                    f"{rel}: '{package}' may not depend on '{dep}'; only "
                    f"'{DERIVE_CRATE}' may (ADR-0003 section 12)"
                )
        if package == DERIVE_CRATE:
            lib = manifest.get("lib") or {}
            if lib.get("proc-macro") is not True:
                errors.append(
                    f"{rel}: '{DERIVE_CRATE}' must set [lib] proc-macro = true "
                    "(ADR-0003 section 12)"
                )

    # Transitive forbidden edges.
    def closure(start: str) -> set[str]:
        seen: set[str] = set()
        stack = list(graph.get(start, set()))
        while stack:
            node = stack.pop()
            if node in seen:
                continue
            seen.add(node)
            stack.extend(graph.get(node, set()))
        return seen

    below_session = rules.core_layer | PURE_FRONTEND | {"top-media"}
    for crate in sorted(below_session & graph.keys()):
        for dep in sorted(closure(crate)):
            if dep in {"top-libretro-abi", "top-runtime"} or dep.startswith("top-gfx"):
                errors.append(f"'{crate}' must not depend on '{dep}' below the frontend boundary")

    for crate, forbidden, why in FORBIDDEN_TRANSITIVE:
        if crate in graph and forbidden in closure(crate):
            errors.append(f"'{crate}' must not depend on '{forbidden}' (transitively): {why}")
    return graph


# Directories whose files a build script collects.
FAMILY_DIRECTORIES = (
    "crates/top-families/src/family",
    "crates/top-families/src/listed",
    "crates/top-runtime/src/family",
    "apps/top-app/src/family",
)


def check_families(root: Path, errors: list[str], graph: dict[str, set[str]], rules: ArchitectureRules) -> None:
    """ADR-0064: `top-families` is data about systems, and the core never reads it."""
    crate = "top-families"
    if crate not in graph:
        return
    for dep in sorted(graph[crate]):
        errors.append(f"'{crate}' must not depend on '{dep}': it depends on no workspace crate (ADR-0064)")
    for name in sorted(rules.core_layer & graph.keys() - {crate, "top-cart"}):
        if crate in graph[name]:
            errors.append(f"'{name}' must not depend on '{crate}': of the core layer only 'top-cart' may (ADR-0064)")
    # `cargo fmt` does not follow the `mod` lines a build script writes.
    files = [path for directory in FAMILY_DIRECTORIES for path in sorted((root / directory).glob("*.rs"))]
    if not files:
        return
    try:
        result = subprocess.run(["rustfmt", "--check", "--edition", "2024", *map(str, files)],
                                cwd=root, capture_output=True, text=True, check=False)
    except FileNotFoundError:
        errors.append(f"{crate}: rustfmt is not installed, so the collected family files are not checked")
        return
    if result.returncode:
        errors.append(f"{crate}: collected family files are not formatted; run rustfmt --edition 2024 "
                      f"on each file:\n{(result.stdout + result.stderr).strip()}")


def check_frontend_sources(root: Path, errors: list[str]) -> None:
    """Check the pure-layer crate attributes and workspace unsafe lint."""
    workspace_lints = load_toml(root / "Cargo.toml").get("workspace", {}).get("lints", {})
    workspace_unsafe = workspace_lints.get("rust", {}).get("unsafe_code")
    if workspace_unsafe != "forbid":
        errors.append("Cargo.toml: workspace must forbid unsafe_code")

    for package, directory in sorted(crate_dirs(root).items()):
        path = directory / "Cargo.toml"
        manifest = load_toml(path)
        # Standalone tools (e.g. join-bench) have their own Cargo workspace.
        if "workspace" in manifest:
            continue
        if manifest.get("lints", {}).get("workspace") is not True:
            if package not in UNSAFE_ALLOWLIST:
                errors.append(f"{path.relative_to(root)}: '{package}' must inherit workspace lints")
            else:
                lib = directory / "src/lib.rs"
                if not lib.is_file() or "#![deny(unsafe_code)]" not in _stripped_lines(lib):
                    errors.append(f"'{package}' must declare #![deny(unsafe_code)] at its crate root")

        if package not in PURE_FRONTEND:
            continue
        lib = directory / "src/lib.rs"
        lines = _stripped_lines(lib) if lib.is_file() else []
        if "#![no_std]" not in lines:
            errors.append(f"'{package}' must declare #![no_std]")
        if "#![deny(clippy::float_arithmetic)]" not in lines:
            errors.append(f"'{package}' must deny clippy::float_arithmetic")
        for source in rs_files(directory):
            if source.relative_to(root).as_posix() in STD_SITES:
                continue
            code = strip_noncode(source.read_text(encoding="utf-8"))
            if re.search(r"\bextern\s+crate\s+(?:r#)?std\b", code):
                errors.append(f"{source.relative_to(root)}: '{package}' may not import std")


BANNED_PACKAGES = {"wgpu", "egui-wgpu", "egui_glow", "eframe", "egui-winit", "winit",
                   "epaint_default_fonts"}
CODE_LICENSES = {"MIT", "Apache-2.0", "Zlib", "BSD-2-Clause", "BSD-3-Clause",
                 "MPL-2.0", "Unicode-3.0", "ISC", "BSL-1.0", "bzip2-1.0.6", "MIT-0"}
# Cargo's declaration omits these terms on source linked by the build script.
NATIVE_CODE_LICENSES = {
    "glslang-sys": "LicenseRef-NVIDIA-glslang-preprocessor AND "
                   "(GPL-3.0-or-later WITH Bison-exception-2.2)",
}
CODE_LICENSE_EXCEPTIONS = {
    # Q83: NVIDIA preprocessor terms and the generated parser's Bison exception.
    ("glslang-sys", "0.8.1+275822a", "MIT OR Apache-2.0",
     "LicenseRef-NVIDIA-glslang-preprocessor AND "
     "(GPL-3.0-or-later WITH Bison-exception-2.2)"),
}
FONT_LICENSES = {"OFL-1.1", "MIT", "Apache-2.0", "Zlib", "BSD-2-Clause", "BSD-3-Clause",
                 "CC0-1.0"}


def license_allowed(expression: str, allowed: set[str], *, or_later: bool = False) -> bool:
    """Parse the Cargo SPDX subset, including its legacy slash spelling of OR."""
    tokens = iter(re.findall(r"[\w.+-]+|[^\s]", expression or ""))
    token = next(tokens, None)

    def advance():
        nonlocal token
        old, token = token, next(tokens, None)
        return old

    def atom():
        if token == "(":
            advance()
            result = disjunction()
            if advance() != ")":
                raise ValueError
            return result
        if not token or token in {"AND", "OR", "WITH"} or not re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9.+-]*", token):
            raise ValueError
        identifier = advance()
        permitted = (identifier.removesuffix("+") if or_later else identifier) in allowed
        if token == "WITH":
            # The allowlists contain no SPDX exceptions.
            advance()
            if not token or token in {"AND", "OR", "WITH"} or not re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9.+-]*", token):
                raise ValueError
            advance()
            return False
        return permitted

    def conjunction():
        result = atom()
        while token == "AND":
            advance()
            result = atom() and result
        return result

    def disjunction():
        result = conjunction()
        while token in {"OR", "/"}:
            advance()
            result = conjunction() or result
        return result

    try:
        return disjunction() and token is None
    except ValueError:
        return False


def code_license_allowed(name: str, version: str, expression: str) -> bool:
    # Mozilla trust anchors bundled by ureq/rustls are a dataset. The
    # CDLA permits redistribution with its terms, reproduced in NOTICE.
    if name == "webpki-roots" and expression == "CDLA-Permissive-2.0":
        return True
    native = NATIVE_CODE_LICENSES.get(name)
    if native is not None:
        return (name, version, expression, native) in CODE_LICENSE_EXCEPTIONS
    return license_allowed(expression, CODE_LICENSES, or_later=True)


def check_shipped_graph(root: Path, target: str, features: list[str],
                        shipped: set[tuple[str, str, str]] | None = None) -> list[str]:
    """Check one resolution. `shipped` collects its third-party packages."""
    result = subprocess.run(["cargo", "metadata", "--locked", "--format-version", "1",
                             "--filter-platform", target, *features],
                            cwd=root, capture_output=True, text=True)
    if result.returncode:
        return [result.stderr.strip()]
    meta = json.loads(result.stdout)
    packages = {p["id"]: p for p in meta["packages"]}
    nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
    members = set(meta["workspace_members"])

    def closure(roots):
        pending, seen = list(roots), set()
        while pending:
            key = pending.pop()
            if key not in seen:
                seen.add(key)
                pending.extend(d["pkg"] for d in nodes[key]["deps"]
                               if any(k["kind"] in (None, "build") for k in d["dep_kinds"]))
        return seen

    errors = []
    for key in sorted(closure(members)):
        pkg = packages[key]
        name = pkg["name"]
        if name in BANNED_PACKAGES:
            errors.append(f"banned resolved package: {name}")
        if not pkg["license"]:
            errors.append(f"{name}: missing code licence")
        elif not code_license_allowed(name, pkg["version"], pkg["license"]):
            native = NATIVE_CODE_LICENSES.get(name)
            suffix = f" with unaudited native terms ({pkg['version']})" if native else ""
            errors.append(f"{name}: disallowed code licence {pkg['license']}{suffix}")
        if shipped is not None and key not in members:
            licence = pkg["license"] or ""
            if licence.endswith("+") and licence[:-1] in CODE_LICENSES:
                # The inventory records the base licence we select for this grant.
                licence = licence[:-1]
            shipped.add((name, pkg["version"], licence))
    ui = {key for key in members if packages[key]["name"] == "top-ui"}
    if ui and "unicode-properties" not in {packages[k]["name"] for k in closure(ui)}:
        errors.append("top-ui: pinned graph must include unicode-properties")
    for key in members:
        version = packages[key]["rust_version"]
        if ui & closure([key]):
            if version != "1.95":
                errors.append(f"{packages[key]['name']}: UI closure requires rust-version 1.95")
        elif packages[key]["name"] in {"top-content", "top-run"}:
            if version != "1.93":
                errors.append(f"{packages[key]['name']}: archive loading requires rust-version 1.93")
        elif version and [int(part) for part in version.split(".")] > [1, 85, 0]:
            errors.append(f"{packages[key]['name']}: outside UI closure rust-version exceeds 1.85")
    return errors


def check_notice(root: Path, shipped: set[tuple[str, str, str]], errors: list[str]) -> None:
    """NOTICE names every shipped third-party package at its locked version."""
    notice = root / "NOTICE"
    text = notice.read_text(encoding="utf-8") if notice.is_file() else ""
    listed = set(re.findall(r"^(\S+) (\S+)  \|  (.+)$", text, re.MULTILINE))
    for name, version, licence in sorted(shipped - listed):
        errors.append(f"NOTICE: inventory lacks '{name} {version}  |  {licence}'")


def check_shipped_dependencies(root: Path, errors: list[str]) -> None:
    shipped: set[tuple[str, str, str]] = set()
    for target in (root / "tools/check-targets.txt").read_text().splitlines():
        # Default is the shipping profile. Exercise the optional feature union
        # as well so opt-in builds cannot introduce a prohibited transitive edge.
        for flags in ([], ["--all-features"]):
            errors.extend(f"{target} {flags or 'default'}: {e}"
                          for e in check_shipped_graph(root, target, flags, shipped))
    check_notice(root, shipped, errors)
    check_fonts(root, errors)
    check_paint_callbacks(root, errors)


def check_fonts(root: Path, errors: list[str]) -> None:
    ui_dir = root / "crates/top-ui"
    fonts = ui_dir / "fonts"
    entries = load_toml(fonts / "manifest.toml")["font"]
    listed = {fonts / entry["file"] for entry in entries}
    actual = {p for p in ui_dir.rglob("*")
              if p.suffix.lower() in {".ttf", ".otf", ".ttc", ".woff", ".woff2"}}
    if listed != actual:
        errors.append("embedded font inventory differs from manifest")
    for entry in entries:
        name = entry["file"]
        if not license_allowed(entry["license"], FONT_LICENSES):
            errors.append(f"{name}: disallowed font licence {entry['license']}")
        path = fonts / name
        if path in actual and hashlib.sha256(path.read_bytes()).hexdigest() != entry["sha256"]:
            errors.append(f"{name}: font SHA-256 mismatch")


def check_paint_callbacks(root: Path, errors: list[str]) -> None:
    for crate in ("top-ui", "top-devtools"):
        for path in (root / "crates" / crate / "src").rglob("*.rs"):
            if re.search(r"\bPaintCallback\b", strip_noncode(path.read_text())):
                errors.append(f"{path.relative_to(root)}: paint callbacks are forbidden")


def check_frontend_resolve(root: Path, errors: list[str]) -> None:
    """Check Cargo identities and feature unification across platform edges."""
    try:
        result = subprocess.run(
            ["cargo", "metadata", "--locked", "--all-features", "--format-version", "1"],
            cwd=root, check=True, capture_output=True, text=True,
        )
        metadata = json.loads(result.stdout)
    except (OSError, subprocess.CalledProcessError, ValueError) as error:
        detail = getattr(error, "stderr", None) or str(error)
        errors.append(f"cargo metadata failed: {detail.strip()}")
        return

    packages = {pkg["id"]: pkg for pkg in metadata["packages"]}
    nodes = {node["id"]: node for node in metadata["resolve"]["nodes"]}
    members = set(metadata["workspace_members"])

    zip_windows_bindings = {
        dep["pkg"]
        for key, package in packages.items() if package["name"] == "zip"
        for dep in nodes[key]["deps"] if packages[dep["pkg"]]["name"] == "windows-sys"
    }
    tempfile_windows_bindings = {
        dep["pkg"]
        for key, package in packages.items() if package["name"] == "tempfile"
        for dep in nodes[key]["deps"] if packages[dep["pkg"]]["name"] == "windows-sys"
    }
    ring_windows_bindings = {
        dep["pkg"]
        for key, package in packages.items() if package["name"] == "ring"
        for dep in nodes[key]["deps"] if packages[dep["pkg"]]["name"] == "windows-sys"
    }

    def shipped(dep) -> bool:
        # A dev-dependency edge never links into the shipped crate that
        # declares it (or into a crate that depends on that crate), so the
        # resolve walks below follow only normal/build edges. Feature
        # unification over the whole workspace still applies.
        return any(kind["kind"] != "dev" for kind in dep["dep_kinds"])

    for member in sorted(members):
        name = packages[member]["name"]
        # Workspace members check their own dependencies. External wrappers
        # have no local manifest policy, so attribute their bindings to the
        # workspace crate that brought them in.
        seen = set()
        direct = {dep["pkg"] for dep in nodes[member]["deps"]}
        todo = [dep["pkg"] for dep in nodes[member]["deps"] if shipped(dep)]
        while todo:
            dep_id = todo.pop()
            if dep_id in seen:
                continue
            seen.add(dep_id)
            target = packages[dep_id]
            binding = target["name"]
            if binding in SDL_PACKAGES:
                if name not in {"top-gfx-sdl", "top-platform-sdl"}:
                    errors.append(f"'{name}' may not link SDL through '{binding}' (ADR-0014 §2)")
            elif (target["links"] and binding not in LINKS_FOR_ONE_VERSION) or binding in SYSTEM_BINDINGS:
                # zip's filesystem extractor uses Windows bindings. Zstandard's
                # Rust backend supplies the symbols without building native code.
                archive_binding = name in {"top-content", "top-run", "top-mmi-synth"} and (
                    dep_id in zip_windows_bindings and dep_id not in direct
                    or (binding == "zstd-sys" and dep_id not in direct
                        and "rust-backend" in nodes[dep_id]["features"])
                )
                # The runtime's Mega Net HTTPS transport uses the same
                # rustls backend as the desktop app. Permit its crypto
                # implementation transitively.
                meganet_tls_binding = name == "top-runtime" and dep_id not in direct and (
                    binding in {"aws-lc-rs", "aws-lc-sys", "ring"}
                    or dep_id in ring_windows_bindings
                )
                # top-music's atomic save uses tempfile in the destination
                # directory, as zip's extractor does for archives; its
                # Windows bindings are target-gated host filesystem calls.
                tempfile_binding = name in {"top-music", "top-music-cli"} and (
                    dep_id in tempfile_windows_bindings and dep_id not in direct
                )
                if not (archive_binding or meganet_tls_binding or tempfile_binding
                        or name in DEVICE_CRATES or name.startswith("top-gfx-")):
                    errors.append(f"'{name}' may not depend on system binding '{binding}'")
            if dep_id not in members:
                todo.extend(dep["pkg"] for dep in nodes[dep_id]["deps"] if shipped(dep))

        if name not in PURE_FRONTEND:
            continue
        seen.clear()
        todo = [member]
        while todo:
            dep_id = todo.pop()
            if dep_id in seen:
                continue
            seen.add(dep_id)
            dep_name = packages[dep_id]["name"]
            features = set(nodes[dep_id]["features"])
            # Frontend Q31: at this pin libc/std only suppresses Unix link
            # directives. ZIP's BSD-platform nix dependency enables extra_traits
            # (Eq, Hash and PartialEq implementations with no std requirement).
            libc_no_std = (dep_name == "libc" and packages[dep_id]["version"] == "0.2.191"
                           and features <= {"default", "std", "extra_traits"})
            history_codec = (name, dep_name, packages[dep_id]["version"]) in HISTORY_CODEC
            if "std" in features and not (libc_no_std or history_codec):
                errors.append(f"'{name}' resolves '{dep_name}' with the std feature")
            if (dep_id not in members and dep_name not in PURE_FRONTEND_EXTERNAL_ALLOWLIST
                    and not history_codec):
                errors.append(f"'{name}' may not resolve external dependency '{dep_name}'")
            # A proc-macro and a build script run on the build host. What
            # they depend on does not link into the pure crate.
            if any("proc-macro" in target["kind"] for target in packages[dep_id]["targets"]):
                continue
            todo.extend(dep["pkg"] for dep in nodes[dep_id]["deps"]
                        if shipped(dep)
                        and {kind["kind"] for kind in dep["dep_kinds"]} != {"build"})


def check_features(root: Path, errors: list[str]) -> None:
    """bench-nostamp only in a benchmark manifest; hooks-removed nowhere."""
    for manifest_path in all_manifests(root):
        try:
            manifest = load_toml(manifest_path)
        except Exception as exc:  # noqa: BLE001 - report and continue
            errors.append(f"{manifest_path.relative_to(root)}: cannot parse TOML: {exc}")
            continue
        enabled = enabled_features(manifest)
        rel = manifest_path.relative_to(root)
        is_bench = any(part in BENCH_MANIFEST_DIRS for part in manifest_path.parts)
        if "bench-nostamp" in enabled and not is_bench:
            errors.append(
                f"{rel}: feature 'bench-nostamp' may be enabled only by a "
                "benchmark manifest (ADR-0003 sections 11, 17)"
            )
        if "hooks-removed" in enabled:
            errors.append(
                f"{rel}: the hooks-removed configuration may be enabled by "
                "no shipped manifest (ADR-0004 section 12)"
            )


def check_locks(root: Path, errors: list[str], *, rules: ArchitectureRules | None = None) -> None:
    """Lock files must exist once generator-produced tables exist.

    Presence only: whether a rebuild leaves a lock unchanged needs
    tools/tablegen to run, which a static lint cannot do (ADR-0003
    sections 6.1-6.3, 17).
    """
    rules = rules if rules is not None else architecture_rules(root, errors)
    dirs = crate_dirs(root)
    has_chip = any(name in rules.chip_crates for name in dirs)
    has_tablegen = any(name in ("tablegen", "top-tablegen") for name in dirs)
    if not (has_chip or has_tablegen):
        return
    if (root / "schema.lock").exists():
        errors.append("schema.lock: move legacy rows to schemas/")
    if not any(
        path.is_file() and not path.is_symlink() and not path.name.startswith(".")
        for path in (root / "schemas").glob("*.lock")
    ):
        errors.append("schemas/*.lock: missing File schema partitions (ADR-0003 §6.1)")
    for name in LOCK_FILES:
        if not (root / name).is_file():
            errors.append(
                f"{name}: missing checked-in lock file (ADR-0003 sections "
                "6.1-6.3, 17); create it with the first generated tables"
            )


def _stripped_lines(path: Path) -> list[str]:
    text = path.read_text(encoding="utf-8")
    return strip_noncode(text).splitlines()


def check_core_source_rules(root: Path, errors: list[str], *, rules: ArchitectureRules | None = None) -> None:
    """Float, dyn allowlist and MemBlock-pointer rules for the core layer."""
    rules = rules if rules is not None else architecture_rules(root, errors)
    for package, crate_dir in sorted(crate_dirs(root).items()):
        if package not in rules.core_layer:
            continue
        for path in production_rs_files(crate_dir):
            rel = path.relative_to(root)
            lines = production_code(path).splitlines()
            sites = DYN_SITES.get(rel.as_posix(), {})
            named = set()
            for lineno, line in enumerate(lines, start=1):
                if FLOAT_RE.search(line) and rel.as_posix() not in HOST_FLOAT:
                    errors.append(
                        f"{rel}:{lineno}: no f32/f64 in core-layer crate "
                        f"'{package}' (ADR-0004 sections 10, 17)"
                    )
                for match in DYN_RE.finditer(line):
                    trait = match.group(1).split("::")[-1]
                    named.add(trait)
                    if trait not in DYN_ALLOWLIST and trait not in sites:
                        errors.append(
                            f"{rel}:{lineno}: 'dyn {trait}' is not on the "
                            "core-layer allowlist in tools/arch_lint.d "
                            "DYN_ALLOWLIST (ADR-0004 section 8)"
                        )
                if MEM_PTR_RE.search(line):
                    errors.append(
                        f"{rel}:{lineno}: no '*mut u8' / 'as_mut_ptr' in "
                        f"core-layer crate '{package}'; a MemBlock never "
                        "lends out its storage (ADR-0003 sections 2.5, 17)"
                    )
            for trait in sorted(sites.keys() - named):
                errors.append(f"{rel}: DYN_SITES entry '{trait}' is unused; remove it")


# Everything a HOST_FLOAT file may reach through `.` or `::`. The operators
# and `as` are the arithmetic; library functions (mul_add, sqrt, min, floor,
# the algebraic_* family, ...) may differ between hosts or round twice.
HOST_FLOAT_NAMES = {"from_bits", "to_bits", "is_nan", "partial_cmp"}
# The conversions of ADR-0068 rule N3.
HOST_FLOAT_CASTS = {"f32", "f64", "i32", "i64"}
HOST_FLOAT_CAST_RE = re.compile(r"\bas\s+([^\s;,(){}]+)")
HOST_FLOAT_REACH_RE = re.compile(r"(?:\.|(?<!\bclippy)::)\s*([A-Za-z_]\w*)")
# What would hide a name from the rule above, or an operation from a reader.
HOST_FLOAT_BANNED_RE = re.compile(
    r"%|\$|\b(?:macro_rules|type|extern|asm|std|include\w*)\b|(?<!super)::\s*[{*<]|<[^<>;{}]*>\s*::")


def check_host_float(root: Path, errors: list[str]) -> None:
    """The closed arithmetic of ADR-0068 section 2.2."""
    dirs = crate_dirs(root)
    for site, users in sorted(HOST_FLOAT.items()):
        owners = [name for name, path in dirs.items()
                  if (root / site).is_relative_to(path)]
        if not owners:
            continue
        owner = owners[0]
        if not (root / site).is_file():
            errors.append(f"{site}: the HOST_FLOAT file does not exist; remove its row")
            continue
        code = production_code(root / site)

        def report(offset: int, message: str) -> None:
            line = code.count("\n", 0, offset) + 1
            errors.append(f"{site}:{line}: {message} (ADR-0068 section 2.2)")

        for match in HOST_FLOAT_REACH_RE.finditer(code):
            if match.group(1) not in HOST_FLOAT_NAMES:
                report(match.start(), f"'{match.group(1)}' is not in the closed list of float operations")
        for match in HOST_FLOAT_CAST_RE.finditer(code):
            if match.group(1) not in HOST_FLOAT_CASTS:
                report(match.start(), f"a conversion to '{match.group(1)}' is not in the closed list")
        for match in HOST_FLOAT_BANNED_RE.finditer(code):
            report(match.start(), f"'{match.group().strip()}' is not allowed beside host floats")
        # Overlapping matches: a public field lies inside its struct's match.
        for match in re.finditer(r"\b(?=((?:pub|impl)\b[^{;]*))", code):
            item = match.group(1)
            if re.match(r"pub\s*(?!\()", item):
                report(match.start(), "items must be pub(super)")
            # The private field of a wrapper is the one place for a float here;
            # a public field is a match of its own.
            wrapper = re.match(r"pub\s*\([^)]*\)\s*struct\b", item)
            if FLOAT_RE.search(item) and not wrapper:
                report(match.start(), "f32/f64 may not leave the file in a signature, field or impl")

        workspace = load_toml(root / "Cargo.toml") if (root / "Cargo.toml").is_file() else {}
        workspace_deps = (workspace.get("workspace") or {}).get("dependencies") or {}
        for name, path in sorted(dirs.items()):
            if owner in dependency_names(load_toml(path / "Cargo.toml"), workspace_deps)[0] and name not in users:
                errors.append(f"'{name}' may not depend on '{owner}'; its users are the row "
                              "host_float in tools/arch_lint.d (ADR-0068 section 2.1)")

    settings = [root / ".cargo" / "config.toml", root / ".cargo" / "config"]
    for path in all_manifests(root) + [path for path in settings if path.is_file()]:
        if "llvm-args" in path.read_text(encoding="utf-8"):
            errors.append(f"{path.relative_to(root)}: llvm-args can change the float "
                          "arithmetic (ADR-0068 section 2.2)")


def _body_unconditionally_returns(rust: RustText, brace: int, end: int) -> bool:
    """True when the block contains a top-level `return ...;` before `}`."""
    stmt_start = True
    for t in rust.top(brace + 1, end):
        word = rust.words[t]
        if stmt_start and word == "return":
            if rust.find(t + 1, end, {";"}) < end:
                return True
        if word == ";":
            stmt_start = True
        elif word == "{" and t in rust.ends:
            stmt_start = True
        else:
            stmt_start = False
    return False


def _in_spans(offset: int, spans: list[tuple[int, int]]) -> bool:
    return any(start <= offset < end for start, end in spans)


def _requires_positive_hook_guard(rust: RustText, start: int, end: int) -> bool:
    """Recognize a guard path required by a condition's `&&` tree."""
    words = rust.words
    while start < end and words[start] == "(" and rust.ends.get(start) == end - 1:
        start, end = start + 1, end - 1
    if POSITIVE_GUARD_RE.fullmatch(rust.text(start, end)):
        return True

    term = start
    guarded = False
    for i in rust.top(start, end):
        operator = words[i]
        if operator not in {"&&", "||", "|"}:
            continue
        # A logical operator follows an operand. In prefix position, `&&`
        # borrows and a closure's body can consume the rest of the condition.
        previous = words[i - 1] if i > term else ""
        if (not re.fullmatch(r"\w+|[)\]}?]", previous)
                or previous in {"return", "break", "yield", "mut", "const", "move", "async"}):
            if operator in {"||", "|"}:
                return guarded
            continue
        if operator == "||":
            # Either side may open the block, so each needs its own guard.
            return (_requires_positive_hook_guard(rust, start, i)
                    and _requires_positive_hook_guard(rust, i + 1, end))
        if operator == "&&":
            guarded = guarded or _requires_positive_hook_guard(rust, term, i)
            term = i + 1
    return guarded or (term > start and _requires_positive_hook_guard(rust, term, end))


def check_hook_guards(root: Path, errors: list[str], *, rules: ArchitectureRules | None = None) -> None:
    """Hook calls only inside an OBSERVED / ENABLED guard (ADR-0004 s.9).

    Textual approximation over balanced tokens: a call counts as guarded
    inside an `if` block whose condition is a positive OBSERVED / ENABLED /
    ACCESS_PROBES / STEPPED path or requires one through `&&`, or in the
    remainder of an enclosing block after an exact early-return guard
    `if !<path>::(OBSERVED|ENABLED|ACCESS_PROBES|STEPPED)
    { ... return ...; }`. `ProbeEvent::` is suppressed only inside match-arm
    patterns (before `=>`) and the pattern argument of `matches!(...)`.
    """
    rules = rules if rules is not None else architecture_rules(root, errors)
    for package, crate_dir in sorted(crate_dirs(root).items()):
        if package not in rules.core_layer:
            continue
        for path in production_rs_files(crate_dir):
            rel = path.relative_to(root)
            if not HOOK_CALL_RE.search(production_code(path)):
                continue
            code = strip_noncode(production_source(path.read_text(encoding="utf-8")),
                                 keep_literal_tokens=True)
            rust = RustText(code)
            words = rust.words

            # Innermost enclosing `{ ... }` closing token index for each token.
            enclosing_end: list[int | None] = [None] * len(words)
            brace_stack: list[int] = []
            for i, word in enumerate(words):
                if word == "}" and brace_stack and rust.ends.get(brace_stack[-1]) == i:
                    brace_stack.pop()
                enclosing_end[i] = rust.ends[brace_stack[-1]] if brace_stack else None
                if word == "{" and i in rust.ends:
                    brace_stack.append(i)

            # Pattern spans where `ProbeEvent::` is a match pattern, not a construction.
            pattern_spans: list[tuple[int, int]] = []
            match_braces: set[int] = set()
            for _, brace, end in rust.matches():
                match_braces.add(brace)
                for pattern, guard, _arrow, _stop in rust.arms(brace, end):
                    if pattern < guard:
                        pattern_spans.append((rust.offsets[pattern], rust.offsets[guard]))
            for i, word in enumerate(words):
                if word == "matches" and words[i + 1:i + 2] == ["!"] and i + 2 in rust.ends:
                    end = rust.ends[i + 2]
                    comma = rust.find(i + 3, end, {","})
                    if comma < end:
                        pat_end = rust.find(comma + 1, end, {"if"})
                        if comma + 1 < pat_end:
                            pattern_spans.append((rust.offsets[comma + 1], rust.offsets[pat_end]))

            # Guarded character spans from positive `if` guards and exact early returns.
            guarded_spans: list[tuple[int, int]] = []
            for i, word in enumerate(words):
                if word != "if":
                    continue
                brace = None
                for tok in rust.top(i + 1, len(words)):
                    w = words[tok]
                    if w in {";", "=>", "}"}:
                        break
                    if w == "{":
                        if tok in match_braces or (tok > 0 and words[tok - 1] == "!"):
                            continue
                        if tok in rust.ends:
                            brace = tok
                        break
                if brace is None:
                    continue
                body_end = rust.ends[brace]
                cond_text = rust.text(i + 1, brace).strip()
                if NEGATED_GUARD_RE.fullmatch(cond_text):
                    # Exact negated guard: guards the remainder of the enclosing
                    # block only when it is a top-level statement (not `else if`
                    # or part of a compound expression) and its body exits
                    # unconditionally via a top-level `return ...;`.
                    at_stmt_start = i == 0 or words[i - 1] in {"{", ";", "}", "]"}
                    outer_end = enclosing_end[i]
                    if (at_stmt_start and outer_end is not None
                            and _body_unconditionally_returns(rust, brace, body_end)):
                        guarded_spans.append((rust.limits[body_end], rust.offsets[outer_end]))
                elif _requires_positive_hook_guard(rust, i + 1, brace):
                    guarded_spans.append((rust.offsets[brace], rust.limits[body_end]))

            # A function that receives or returns a ProbeEvent converts or
            # forwards one. The guard belongs where the event is first built
            # and where it reaches a hook.
            for i, word in enumerate(words):
                if word != "fn":
                    continue
                brace = rust.find(i + 1, len(words), {"{", ";"})
                if brace not in rust.ends:
                    continue
                signature = words[i + 1:brace]
                if "ProbeEvent" in signature:
                    guarded_spans.append((rust.offsets[brace], rust.limits[rust.ends[brace]]))

            reported_lines: set[int] = set()
            for match in HOOK_CALL_RE.finditer(code):
                offset = match.start()
                if _in_spans(offset, guarded_spans):
                    continue
                if match.group(0).startswith("ProbeEvent::") and _in_spans(offset, pattern_spans):
                    continue
                lineno = code.count("\n", 0, offset) + 1
                reported_lines.add(lineno)
            for lineno in sorted(reported_lines):
                errors.append(
                    f"{rel}:{lineno}: hook call outside an OBSERVED / "
                    "ENABLED guard in core-layer crate "
                    f"'{package}' (ADR-0004 section 9)"
                )


# ADR-0007 §§9, 12.2. Parse delimiters and the Rust forms named in the
# rules; leave macro expansion and expression typing to rustc.
RUST_TOKEN = re.compile(
    r"[A-Za-z_]\w*|[0-9]\w*|::|=>|->|\.\.=|\.\.|==|!=|<=|>=|&&|\|\||\S"
)
DELIMITERS = {"(": ")", "[": "]", "{": "}"}
MARK = re.compile(r"(?m)^\s*// tablegen: (selector|data)[ \t]*$")
COMPARISON_TRAITS = {"PartialEq", "Eq", "PartialOrd", "Ord", "Hash"}
COMPARISON_CALLS = {"eq", "ne", "cmp", "partial_cmp", "contains"}
COMPARISON_OPERATORS = {"==", "!=", "<", "<=", ">", ">="}
GENERATED_SELECTORS = {"top-m68000": {"tables.rs", "scc68070/tables.rs"}, "top-z80": {"tables.rs"}}
# The actions of a processor. A second processor in a crate has its own ones in
# `OwnAct`, and its `Act` also names those it shares.
ACTION_SELECTORS = {"Act", "OwnAct"}
# Directories one processor's lock section leaves out (ADR-0007 §12.1). The
# generator reads the same file.
LEFT_OUT = "tools/tablegen/left-out.txt"
PRIMITIVE_TYPES = {
    "bool", "char", "str", "usize", "isize", "u8", "u16", "u32", "u64",
    "u128", "i8", "i16", "i32", "i64", "i128", "f32", "f64",
}
PATTERN_KEYWORDS = {"ref", "mut", "true", "false"}


class RustText:
    """A delimiter index over stripped Rust source with stable source offsets."""

    def __init__(self, source: str):
        self.source = source
        # Plain columns: a match object per token costs gigabytes over the tree.
        self.words = []
        self.offsets = array("L")
        self.limits = array("L")
        interned = {}
        for token in RUST_TOKEN.finditer(source):
            word = token[0]
            self.words.append(interned.setdefault(word, word))
            self.offsets.append(token.start())
            self.limits.append(token.end())
        self.ends = {}
        self.starts = {}
        stack = []
        for i, word in enumerate(self.words):
            if word in DELIMITERS:
                stack.append(i)
            elif stack and word == DELIMITERS[self.words[stack[-1]]]:
                start = stack.pop()
                self.ends[start] = i
                self.starts[i] = start

    def text(self, start, end):
        if start >= end:
            return ""
        return self.source[self.offsets[start]:self.limits[end - 1]]

    def top(self, start, end):
        while start < end:
            yield start
            start = self.ends.get(start, start) + 1

    def find(self, start, end, words):
        return next((i for i in self.top(start, end) if self.words[i] in words), end)

    def matches(self):
        for i, word in enumerate(self.words):
            if word != "match":
                continue
            for brace in self.top(i + 1, len(self.words)):
                if self.words[brace] in {";", "=>", "}"}:
                    break
                if self.words[brace] != "{":
                    continue
                end = self.ends.get(brace, brace)
                if self.words[end + 1:end + 2] == ["{"]:
                    continue  # a block scrutinee, followed by the match body
                yield i, brace, end
                break

    def arms(self, brace, end):
        start = brace + 1
        while start < end:
            arrow = self.find(start, end, {"=>"})
            if arrow == end:
                return
            pattern = start
            while self.words[pattern:pattern + 2] == ["#", "["]:
                pattern = self.ends[pattern + 1] + 1
            guard = self.find(pattern, arrow, {"if"})
            body = arrow + 1
            if self.words[body:body + 1] == ["{"]:
                start = self.ends[body] + 1
            else:
                start = self.find(body, end, {","}) + 1
            if self.words[start:start + 1] == [","]:
                start += 1
            yield pattern, guard, arrow, min(start, end)


TEST_ATTR_RE = r"#\[\s*(?:cfg\s*\(\s*test\s*\)|test)\s*\]"
CFG_TEST_ATTR_RE = re.compile(
    r"^#\[\s*cfg\s*\(\s*(?:test|all\s*\((?:[^()]*,\s*)*test(?:\s*,[^()]*)?\))\s*\)\s*\]$"
)
INNER_CFG_TEST_RE = re.compile(
    r"\s*cfg\s*\(\s*(?:test|all\s*\((?:[^()]*,\s*)*test(?:\s*,[^()]*)?\))\s*\)\s*"
)
PATH_ATTR_RE = re.compile(r'^#\[\s*path\s*=\s*"([^"]+)"\s*\]$')


INNER_ATTR_RE = re.compile(r"\s*#\s*!\s*\[")
MOD_ITEM_RE = re.compile(r"\bmod\s+[A-Za-z_]")


def starts_with_cfg_test(code: str) -> bool:
    """True when the file's leading inner attributes include #![cfg(test)]."""
    if not INNER_ATTR_RE.match(code):
        return False
    rust = RustText(code)
    i = 0
    while rust.words[i:i + 3] == ["#", "!", "["] and i + 2 in rust.ends:
        end = rust.ends[i + 2]
        if INNER_CFG_TEST_RE.fullmatch(rust.text(i + 3, end)):
            return True
        i = end + 1
    return False


def _mod_declarations(
    file_path: Path,
    raw: str,
    rust: RustText,
    start: int,
    end: int,
    in_cfg_test: bool,
    inline_mods: tuple[str, ...],
    base_override: Path | None = None,
) -> list[tuple[Path, bool]]:
    """Return (resolved_child_path, is_cfg_test) for out-of-line `mod` items."""
    out: list[tuple[Path, bool]] = []
    words = rust.words
    if base_override is not None:
        base_dir = base_override
    elif file_path.name in {"lib.rs", "main.rs", "mod.rs"}:
        base_dir = file_path.parent
    else:
        base_dir = file_path.parent / file_path.stem

    attrs: list[str] = []
    i = start
    while i < end:
        word = words[i]
        if word == "#" and words[i + 1:i + 2] == ["["] and i + 1 in rust.ends:
            attr_end = rust.ends[i + 1]
            attrs.append(raw[rust.offsets[i]:rust.limits[attr_end]])
            i = attr_end + 1
            continue
        if word == "#" and words[i + 1:i + 3] == ["!", "["] and i + 2 in rust.ends:
            i = rust.ends[i + 2] + 1
            attrs.clear()
            continue
        j = i
        if words[j:j + 1] == ["pub"]:
            j += 1
            if words[j:j + 1] == ["("] and j in rust.ends:
                j = rust.ends[j] + 1
        if j + 2 < end and words[j] == "mod" and re.fullmatch(r"[A-Za-z_]\w*", words[j + 1]):
            mod_name = words[j + 1]
            delim = words[j + 2]
            has_cfg_test = any(CFG_TEST_ATTR_RE.fullmatch(a.strip()) for a in attrs)
            path_attr = next(
                (m.group(1) for a in attrs if (m := PATH_ATTR_RE.fullmatch(a.strip()))),
                None,
            )
            child_is_test = in_cfg_test or has_cfg_test
            attrs.clear()
            if delim == ";":
                if path_attr is not None:
                    if inline_mods:
                        target_dir = base_dir.joinpath(*inline_mods)
                    else:
                        target_dir = base_override if base_override is not None else file_path.parent
                    candidate = (target_dir / path_attr).resolve()
                    if candidate.is_file():
                        out.append((candidate, child_is_test))
                else:
                    search_dir = base_dir.joinpath(*inline_mods)
                    for candidate in (search_dir / f"{mod_name}.rs", search_dir / mod_name / "mod.rs"):
                        if candidate.is_file():
                            out.append((candidate.resolve(), child_is_test))
                            break
                i = j + 3
                continue
            if delim == "{" and j + 2 in rust.ends:
                body_end = rust.ends[j + 2]
                if path_attr is not None:
                    if inline_mods:
                        next_override = (base_dir.joinpath(*inline_mods) / path_attr).resolve()
                    else:
                        parent = base_override if base_override is not None else file_path.parent
                        next_override = (parent / path_attr).resolve()
                    next_inline: tuple[str, ...] = ()
                else:
                    next_override = base_override
                    next_inline = inline_mods + (mod_name,)
                out.extend(_mod_declarations(
                    file_path, raw, rust, j + 3, body_end,
                    child_is_test, next_inline, next_override,
                ))
                i = body_end + 1
                continue
        attrs.clear()
        if word in DELIMITERS and i in rust.ends:
            i = rust.ends[i] + 1
        else:
            i += 1
    return out


def test_module_files(crate_dir: Path) -> set[Path]:
    """Files under crate_dir/src compiled only under cfg(test).

    A file counts as test code only when it starts with #![cfg(test)] or is
    included solely via #[cfg(test)] mod declarations (including nested
    submodules). File names alone are never trusted.
    """
    src = crate_dir / "src"
    if not src.is_dir():
        return set()
    all_files = {p.resolve() for p in rs_files(crate_dir)}
    inner_test: set[Path] = set()
    for path in all_files:
        raw = path.read_text(encoding="utf-8")
        if "cfg" in raw and starts_with_cfg_test(strip_noncode(raw)):
            inner_test.add(path)

    roots: list[Path] = []
    for root_name in ("lib.rs", "main.rs"):
        candidate = (src / root_name).resolve()
        if candidate in all_files:
            roots.append(candidate)
    bin_dir = src / "bin"
    if bin_dir.is_dir():
        for p in sorted(bin_dir.rglob("*.rs")):
            rp = p.resolve()
            if rp in all_files:
                roots.append(rp)

    shipped: set[Path] = set()
    test_reached: set[Path] = set()
    queue: list[tuple[Path, bool]] = [(r, r in inner_test) for r in roots]
    for path in inner_test:
        queue.append((path, True))

    while queue:
        current, is_test = queue.pop()
        if is_test:
            if current in test_reached:
                continue
            test_reached.add(current)
        else:
            if current in shipped:
                continue
            shipped.add(current)
        raw = current.read_text(encoding="utf-8")
        code = strip_noncode(raw)
        if not MOD_ITEM_RE.search(code):
            continue
        rust = RustText(code)
        for child, child_is_test in _mod_declarations(
            current, raw, rust, 0, len(rust.words), is_test, ()
        ):
            if child not in all_files:
                continue
            effective_test = is_test or child_is_test or (child in inner_test)
            queue.append((child, effective_test))

    return inner_test | (test_reached - shipped)


FRAME_SINK_FOR = re.compile(r"\bFrameSink\s+for\b")
FRAME_SINK_IMPL = re.compile(r"\bFrameSink\s+for\s+(\(\s*\)|[\w:]+)[^{;]*\{")


def check_frame_sink_views(root: Path, errors: list[str]) -> None:
    """A shipped FrameSink forwards views or is listed as single-view.

    This finds the method. The sink's `assert_forwards_views` test checks what
    it does.
    """
    seen: dict[str, set[str]] = {}
    for crate_dir in crate_dirs(root).values():
        # Few files name the trait, and stripping one is slow.
        if not any(FRAME_SINK_FOR.search(path.read_text(encoding="utf-8")) for path in rs_files(crate_dir)):
            continue
        for path in production_rs_files(crate_dir):
            rel = path.relative_to(root).as_posix()
            if not FRAME_SINK_FOR.search(path.read_text(encoding="utf-8")):
                continue
            code = production_code(path)
            for match in FRAME_SINK_IMPL.finditer(code):
                name = re.sub(r"\s", "", match.group(1)).split("::")[-1]
                depth, end = 1, match.end()
                while depth and end < len(code):
                    depth += {"{": 1, "}": -1}.get(code[end], 0)
                    end += 1
                listed = name in SINGLE_VIEW_SINKS.get(rel, {})
                if listed:
                    seen.setdefault(rel, set()).add(name)
                if re.search(r"\bfn\s+view_span\b", code[match.end():end]):
                    if listed:
                        errors.append(f"{rel}: single_view_sinks entry '{name}' defines view_span; "
                                      "remove the row")
                elif not listed:
                    line = code.count("\n", 0, match.start()) + 1
                    errors.append(
                        f"{rel}:{line}: FrameSink '{name}' drops every view but the first: "
                        "forward view_span, or list it in single_view_sinks in "
                        "tools/arch_lint.d with the reason (ADR-0063 section 2)")
    for rel, rows in SINGLE_VIEW_SINKS.items():
        # A fixture tree does not hold the listed files.
        if (root / rel).is_file():
            for name in sorted(rows.keys() - seen.get(rel, set())):
                errors.append(f"{rel}: single_view_sinks entry '{name}' is unused; remove it")
        elif (root / "Cargo.toml").is_file() and (root / "tools/arch_lint.d").is_dir():
            errors.append(f"{rel}: single_view_sinks names a file that does not exist")


def production_rs_files(crate_dir: Path) -> list[Path]:
    """Shipped files of a crate, computed once per crate while main() runs."""
    files = _PRODUCTION_FILES.get(crate_dir) if _PRODUCTION_FILES is not None else None
    if files is None:
        test_only = test_module_files(crate_dir)
        files = [p for p in rs_files(crate_dir) if p.resolve() not in test_only]
        if _PRODUCTION_FILES is not None:
            _PRODUCTION_FILES[crate_dir] = files
    return files


# Set only by main(), which reads a tree that does not change under it.
_PRODUCTION_FILES: dict[Path, list[Path]] | None = None
_PRODUCTION_CODE: dict[Path, str] | None = None


def test_item_spans(code: str) -> list[tuple[int, int]]:
    """Offsets of the direct #[cfg(test)]/#[test] items in stripped source."""
    if starts_with_cfg_test(code):
        return [(0, len(code))]
    attrs = list(re.finditer(TEST_ATTR_RE, code))
    if not attrs:
        return []
    rust = RustText(code)
    spans = []
    for attr in attrs:
        start = bisect_left(rust.offsets, attr.end())
        while rust.words[start:start + 2] == ["#", "["]:
            start = rust.ends[start + 1] + 1
        # A #[cfg(test)] enum variant (`Legacy,`) is not an item with a
        # body: blank only the variant, not the enclosing block beyond it.
        if (start + 1 < len(rust.words) and rust.words[start + 1] == ","
                and re.fullmatch(r"[A-Za-z_]\w*", rust.words[start])):
            spans.append((attr.start(), rust.limits[start + 1]))
            continue
        stop = rust.find(start, len(rust.words), {"{", ";"})
        if stop < len(rust.words):
            spans.append((attr.start(), rust.limits[rust.ends.get(stop, stop)]))
    return spans


@functools.lru_cache(maxsize=8)
def production_source(source: str) -> str:
    """Blank direct #[cfg(test)]/#[test] items, preserving locations."""
    done = 0
    for start, end in test_item_spans(strip_noncode(source)):
        if end > done:
            source = source[:start] + blank(source[start:end]) + source[end:]
            done = end
    return source


def production_code(path: Path) -> str:
    """Shipped code of a file, without comments or literals; cached like the file list."""
    code = _PRODUCTION_CODE.get(path) if _PRODUCTION_CODE is not None else None
    if code is None:
        code = strip_noncode(production_source(path.read_text(encoding="utf-8")))
        if _PRODUCTION_CODE is not None:
            _PRODUCTION_CODE[path] = code
    return code


# Names in a definition/use are read with paths intact. Import trees and
# aliases keep resolution crate-scoped even when two crates share a name.
TYPE_DECL = re.compile(
    r"\b(?P<kind>struct|enum|type)\s+(?P<name>\$?\w+)"
    r"\s*(?:<(?P<generics>[^{};]*?)>)?\s*(?P<start>[({=;])"
)
IDENT_PATH = r"[A-Za-z_]\w*(?:\s*::\s*[A-Za-z_]\w*)*"
TRAIT_IMPL = re.compile(
    rf"\bimpl\s*(?:<[^{{}};]*?>\s*)?(?P<trait>{IDENT_PATH})"
    rf"(?:\s*<[^{{}};]*?>)?\s+for\s+(?P<target>{IDENT_PATH})"
)


def path_parts(path):
    return tuple(re.split(r"\s*::\s*", path.strip()))


def imported_name(file, path):
    names = path_parts(path)
    return file.imports.get(names[0], (names[0],)) + names[1:]


def import_paths(rust, start, end, prefix=()):
    """Flatten brace imports without treating a variant as a type alias."""
    while start < end:
        stop = rust.find(start, end, {","})
        brace = rust.find(start, stop, {"{"})
        words = rust.words[start:brace]
        if brace < stop:
            yield from import_paths(rust, brace + 1, rust.ends[brace],
                                    prefix + tuple(w for w in words if w != "::"))
        elif words:
            rename = words.index("as") if "as" in words else len(words)
            path = prefix + tuple(w for w in words[:rename] if w != "::")
            if path[-1] == "self":
                path = path[:-1]
            if path:
                yield path, words[rename + 1] if rename < len(words) else path[-1]
        start = stop + 1


def placed_imports(rust):
    """Each import with the token index of its `use`."""
    for i, word in enumerate(rust.words):
        if word == "use":
            for path, name in import_paths(rust, i + 1, rust.find(i + 1, len(rust.words), {";"})):
                yield i, path, name


def imports(rust):
    for _, path, name in placed_imports(rust):
        yield path, name


class RustFile:
    def __init__(self, package, path, crate):
        self.package = package
        self.path = path
        rel = path.relative_to(crate / "src")
        self.generated = rel.as_posix() in GENERATED_SELECTORS.get(package, ())
        self.module = tuple(rel.with_suffix("").parts)
        if self.module[-1] in {"lib", "main", "mod"}:
            self.module = self.module[:-1]
        self.source = production_source(path.read_text(encoding="utf-8"))
        # Literals stay as `0`, so that a literal pattern is not an empty one.
        self.code = strip_noncode(self.source, keep_literal_tokens=True)
        self.rust = RustText(self.code)
        used = list(imports(self.rust))
        self.imports = dict((name, path) for path, name in used if name != "*")
        self.globs = [path[:-1] for path, name in used if name == "*"]
        self.types = {}
        # Every `type` item with a value: a name may repeat within one file.
        self.aliases = []
        self.impls = list(TRAIT_IMPL.finditer(self.code))
        self.macros = [(self.rust.words[i + 2], self.rust.offsets[i], self.rust.offsets[self.rust.ends[i + 3]])
                       for i, word in enumerate(self.rust.words)
                       if word == "macro_rules" and i + 3 in self.rust.ends]
        traits = set()
        for i, word in enumerate(self.rust.words):
            if word != "impl":
                continue
            brace = self.rust.find(i + 1, len(self.rust.words), {"{", ";"})
            head = self.rust.words[i + 1:brace + 1]
            # `for<'a>` is a bound, not the `for` of a trait implementation.
            if brace in self.rust.ends and any(
                    a == "for" and b != "<" for a, b in zip(head, head[1:])):
                traits.add(brace)
        self.trait_impls = traits
        for decl in TYPE_DECL.finditer(self.code):
            pos = decl.start()
            # Associated types are contracts, not workspace type aliases.
            if decl["kind"] == "type":
                associated = self.in_trait_impl(bisect_left(self.rust.offsets, pos))
                if decl["start"] == "=":
                    self.aliases.append((decl, associated))
                # `type Name;` is a trait's declaration.
                if associated or decl["start"] != "=" or decl["name"] == "Scalars":
                    continue
            i = bisect_left(self.rust.offsets, pos) - 1
            words = self.rust.words
            if i in self.rust.starts and words[i] == ")":
                opener = self.rust.starts[i]
                if words[opener - 1] == "pub":
                    i = opener - 1
            if words[i] == "pub":
                i -= 1
            while i >= 1 and words[i] == "]" and i in self.rust.starts:
                opener = self.rust.starts[i]
                if words[opener - 1] != "#":
                    break
                i = opener - 2
            start = self.rust.limits[i] if i >= 0 else 0
            derives = {trait for group in re.findall(r"derive\s*\(([^)]*)\)", self.code[start:pos])
                       for trait in re.findall(r"\b\w+\b", group)}
            markers = list(MARK.finditer(self.source, start, pos))
            mark = markers[-1][1] if markers else None
            names = [decl["name"]]
            if names[0].startswith("$"):
                # `struct $name` takes its name from the first argument.
                macro = self.macro_of(pos)
                names = [name for start, end in self.invocations(macro)
                         if (name := self.first_argument(start, end))] if macro else []
            for name in names:
                # An alias never hides an enum or a struct of the same name.
                if decl["kind"] == "type" and name in self.types:
                    continue
                self.types[name] = (decl, derives, mark)

    def in_trait_impl(self, item):
        """Whether the item is a direct member of an `impl Trait for Type`."""
        depth = 0
        for i in range(item - 1, -1, -1):
            if i in self.rust.starts:
                depth += 1
            elif i in self.rust.ends:
                if not depth:
                    return i in self.trait_impls
                depth -= 1
        return False

    def macro_of(self, offset):
        """The macro_rules definition an offset lies in, if any."""
        return next((name for name, start, end in self.macros if start < offset < end), None)

    def invocations(self, macro):
        words = self.rust.words
        for i, word in enumerate(words):
            if (word == macro and words[i + 1:i + 2] == ["!"] and i + 2 in self.rust.ends
                    and self.macro_of(self.rust.offsets[i]) != macro):
                yield i + 3, self.rust.ends[i + 2]

    def first_argument(self, start, end):
        words = self.rust.words
        if words[start] == "pub":
            start += 1
            if words[start] == "(":
                start = self.rust.ends[start] + 1
        return words[start] if start < end and re.fullmatch(r"[A-Za-z_]\w*", words[start]) else None

    def report(self, errors, root, offset, message):
        line = self.code.count("\n", 0, offset) + 1
        errors.append(f"{self.path.relative_to(root)}:{line}: {message}")


def rust_files(root, packages):
    return [RustFile(package, file, crate)
            for package, crate in sorted(crate_dirs(root).items()) if package in packages
            for file in production_rs_files(crate)]


# The existing VDP integration test counts paths in an opt-in feature build.
# These two statements are the instrumentation's only ownership exceptions.
VDP_SPAN_COVERAGE = "crates/top-vdp/src/span_coverage.rs"
VDP_SPAN_MODULE = '#[cfg(feature = "span-coverage")]\npub mod span_coverage;'
VDP_SPAN_COUNTER = (
    "use core::cell::Cell;",
    "std::thread_local!(static HITS: Cell<Hits> = Cell::default());",
)

ISLAND_ESCAPE_RULES = (
    (r"\b(?:UnsafeCell|SyncUnsafeCell|RefCell|OnceCell|LazyCell|OnceLock|LazyLock|"
     r"Mutex|RwLock|Once|Condvar|mpsc)\b", "interior mutability"),
    # A qualified cell::Cell can use a renamed or globbed standard root.
    # An unqualified Cell can be the VDP's pixel type.
    (r"\bcell\s*::\s*Cell\b", "interior mutability"),
    (r"\bAtomic\w+\b|\batomic\s*::", "atomic state"),
    (r"\bstatic\s+mut\b", "mutable static"),
    (r"\bthread_local\b", "thread-local state"),
    (r"\bunsafe\b|\*\s*(?:mut\b|const\b(?!\s*\{))", "unsafe escape"),
)


def island_escapes(code):
    escapes = [(m.start(), rule) for pattern, rule in ISLAND_ESCAPE_RULES
               for m in re.finditer(pattern, code)]
    if not re.search(r"\b(?:cell|atomic)\b", code):
        return escapes
    rust = RustText(code)
    for i, word in enumerate(rust.words):
        if word != "use":
            continue
        end = rust.find(i + 1, len(rust.words), {";"})
        for imported, _ in import_paths(rust, i + 1, end):
            if (imported[-1:] == ("cell",)
                    or imported[-2:] in (("cell", "Cell"), ("cell", "*"))):
                escapes.append((rust.offsets[i], "interior mutability"))
            if imported[-1:] == ("atomic",):
                escapes.append((rust.offsets[i], "atomic state"))
    return escapes


def check_island_ownership(root: Path, errors: list[str], target_dir: Path | None = None, *, rules: ArchitectureRules | None = None) -> None:
    """Check core source, quoted derive tokens and available generated schema source.

    rustc's forbid(unsafe_code) and each island's Send assertion check the
    compiled type graph separately.
    """
    rules = rules if rules is not None else architecture_rules(root, errors)
    sources = []
    for package, crate in sorted(crate_dirs(root).items()):
        if package in rules.core_layer or package == DERIVE_CRATE:
            sources.extend(production_rs_files(crate))
    if (root / "crates/top-state/Cargo.toml").is_file():
        cargo_out = target_dir if target_dir is not None else root / "target"
        for pattern in ("*/build/top-state-*/out/schemas.rs",
                        "*/*/build/top-state-*/out/schemas.rs"):
            sources.extend(sorted(cargo_out.glob(pattern)))
    for path in sources:
        rel = path.relative_to(root) if path.is_relative_to(root) else path
        code = production_code(path)
        lib = root / "crates/top-vdp/src/lib.rs"
        if (rel.as_posix() == VDP_SPAN_COVERAGE
                and lib.is_file()
                and VDP_SPAN_MODULE in lib.read_text(encoding="utf-8")):
            for statement in VDP_SPAN_COUNTER:
                code = code.replace("\n" + statement + "\n", "\n\n", 1)
        if rel.as_posix() in ISLAND_LOCAL_CELLS:
            allowed = ISLAND_LOCAL_CELLS[rel.as_posix()][0]
            code, count = re.subn(rf"\bcell\s*::\s*{allowed}\b", lambda m: blank(m[0]), code)
            if not count:
                errors.append(f"{rel}: ISLAND_LOCAL_CELLS entry is unused; remove it")
        lines = {(code.count("\n", 0, offset) + 1, rule)
                 for offset, rule in island_escapes(code)}
        for line, rule in sorted(lines):
            errors.append(f"{rel}:{line}: {rule} violates island ownership (ADR-0012)")


def type_parts(text, separator=","):
    """Split field types at outer separators, respecting generics and tuples."""
    rust = RustText(text)
    depth = 0
    start = 0
    for i in rust.top(0, len(rust.words)):
        word = rust.words[i]
        if word == "<":
            depth += 1
        elif word == ">":
            depth -= 1
        elif word == separator and depth == 0:
            yield rust.text(start, i)
            start = i + 1
    if start < len(rust.words):
        yield rust.text(start, len(rust.words))


MACRO_REPETITION = re.compile(r"\$\s*\(")


def without_repetitions(body):
    """Drop `$( … ) sep op` groups of a macro body."""
    while match := MACRO_REPETITION.search(body):
        rust = RustText(body[match.end() - 1:])
        end = rust.limits[rust.ends[0]] + match.end() - 1
        tail = re.match(r"\s*[^\s\w]?\s*[+*?]\s*,?", body[end:])
        body = body[:match.start()] + body[end + (tail.end() if tail else 0):]
    return body


def annotated_types(rust, start, end):
    """The `T` of every `name: T` entry in a macro invocation."""
    i = start
    while i < end:
        if rust.words[i] != ":":
            i = rust.ends.get(i, i) + 1
            continue
        depth, stop = 0, i + 1
        while stop < end:
            word = rust.words[stop]
            if word in {"<", ">"}:
                depth += 1 if word == "<" else -1
            elif depth == 0 and word in {",", ";", "=>"}:
                break
            stop = rust.ends.get(stop, stop) + 1
        yield rust.text(i + 1, stop)
        i = stop


def field_types(file, decl):
    rust = file.rust
    start = bisect_left(rust.offsets, decl.end() - 1)
    brace = rust.words[start]
    if brace == ";":
        return
    end = rust.ends.get(start, start)
    body = rust.text(start + 1, end)
    macro = file.macro_of(decl.start())
    if macro is not None:
        # The macro's own fields, then the ones its invocations supply.
        body = without_repetitions(body)
        for first, last in file.invocations(macro):
            yield from annotated_types(rust, first, last)
            if decl["name"].startswith("$"):
                yield from (argument for argument in list(type_parts(rust.text(first, last)))[1:]
                            if ":" not in RustText(argument).words)
    for field in declared_types(decl, body, brace):
        if macro is None or "$" not in field:
            yield field


def declared_types(decl, body, brace):
    if decl["kind"] == "enum":
        for variant in type_parts(body):
            fields = re.search(r"\b\w+\s*([({])(.*)[)}]\s*$", variant, re.S)
            if fields:
                yield from fields_of(fields[2], fields[1] == "{")
    else:
        yield from fields_of(body, brace == "{")


def fields_of(body, named):
    for field in type_parts(body):
        field = re.sub(r"^(?:\s*#\[[^\]]*\])*\s*(?:pub(?:\([^)]*\))?\s+)?", "", field)
        if field.strip():
            yield re.sub(r"^\w+\s*:\s*", "", field) if named else field


def parameter_names(generics):
    """Type and const parameters in a `<…>` list."""
    names = set()
    for part in type_parts(generics or ""):
        if name := re.match(r"\s*(?:const\s+)?([A-Za-z_]\w*)", part):
            names.add(name[1])
    return names


class TypeIndex:
    """Find a type's declaration from the module that names it."""

    def __init__(self, files):
        self.crates = {file.package.replace("-", "_"): file.package for file in files}
        self.modules = {}
        self.names = {}
        for file in files:
            self.modules.setdefault((file.package, file.module), []).append(file)
            for name in file.types:
                self.names.setdefault((file.package, name), []).append(file)

    def resolve(self, file, parts, depth=0):
        if depth > 8:
            return None
        head, rest = parts[0], parts[1:]
        if not rest and head in file.types:
            return file, head
        imported = file.imports.get(head)
        if imported not in {None, (head,), parts}:
            return self.resolve(file, imported + rest, depth + 1)
        package, module = file.package, file.module
        if head == "crate":
            module, parts = (), rest
        elif head in {"self", "super"}:
            while parts and parts[0] in {"self", "super"}:
                module = module[:-1] if parts[0] == "super" else module
                parts = parts[1:]
        elif rest and head in self.crates and (package, module + (head,)) not in self.modules:
            package, module, parts = self.crates[head], (), rest
        if not parts:
            return None
        return self.lookup(package, module + parts[:-1], parts[-1], file, depth)

    def lookup(self, package, module, name, origin, depth):
        files = self.modules.get((package, module), [])
        if not files and module:
            # A module written inline in its parent's file.
            files = [file for file in self.modules.get((package, module[:-1]), [])
                     if name in file.types]
        for file in files:
            if name in file.types:
                return file, name
        for file in files:
            if name in file.imports and (file is not origin or depth == 0):
                if found := self.resolve(file, file.imports[name], depth + 1):
                    return found
        for file in files:
            for glob in file.globs:
                if found := self.resolve(file, glob + (name,), depth + 1):
                    return found
        # A re-export or a cfg-dependent module: only an unambiguous name will do.
        candidates = self.names.get((package, name), [])
        return (candidates[0], name) if len(candidates) == 1 else None


def check_scalar_defaults(root, errors, files=None, *, rules: ArchitectureRules | None = None):
    rules = rules if rules is not None else architecture_rules(root, errors)
    files = files if files is not None else rust_files(root, rules.core_layer)
    index = TypeIndex(files)
    seen = set()
    aliases = set()
    known = set()

    def unresolved(report, offset, text):
        report.report(errors, root, offset, f"unresolved scalar field type {text!r} (C6)")

    def bind(context, text, report, offset, bound=True, generics=frozenset()):
        text = text.strip()
        if text.startswith("[") and text.endswith("]"):
            bind(context, next(type_parts(text[1:-1], ";"), ""), report, offset, bound, generics)
            return
        if text.startswith("(") and text.endswith(")"):
            for field in type_parts(text[1:-1]):
                bind(context, field, report, offset, bound, generics)
            return
        parsed = re.fullmatch(rf"({IDENT_PATH})(?:\s*<(.*)>)?", text, re.S)
        if not parsed:
            unresolved(report, offset, text)
            return
        if text in generics:
            return  # bound where the type is instantiated
        found = index.resolve(context, path_parts(parsed[1]))
        path = imported_name(context, parsed[1])
        if found is None and path == ("alloc", "vec", "Vec") and parsed[2]:
            # A variable scalar section still binds its entry type (ADR-0097).
            bind(context, parsed[2], report, offset, bound, generics)
            return
        name = path[-1]
        if found is None and (name in PRIMITIVE_TYPES or name == "Option"):
            if name == "Option" and parsed[2]:
                bind(context, parsed[2], report, offset, False, generics)
            return
        if found is None:
            unresolved(report, offset, text)
            return
        file, name = found
        decl, derives, _ = file.types[name]
        key = (file.path, name)
        if decl["kind"] == "type":
            if key in aliases:
                report.report(errors, root, offset, f"cyclic scalar type alias {name} (C6)")
                return
            aliases.add(key)
            rust = file.rust
            start = bisect_left(rust.offsets, decl.end())
            end = rust.find(start, len(rust.words), {";"})
            bind(file, rust.text(start, end), report, offset, bound, parameter_names(decl["generics"]))
            aliases.remove(key)
            return
        if file.package in FOUNDATION:
            # A contract leaf and its instantiated parameters are exempt.
            return
        for argument in type_parts(parsed[2] or ""):
            if not re.fullmatch(r"\s*(?:[0-9{].*|[A-Z][A-Z0-9_]+)", argument, re.S):
                bind(context, argument, report, offset, bound, generics)
        if not bound or key in seen:
            return
        seen.add(key)
        # A derive gives a struct's fields values nobody wrote down. A written
        # `impl Default` and an enum's `#[default]` variant state theirs.
        if "Default" in derives and decl["kind"] == "struct":
            listed = file.path.relative_to(root).as_posix()
            if name in DERIVED_POWER_ON.get(listed, ()):
                known.add((listed, name))
            else:
                file.report(errors, root, decl.start(),
                            f"bound scalar type {name} derives Default (C6)")
        for child in field_types(file, decl):
            bind(file, child, file, decl.start(), True, parameter_names(decl["generics"]))

    for file in files:
        for impl in file.impls:
            if imported_name(file, impl["trait"])[-1] != "Stateful":
                continue
            brace = file.code.find("{", impl.end())
            if brace != -1:
                rust = file.rust
                start = bisect_left(rust.offsets, brace)
                end = rust.ends[start]
                for i in rust.top(start + 1, end):
                    if rust.words[i:i + 3] == ["type", "Scalars", "="]:
                        stop = rust.find(i + 3, end, {";"})
                        scalars = rust.text(i + 3, stop)
                        header = re.match(r"impl\s*<([^{};]*)>", file.code[impl.start():brace])
                        bind(file, impl["target"] if scalars == "Self" else scalars, file, brace,
                             True, parameter_names(header[1] if header else ""))
        rust = file.rust
        for i, word in enumerate(rust.words):
            if word != "power_on" or rust.words[i - 1] != "fn":
                continue
            brace = rust.find(i + 1, len(rust.words), {"{", ";"})
            for j in range(brace + 1, rust.ends.get(brace, brace)):
                if (rust.words[j] == ".." and rust.words[j - 1] in {"{", ","}
                        and rust.words[j + 1] not in {"}", ",", "=>", "="}):
                    file.report(errors, root, rust.offsets[j],
                                "struct update base in power_on (C6)")

    for file in files:
        path = file.path.relative_to(root).as_posix()
        for name in sorted(DERIVED_POWER_ON.get(path, ())):
            if (path, name) not in known:
                errors.append(f"{path}: DERIVED_POWER_ON entry '{name}' is unused; remove it")


def aliased_path(rust, decl):
    """The path a `type` item names, qualified forms included; else ()."""
    start = bisect_left(rust.offsets, decl.end())
    words = rust.words[start:rust.find(start, len(rust.words), {";"})]
    while words and (words[0], words[-1]) in {("<", ">"), ("(", ")")}:
        words = words[1:-1]
    if words[:1] == ["<"]:  # `<T as Trait>::Name`
        depth = 0
        for i, word in enumerate(words):
            depth += (word == "<") - (word == ">")
            if not depth:
                words = ["Self"] + words[i + 1:]
                break
    if words[:1] == ["::"]:
        words = words[1:]
    path = tuple(words[::2])
    if set(words[1::2]) - {"::"} or not all(re.fullmatch(r"[A-Za-z_]\w*", w) for w in path):
        return ()
    return path


def variants_in(file, decl):
    start = decl.end()
    brace = bisect_left(file.rust.offsets, start - 1)
    return {m[1] for field in type_parts(file.rust.text(brace + 1, file.rust.ends[brace]))
            if (m := re.search(r"^(?:\s*#\[[^\]]*\]\s*)*(\w+)", field))}


def irrefutable_pattern(words):
    """Recognize bindings, wildcard and destructuring made only of those."""
    return all(word in {"_", "ref", "mut", "@", "&", "(", ")", ",", "..", "|"}
               or (re.fullmatch(r"[a-z_]\w*", word) and word not in PATTERN_KEYWORDS)
               for word in words)


def visible_enums(file, declared):
    """The enum each name means in a file, when modules declare one name twice.

    A declaration counts from its parent module down, and the innermost wins.
    A name declared once is seen everywhere, wherever that is.
    """
    def depth(entry):
        scope = entry[0].module[:-1]
        return len(scope) if file.module[:len(scope)] == scope else -1

    return {name: max(reversed(entries), key=depth) for name, entries in declared.items()}


def resolved_module(file, path):
    """The module a written path starts from, plus the segments after it."""
    module, path = file.module, list(path)
    if path[0] in {"crate", "$crate"}:
        return tuple(path[1:])
    while path and path[0] in {"self", "super"}:
        if path.pop(0) == "super":
            module = module[:-1]
    return module + tuple(path)


def check_action_matches(root, errors, files=None, *, rules: ArchitectureRules | None = None):
    """Enforce the textual selector rules (ADR-0007 §12.2)."""
    rules = rules if rules is not None else architecture_rules(root, errors)
    files = files if files is not None else rust_files(root, rules.chip_crates)
    exported = {}
    for file in files:
        for name, (decl, _, mark) in file.types.items():
            if decl["kind"] == "enum" and (file.generated or mark == "selector"):
                exported.setdefault(file.package.replace("-", "_"), set()).add(name)
    for package in sorted(rules.chip_crates):
        chip = [file for file in files if file.package == package]
        declared = {}
        for file in chip:
            for name, (decl, derives, mark) in file.types.items():
                if decl["kind"] == "enum":
                    declared.setdefault(name, []).append((file, decl, derives, mark))
        # Two processors in one crate have a selector of the same name each.
        variants = {name: [(entry, variants_in(entry[0], entry[1])) for entry in entries
                           if entry[0].generated or entry[3] == "selector"]
                    for name, entries in declared.items()}
        variants = {name: entries for name, entries in variants.items() if entries}
        constants = {name for file in chip for name in re.findall(
            r"\b(?:const|static)\s+(\w+)\s*:\s*(?:\w+::)*(?:[ui](?:8|16|32|64|128|size))\b",
            file.code)}
        selector_fields = {name for file in chip if not file.generated for name, ty in re.findall(
            rf"\b(\w+)\s*:\s*({IDENT_PATH})", file.code)
            if path_parts(ty)[-1] in variants}
        for file in chip:
            if file.generated:
                continue
            enums = visible_enums(file, declared)
            selectors = {name: found for name, entries in variants.items()
                         for entry, found in entries if entry is enums[name]}
            inner = {name: enums[name][0].module[:-1] for name in selectors
                     if len(declared[name]) > 1 and enums[name][0].module[:-1]}
            check_selectors(file, root, errors, selectors, enums, constants, selector_fields,
                            exported, inner)


def check_selectors(file, root, errors, selectors, enums, constants, selector_fields, exported,
                    inner):
    rust = file.rust
    words = rust.words
    local_typed_names = {name for name, ty in re.findall(
        rf"\b(\w+)\s*:\s*({IDENT_PATH})", file.code)
        if path_parts(ty)[-1] in selectors}

    def report(i, message):
        file.report(errors, root, rust.offsets[i], f"{message} (D2)")

    def named(text, self_type=None):
        # The lookahead keeps the middle of `path::Type::Variant` for the next pair.
        for ty, variant in re.findall(r"\b(\w+)\s*::\s*(?=(\w+))", text):
            name = self_type if ty == "Self" else ty
            if variant in selectors.get(name, ()):
                yield name, variant

    for name, (decl, derives, _) in file.types.items():
        if name in selectors and derives & COMPARISON_TRAITS:
            file.report(errors, root, decl.start(), f"selector {name} derives a comparison trait (D2)")
    module_heads = ({"crate", "self", "super"} | set(file.imports) | set(exported)
                    | set(re.findall(r"\bmod\s+(\w+)", file.code)))
    for decl, associated in file.aliases:
        path = aliased_path(rust, decl)
        if not path:
            continue
        path = imported_name(file, "::".join(path))
        foreign = path[0] in exported and path[0] != file.package.replace("-", "_")
        if path[-1] not in (exported[path[0]] if foreign else selectors):
            continue
        # A trait implementation may bind this crate's selector under its own name.
        if not associated or foreign or decl["name"] != path[-1]:
            file.report(errors, root, decl.start(), "type alias of a selector (D2)")

    def outer(name, path):
        """Whether a path names the outer one of two selectors called `name`."""
        scope = inner[name]
        return resolved_module(file, path)[:len(scope)] != scope

    for i, path, _ in placed_imports(rust):
        if path[-1] in inner and outer(path[-1], path):
            report(i, f"import of another processor's selector {path[-1]}")
    for i, word in enumerate(words):
        if word not in selectors:
            continue
        if word in inner and words[i + 1:i + 2] == ["::"] and words[i + 2:i + 3]:
            start = i
            while start >= 2 and words[start - 1] == "::" and re.fullmatch(r"\w+", words[start - 2]):
                start -= 2
            if start < i and words[i + 2][0].isupper() and outer(
                    word, imported_name(file, "".join(words[start:i + 1]))):
                report(i, f"variant of another processor's selector {word}")
        end = i + 1
        while words[end:end + 1] == [">"]:
            end += 1
        if words[end:end + 1] != ["::"] or words[end + 1:end + 2] == []:
            continue
        # `module::Act::V` names the enum; `P::Act::V` and `<..>::V` go through a type.
        # A path that starts with neither a module nor a crate starts with a type.
        qualified = end > i + 1
        if i >= 2 and words[i - 1] == "::":
            head = words[i - 2]
            qualified |= head == ">" or head[0].isupper() or (
                words[i - 3:i - 2] != ["::"] and head not in module_heads)
        if qualified and words[end + 1] in selectors[word]:
            report(i, f"variant of selector {word} named through a type")
    for impl in file.impls:
        if (imported_name(file, impl["trait"])[-1] in COMPARISON_TRAITS
                and imported_name(file, impl["target"])[-1] in selectors):
            file.report(errors, root, impl.start(), "selector implements a comparison trait (D2)")
    for path, name in imports(rust):
        if path[-2:] == ("mem", "discriminant"):
            file.report(errors, root, 0, "mem::discriminant on the chip path (D2)")
        if (path[-1] in selectors and name != path[-1]
                or len(path) > 1 and path[-2] in selectors):
            file.report(errors, root, 0, f"selector variant import or renamed import {name} (D2)")

    inherent = []
    for i, word in enumerate(words):
        if word == "impl" and words[i + 1:i + 2] and words[i + 1] in selectors:
            brace = rust.find(i + 2, len(words), {"{", ";"})
            if brace in rust.ends and "for" not in words[i + 2:brace]:
                inherent.append((brace, rust.ends[brace], words[i + 1]))

    def self_type(i):
        return next((ty for start, end, ty in inherent if start < i < end), None)

    def raw_call(part):
        return bool(re.search(r"\.\s*raw\s*\(|\b\w+\s*::\s*raw\s*\(", part))

    for i, brace, end in rust.matches():
        arms = list(rust.arms(brace, end))
        pats = [(start, guard, arrow, stop, set(named(rust.text(start, guard), self_type(i))))
                for start, guard, arrow, stop in arms]
        selected = {ty for _, _, _, _, names in pats for ty, _ in names}
        act = ACTION_SELECTORS & selected or (
            not selectors and ACTION_SCRUTINEE_RE.fullmatch(rust.text(i + 1, brace)))
        def has_catchall(start, guard):
            while words[start] == "(" and rust.ends.get(start) == guard - 1:
                start, guard = start + 1, guard - 1
            while start < guard:
                choice = rust.find(start, guard, {"|"})
                if irrefutable_pattern(words[start:choice]):
                    return True
                start = choice + 1
            return False

        if pats and all(has_catchall(start, guard) for start, guard, *_ in pats):
            report(i, "match with no refutable arm")
        if raw_call(rust.text(i + 1, brace)):
            report(i, "match on a raw selector")
        if len(selected) > 1 or (selected and any(
                words[start] == "(" and rust.find(start + 1, rust.ends[start], {","}) < rust.ends[start]
                for start, _, _, _, _ in pats)):
            report(i, "tuple or multiple selectors in one dispatch")
        if (selected or act) and any(has_catchall(start, guard)
                                     for start, guard, *_ in pats):
            report(i, "wildcard or binding arm in a selector match")
        for ty in selected:
            covered = {variant for _, guard, arrow, _, names in pats if guard == arrow
                       for name, variant in names if name == ty}
            missing = selectors[ty] - covered
            if missing:
                report(i, f"selector {ty} dispatch omits {', '.join(sorted(missing))}")
        if ACTION_SELECTORS & selected:
            for _, _, arrow, stop, _ in pats:
                if any(file.source[rust.offsets[k]].isdigit() or words[k] in constants
                       for k in range(arrow + 1, stop)):
                    report(arrow, "numeric literal or constant in an Act arm")
                unknown = {ty for ty in words[arrow + 1:stop]
                           if ty in enums and ty not in selectors and enums[ty][3] != "data"}
                if unknown:
                    report(arrow, f"unclassified enums in Act arm: {', '.join(sorted(unknown))}")

    stop = {";", ",", "{", "}", "=>", "->", "&&", "||", "=", "if", "return", "let"}
    operators = stop | COMPARISON_OPERATORS | {"as", "+", "-", "/", "%", "^", "|"}
    def left_operand(i):
        start = i
        while start:
            prev = start - 1
            if words[prev] in operators | {"(", "[", "}"}:
                break
            start = rust.starts.get(prev, prev)
        return rust.text(start, i)

    def right_operand(i):
        end = rust.find(i, len(words), operators | {")", "]"})
        return rust.text(i, end)

    for i, word in enumerate(words):
        if word == "matches" and words[i + 1:i + 2] == ["!"] and i + 2 in rust.ends:
            end = rust.ends[i + 2]
            comma = rust.find(i + 3, end, {","})
            if any(named(rust.text(comma + 1, end), self_type(i))):
                report(i, "matches! supplies a catch-all for a selector")
            if raw_call(rust.text(i + 3, comma)):
                report(i, "match on a raw selector")
        if word == "let":
            equal = rust.find(i + 1, len(words), {"=", ";", "{"})
            if equal < len(words) and words[equal] == "=" and list(
                    named(rust.text(i + 1, equal), self_type(i))):
                following = rust.find(equal + 1, len(words), {"else", ";", "{"})
                if words[i - 1] in {"if", "while"} or words[following:following + 1] == ["else"]:
                    report(i, "conditional pattern supplies a catch-all for a selector")
        if (word == "discriminant" and i >= 2 and words[i - 1] == "::"
                and (words[i - 2] == "mem"
                     or file.imports.get(words[i - 2], ())[-1:] == ("mem",))):
            report(i, "mem::discriminant on the chip path")
        if word == "as":
            lhs = left_operand(i)
            field = re.search(r"(\.\s*)?(\w+)\s*\)*\s*$", lhs)
            typed = selector_fields if field and field[1] else local_typed_names
            if any(named(lhs, self_type(i))) or (
                    field and field[2] in typed
                    and re.match(r"\s*(?:[ui]\d+|[ui]size)\b", right_operand(i + 1))):
                report(i, "cast of a selector")
        elif word in COMPARISON_OPERATORS:
            lhs, rhs = left_operand(i), right_operand(i + 1)
            if any(named(lhs, self_type(i))) or any(named(rhs, self_type(i))):
                report(i, "comparison against a named selector variant")
            if raw_call(lhs) != raw_call(rhs):
                other = rhs if raw_call(lhs) else lhs
                if (re.fullmatch(rf"\s*(?:[0-9]\w*|{IDENT_PATH})\s*", other)
                        and (other.strip()[:1].isdigit()
                             or path_parts(other)[-1] in constants
                             or re.fullmatch(r"[A-Z][A-Z_0-9]*", path_parts(other)[-1]))):
                    report(i, "comparison of a raw selector with a literal or constant")
        elif word in COMPARISON_CALLS and words[i + 1:i + 2] == ["("]:
            end = rust.ends[i + 1]
            lhs = left_operand(i) if words[i - 1:i] == ["."] else ""
            rhs = rust.text(i + 2, end)
            if any(named(lhs, self_type(i))) or any(named(rhs, self_type(i))):
                report(i, "comparison against a named selector variant")


def check_left_out_directories(root, errors, files=None, *, rules: ArchitectureRules | None = None):
    """Only the crate root names a directory a lock section leaves out (ADR-0007 §12.1).

    The section would otherwise hash code that reaches a file it does not hash.
    """
    listed = root / LEFT_OUT
    if not listed.is_file():
        return
    rules = rules if rules is not None else architecture_rules(root, errors)
    files = files if files is not None else rust_files(root, rules.chip_crates)
    for number, row in enumerate(listed.read_text(encoding="utf-8").splitlines(), 1):
        if not row.strip() or row.startswith("#"):
            continue
        fields = row.split()
        if len(fields) != 3:
            errors.append(f"{LEFT_OUT}: line {number}: expected section, crate and directory")
            continue
        _, package, directory = fields
        source, *module = Path(directory).parts
        if source != "src" or not module:
            errors.append(f"{LEFT_OUT}: line {number}: {directory} is not a directory under src/")
            continue
        module = tuple(module)
        chip = [file for file in files if file.package == package]
        crate_root = next((file for file in chip if not file.module), None)
        if crate_root is None or not any(file.module[:len(module)] == module for file in chip):
            errors.append(f"{LEFT_OUT}: {package} has no {directory} that the lint reads")
            continue
        # A re-export gives the module's items a second name.
        used = list(placed_imports(crate_root.rust))
        names = {module[-1]} | {name for _, path, name in used
                                if module[-1] in path and name != "*"}
        for i, path, name in used:
            if name == "*" and names.intersection(path):
                crate_root.report(errors, root, crate_root.rust.offsets[i],
                                  f"glob import from {directory}: the crate root names what it "
                                  "re-exports (ADR-0007 §12.1)")
        for file in chip:
            if file is crate_root or file.module[:len(module)] == module:
                continue
            for i, word in enumerate(file.rust.words):
                if word in names:
                    file.report(errors, root, file.rust.offsets[i],
                                f"names {word} of {directory}, which a lock section of this crate "
                                "leaves out (ADR-0007 §12.1)")


def check_upc_assignments(root: Path, errors: list[str], *, rules: ArchitectureRules | None = None) -> None:
    """No assignment to `upc` outside the engine (ADR-0004 s.5.1, 17)."""
    rules = rules if rules is not None else architecture_rules(root, errors)
    for package, crate_dir in sorted(crate_dirs(root).items()):
        if package not in rules.chip_crates:
            continue
        for path in rs_files(crate_dir):
            if "engine" in path.parts or path.stem.startswith("engine"):
                continue
            rel = path.relative_to(root)
            for lineno, line in enumerate(_stripped_lines(path), start=1):
                if UPC_ASSIGN_RE.search(line):
                    errors.append(
                        f"{rel}:{lineno}: assignment to 'upc' outside the "
                        f"engine in chip crate '{package}'; actions return "
                        "a Cond and never assign upc (ADR-0004 section 5.1)"
                    )


def check_render_jobs(root: Path, errors: list[str]) -> None:
    """The executor of render jobs only where a row allows it (ADR-0068 s.3.1)."""
    used = set()
    for package, crate_dir in sorted(crate_dirs(root).items()):
        if package.endswith("-tests") or "tests" in crate_dir.parts:
            continue
        for path in production_rs_files(crate_dir):
            if "orkers" not in path.read_text(encoding="utf-8"):
                continue
            rel = path.relative_to(root).as_posix()
            # The whole text: a call may have a line break before its parenthesis.
            code = production_code(path)
            lines = {code.count("\n", 0, found.start()) + 1
                     for found in RENDER_JOBS_RE.finditer(code)}
            for lineno in sorted(lines):
                used.add(rel)
                if rel not in RENDER_JOBS:
                    errors.append(
                        f"{rel}:{lineno}: names the executor of render jobs; "
                        "a family gets its RENDER_JOBS row with its first "
                        "render job (ADR-0068 sections 3.1 and 7)"
                    )
    for rel in sorted(RENDER_JOBS.keys() - used):
        errors.append(f"{rel}: RENDER_JOBS entry is unused; remove it")


def check_render_pool(root: Path, errors: list[str]) -> None:
    """Only launch code asks for the render pool (ADR-0068 s.7.1, item 2)."""
    for package, crate_dir in sorted(crate_dirs(root).items()):
        if package.endswith("-tests") or "tests" in crate_dir.parts:
            continue
        for path in production_rs_files(crate_dir):
            rel = path.relative_to(root).as_posix()
            if (rel in RENDER_POOL_FILES or rel.startswith(RENDER_POOL_LAUNCH)
                    or "render_pool" not in path.read_text(encoding="utf-8")):
                continue
            for lineno, line in enumerate(production_code(path).splitlines(), start=1):
                if re.search(r"\brender_pool\b", line):
                    errors.append(
                        f"{rel}:{lineno}: names render_pool outside launch code; "
                        "take a `&'static dyn Workers` (ADR-0068 section 7.1)"
                    )


def check_inspect_mux(root: Path, errors: list[str]) -> None:
    """Inspect outside test crates only with Mux (ADR-0004 s.8, 17)."""
    for package, crate_dir in sorted(crate_dirs(root).items()):
        if package.endswith("-tests") or "tests" in crate_dir.parts:
            continue
        for path in production_rs_files(crate_dir):
            rel = path.relative_to(root)
            if "Inspect" not in path.read_text(encoding="utf-8"):
                continue
            lines = production_code(path).splitlines()
            for lineno, line in enumerate(lines, start=1):
                for match in INSPECT_RE.finditer(line):
                    observer = match.group(1).split("::")[-1]
                    if len(observer) == 1:
                        continue  # a generic parameter, not an instantiation
                    if "struct Inspect" in line:
                        continue  # the definition site, not an instantiation
                    if rel.as_posix() in INSPECT_OBSERVERS.get(observer, ()):
                        continue
                    if observer != "Mux":
                        errors.append(
                            f"{rel}:{lineno}: 'Inspect<{observer}>' outside "
                            "a test crate; shipped code instantiates "
                            "Inspect only with Mux or a family's one observer "
                            "in INSPECT_OBSERVERS (ADR-0004 section 8)"
                        )


# Device names of Windows, which refuses them as a file or directory name with
# any extension.
WINDOWS_NAME_RE = re.compile(r"(?:con|prn|aux|nul|com[0-9]|lpt[0-9])(?:\..*)?", re.IGNORECASE)


def check_file_names(root: Path, errors: list[str]) -> None:
    """Every tracked path can be checked out on Windows."""
    if not (root / ".git").exists():
        return
    listing = subprocess.run(["git", "-C", str(root), "ls-files", "-z"],
                             check=True, capture_output=True, text=True).stdout
    seen: dict[str, str] = {}
    for path in filter(None, listing.split("\0")):
        for part in path.split("/"):
            if (WINDOWS_NAME_RE.fullmatch(part) or part[-1] in " ."
                    or re.search(r'[<>:"|?*\\\x00-\x1f]', part)):
                errors.append(f"{path}: Windows refuses the name {part!r}")
        other = seen.setdefault(path.lower(), path)
        if other != path:
            errors.append(f"{path}: differs from {other} only in case")


def check_hacks(root: Path, errors: list[str]) -> None:
    registry_path = root / "docs" / "hacks" / "REGISTRY.toml"
    hacks_dir = root / "docs" / "hacks"
    if not registry_path.is_file():
        errors.append("docs/hacks/REGISTRY.toml: missing hack registry")
        return
    data = load_toml(registry_path)
    entries = data.get("hacks") or []
    if not isinstance(entries, list):
        errors.append("docs/hacks/REGISTRY.toml: 'hacks' must be a list of [[hacks]] tables")
        return

    registered: dict[str, dict] = {}
    for entry in entries:
        if not isinstance(entry, dict) or "id" not in entry:
            errors.append(f"docs/hacks/REGISTRY.toml: entry without an 'id': {entry!r}")
            continue
        hack_id = str(entry["id"])
        if not isinstance(entry.get("default"), bool):
            errors.append(f"{hack_id}: default must be a TOML boolean")
        status = entry.get("status")
        if status not in HACK_STATUSES:
            errors.append(
                f"{hack_id}: status must be one of {', '.join(HACK_STATUSES)}, not {status!r}"
            )
        elif status == "enhancement" and entry.get("default") is not False:
            errors.append(f"{hack_id}: an enhancement is off by default (default = false)")
        if not HACK_ID_RE.match(hack_id):
            errors.append(f"docs/hacks/REGISTRY.toml: invalid hack id '{hack_id}' (want HACK-NNNN)")
        if hack_id in registered:
            errors.append(f"docs/hacks/REGISTRY.toml: duplicate hack id '{hack_id}'")
        registered[hack_id] = entry

    files: dict[str, list[str]] = {}
    if hacks_dir.is_dir():
        for path in sorted(hacks_dir.glob("HACK-*.md")):
            match = HACK_FILE_RE.match(path.name)
            if not match:
                errors.append(f"docs/hacks/{path.name}: name must be HACK-NNNN-<slug>.md")
                continue
            files.setdefault(match.group(1), []).append(path.name)

    for hack_id in sorted(registered):
        matches = files.get(hack_id, [])
        if not matches:
            errors.append(f"{hack_id}: registered but no docs/hacks/{hack_id}-*.md file")
        elif len(matches) > 1:
            errors.append(f"{hack_id}: multiple ledger files {matches}; keep exactly one")
    for hack_id, names in sorted(files.items()):
        if hack_id not in registered:
            errors.append(
                f"docs/hacks/{names[0]}: ledger file exists but {hack_id} is not "
                "in docs/hacks/REGISTRY.toml"
            )


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, default=Path(__file__).resolve().parent.parent)
    parser.add_argument("--target-dir", type=Path,
                        help="Cargo output directory if outside the repository")
    args = parser.parse_args()
    root = args.root.resolve()

    # The tree is read once: it does not change while the checks run.
    global _PRODUCTION_FILES, _PRODUCTION_CODE
    _PRODUCTION_FILES, _PRODUCTION_CODE = {}, {}
    try:
        return run_checks(root, args.target_dir)
    finally:
        _PRODUCTION_FILES = _PRODUCTION_CODE = None


def run_checks(root: Path, target_dir: Path | None) -> int:
    errors: list[str] = list(DATA_ERRORS)
    rules = architecture_rules(root, errors)
    graph = check_crates(root, errors, rules)
    check_families(root, errors, graph, rules)
    if (root / "Cargo.toml").is_file():
        check_frontend_sources(root, errors)
        check_frontend_resolve(root, errors)
        check_shipped_dependencies(root, errors)
    check_features(root, errors)
    check_locks(root, errors, rules=rules)
    check_core_source_rules(root, errors, rules=rules)
    check_host_float(root, errors)
    check_frame_sink_views(root, errors)
    check_island_ownership(root, errors, target_dir, rules=rules)
    check_hook_guards(root, errors, rules=rules)
    files = rust_files(root, rules.core_layer)
    check_scalar_defaults(root, errors, files, rules=rules)
    check_action_matches(root, errors, files, rules=rules)
    check_left_out_directories(root, errors, files, rules=rules)
    check_upc_assignments(root, errors, rules=rules)
    check_inspect_mux(root, errors)
    check_render_jobs(root, errors)
    check_render_pool(root, errors)
    check_file_names(root, errors)
    check_hacks(root, errors)
    unknowns_index.check(root, errors)

    if errors:
        print("arch-lint: FAIL")
        for error in errors:
            print(f"  - {error}")
        return 1
    crates = ", ".join(sorted(graph)) or "none"
    print(f"arch-lint: OK (crates checked: {crates}; hack registry and unknowns ledger consistent)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
