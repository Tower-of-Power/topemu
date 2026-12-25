# The merge gate

A pull request is ready to merge when the checks of `.github/workflows/ci.yml`
are green on its merge with `main`. GitHub Actions runs them for every pull
request, forks included, on the merge commit of the branch and `main`.
Nobody has to build or test the workspace on their own machine for the gate.

## What runs

| Check | What it proves |
| --- | --- |
| `prepare` | Finds out whether the change needs the jobs that compile, and assembles the open Mega Drive firmware for them. |
| `format, lints and locks` | `cargo fmt`, the architecture and hack-registry lint, translations, the unknowns ledger, spec extracts, generated tables, CPU action revisions and savestate schemas against `main`, and the tests of the tools. |
| `clippy, workspace (Linux)` | `cargo clippy --workspace --all-targets`, warnings denied. |
| `build the tests` | Compiles every test once, with the counters that some tests read. Every test job below runs from this build. It also runs the tests that cargo-nextest cannot list and the documentation tests. |
| `tests n` | The other tests that the change can break, split over one to six shards. `main` and tags run every test. |
| `tests with assembled programs` | The tests that need a program built from `testroms/`: 32X boot, the desktop app without a display, the OpenGL shaders in software. |
| `tests, quarantine (does not block)` | The tests of `tools/ci/quarantine.txt`. |
| `gate` | Fails unless every check above, except the quarantine, passed or had nothing to do. |

`gate` is the check to look at, and the only one to require in a branch rule.
GitHub counts a skipped job as a success, also when it was skipped because the
job before it failed. `gate` tells the two apart.

A pull request is checked on one platform, Linux x86-64. A `v*` tag also runs
the type-check of the other targets, the measurement build of the core and the
tests on Windows and macOS.

The libretro scripts (`tools/libretro-*`) are not part of the gate while that
port is on hold. The unit tests of its crates still run.

## Drafts

A draft runs only `prepare`, `format, lints and locks` and
`clippy, workspace (Linux)`. It has no `gate`: its last check is called
`draft, tests not run`. Open the pull request as a draft, and mark it as ready
when those checks are green. That starts a full run. Going back to a draft does
not stop a run; the next push does.

If a job of a draft fails, that last check is skipped, because it has nothing to
add. The last check of a cancelled run does not start, so the run ends at once
and the next run of the pull request can begin.

Closing or merging a pull request cancels its run.

## Changes to text only

A pull request that changes only Markdown, files under `docs/` or translations
skips the jobs that compile. Their names still report. A text file that Rust
code reads counts as code, and so does `locales/en-US/`: see
`tools/ci/needs-code.sh`.

## Which tests a pull request runs

`tools/ci/affected.py` finds the crate of each changed file. It selects that
crate, every crate built with it, directly or through others, and every crate
that has one of those as a dev-dependency or whose sources name a file in one of
their folders. All of them are compiled; only the selected tests run. The summary
of the run names the crates, what each changed file selected, and how many
tests of each crate ran.

Every test runs when the change touches:

- a `Cargo.toml` or `Cargo.lock`, or a `build.rs`, in any folder;
- any file outside the folders of the crates: `.cargo/`, `.config/`, `.github/`,
  `tools/ci/`, `schemas/`, `locales/`, `testroms/`, `corpus/`, `firmware/` and
  the rest.

A Markdown file outside the crates that no source names selects nothing.

Every 3000 tests get a shard, up to six. The other shards are skipped.
`main` runs every test after the merge, so a test that a pull request did not
select can fail there. Fix the selection as well as the test.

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
job and the quarantine job upload a JUnit file, `results-<job>`, that names every
test that ran, with its result, time and output. To find a test in a run:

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
`tools/ci/quarantine.txt`, with an open issue. It then runs in the job that
does not block. The pull request that fixes the test removes the line. Do not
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

Only a run of `main` saves a build cache. A pull request reads it and cannot
change it. The jobs use no secret and a read-only token.

The cache of the test build grows, because each run adds what it compiled and
nothing removes the older crates. A run of `main` deletes a build above 15 GB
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

After the build, the job fails in two cases: a folder of the table changed and its
crate did not compile, or a build script watches a folder that is not in `WATCHED`.
