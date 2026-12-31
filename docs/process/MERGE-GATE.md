# The merge gate

A pull request is ready to merge when the checks of `.github/workflows/ci.yml`
are green on its merge with `main`. GitHub Actions runs them for every pull
request, forks included, on the merge commit of the branch and `main`.
Nobody has to build or test the workspace on their own machine for the gate.

## What runs

Pull requests and merge groups check affected packages on Linux x86-64.
A merge to `main` does not start a second run. The full workspace runs daily
at 04:00 UTC on the default branch and on `v*` tags. To check a branch by hand,
choose **Actions → Checks → Run workflow**. The default `full` checks the
workspace. `targeted` compares the chosen commit with its first parent.

Release runs the full checks before building the desktop app. Pre-release
does the same unless the owner clears `run_checks`. A `v*` tag also runs the
type-check of the other targets, the measurement build of the core and the
tests on Windows and macOS.

No check of a pull request has a Metal device. To compare the Metal renderer
with the software reference, start **Actions → Metal parity → Run workflow** on
the branch. It fails when the runner has no device that the renderer can use.

No check of a pull request runs on ARM64. To run the tests of the recompiler
(`top-jit`) on ARM64 Linux, macOS and Windows, start **Actions → ARM64
recompiler → Run workflow** on the branch.

| Check | What it proves |
| --- | --- |
| `prepare` | Selects packages and assembles the open Mega Drive firmware and diagnostic tools when needed. |
| `format, lints and locks` | `cargo fmt`, architecture and hack-registry lint, translation checks and `top-i18n` tests, unknowns ledger, spec extracts, generated tables, CPU action revisions and savestate schemas against the base, and tests of the tools. |
| `clippy (Linux)` | Checks all targets of the selected packages with warnings denied. |
| `build the tests` | Builds the selected packages' tests once with their coverage counters. Runs the selected SDL tests that nextest cannot list and the documentation tests of `top-state` when selected. |
| `tests n` | Runs the blocking tests from the archive, split over one to six shards. |
| `tests with assembled programs` | Runs when the selection includes `top-core`, `top-app`, `compat-sweep`, `top-gfx-gl` or `top-probe`. Checks 32X boot, the headless app, software OpenGL shaders and compressed debug symbols. |
| `tests, quarantine (does not block)` | Runs the tests in `tools/ci/quarantine.txt` on full runs only. |
| `gate` | Requires successful preparation, fast checks and all jobs the plan calls for. |

`gate` is the only check to require in a branch rule. GitHub counts a skipped
job as a success, even when it was skipped because a dependency failed. The
gate checks each dependency. It allows unused shards and an explicitly
unneeded programs job, and always rejects failures.

The libretro scripts (`tools/libretro-*`) are outside the gate while that port
is on hold. The unit tests of its crates still run when selected.

## Drafts

A draft runs `prepare`, `format, lints and locks` and, for code changes,
`clippy (Linux)`. Its last check is called `draft, tests not run`. A draft
never produces a `gate` check. Marking it ready starts the checks again with
the selected tests. Going back to draft does not stop a run. The next push
does. Closing or merging a pull request cancels its run.

## Changes to text only

A pull request that changes only Markdown, files under `docs/` or translations
usually needs only preparation and the fast checks. A text file that code
reads counts as code, and so does `locales/en-US/`. See `tools/ci/needs-code.sh`.

## Which packages a pull request checks

Run `tools/ci/affected.py <base commit>` to see the plan for HEAD. Clippy and
the nextest archive use the same Cargo package list. Cargo also builds the
dependencies those packages need. The run summary explains the selection and
reports the number of blocking tests per crate.

- A crate change, including its manifest or build script, selects the crate,
  its direct and transitive dependents, and crates that test with them or
  read their files. Markdown outside a crate selects its readers and their
  dependents. An unowned reader requires a full check.
- Changes confined to `workspace.members` select the affected members still
  present. If none remain and nothing else needs checking, only fast checks
  run after preparation. The lockfile may change entries for selected workspace packages
  and add new dependencies used only by edited manifests. Changes to existing
  dependency versions, removals and other workspace settings require a full run.
- A family schema selects its standalone identity tests in `top-systems` if
  the family has a file there, otherwise in `top-core`. The shared schema
  selects both. The file format also selects `top-state`.
- Translation files select `top-i18n`. The English sources and
  `locales/sources.lock` also select `top-ui` when the change needs code jobs.
- Changes outside these rules, including toolchain or CI configuration,
  firmware and test programs, select the whole workspace.

Every 3000 tests get a shard, up to six. If a full run finds a regression
missed by a pull request, fix the selection as well as the test.

## A picture test that fails only on GitHub

The checks build `top-gfx`, the software renderer, with optimization
(`tools/ci/test-build.toml`), because the interface tests spend most of their
time in it. A local build does not. Its pictures must be the same both ways: a
difference is a fault of the renderer.

## Adding a check

Compiling is what the gate spends its time on. A `cargo` call with other
features or other packages than the shared test build compiles the shared
crates again. Put a new test in the workspace, or run it from the archive that
`build the tests` makes.

A test is stopped after ten minutes. `.config/nextest.toml` lists the longest
tests: they start first and have 30 minutes.

## Before you push

Run `cargo fmt --all -- --check` and the focused tests that help you. The
checks do the rest. A new push cancels the run of the previous one, so push
when you want an answer.

If `main` moved and the change could conflict in meaning, update the branch: a
green run proves the merge with the `main` of that time.

## Proof that a test ran

The log of a test job names only the slow and the failed tests. Each `tests n`
job uploads JUnit XML as `results-tests-<n>`, and the quarantine job uploads
`results-quarantine`. Each names every test that ran, with its result, time and
output. To find a test in a run:

```sh
gh run download <run id> --pattern 'results-*' --dir results
grep -r -A3 'testcase name="[^"]*<test name>"' results
```

A `testcase` without a `failure` passed. Read its output: a test that skipped
itself for a missing file also counts as passed. The log of
`tests with assembled programs` names every test it ran.

## When a check fails

Fix the cause in the pull request. Do not run a failed job again until it
passes. If `main` itself is red, say so in the pull request and link the issue.

A test that fails for a reason outside the change can go in
`tools/ci/quarantine.txt`, with an open issue. It then runs in the non-blocking
job on full runs. The pull request that fixes the test removes the line. Do not
delete such a test or mark it `#[ignore]`.

## Tests that need external media

The runners have no ROM, BIOS or disc image, and none may be added to the
repository, a cache or an artifact. A test that needs one is either marked
`#[ignore]` with the reason, or prints a line that says it skipped and returns.
The test runner has no result for the second kind and counts it as passed, so
each test job lists those tests in its summary. The gate therefore does not
prove anything that depends on external media. If your change needs such a
test, run it where the media is and give the result in the pull request.

## Caches and artifacts

Full scheduled, manual and tag runs on `main` or a tag save the Clippy and test
build caches. A pull request reads the caches and cannot change them.
The jobs use no secret and a read-only token.

The cache of the test build grows, because each run adds what it compiled and
nothing removes the older crates. A cache writer discards a build above 15 GB
unpacked, compiles everything and says so in its summary: `cache dropped at N GB,
cold build`. A new build is 9 GB unpacked and 2.2 GB packed. One run adds up to
6 GB unpacked. So a saved build has at most about 21 GB, which is below 5 GB
packed. The clippy cache has 0.4 GB, grows slowly and starts empty each week, so
it has no limit. Two caches of each kind normally fit in the 10 GB GitHub keeps for
the repository. Above that, GitHub deletes the cache that was not read for the
longest time.

### Folders that a build script watches

Cargo compiles again what is newer than the build, and a checkout makes every
file and folder new. `tools/ci/target_times.py` gives an old time to each file
that has the same content as in the cached build. It does the same for a folder
that a build script watches, when the full list of names and content hashes under
the folder is the same. These are the folders:

| Crate | Folder |
|---|---|
| `top-app` | `apps/top-app/src/family` |
| `top-families` | `crates/top-families/src/family`, `crates/top-families/src/listed` |
| `top-i18n` | `locales` |
| `top-music` | `firmware/md-sound`, `firmware/ngcd-sound`, `firmware/sms-sound` |
| `top-rcheevos` | `crates/top-rcheevos/vendor/rcheevos` |
| `top-runtime` | `crates/top-runtime/src/family` |
| `top-state` | `schemas` |

If a build script starts to watch another folder (`cargo:rerun-if-changed`), add
the folder to `WATCHED` in that script and to this table. If there is no record of
the cached build, or it is from another compiler, everything compiles.

After the build, the job fails if a selected crate did not recompile after one
of its watched folders changed. Every new build script output is also checked
for watched folders missing from `WATCHED`, including on targeted runs.
