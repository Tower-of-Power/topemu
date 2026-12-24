#!/usr/bin/env bash
# SPDX-License-Identifier: MPL-2.0
# Local checks for development and release builds.
# Changed mode gates a PR merged with current main. Full mode gates main.
#
# Usage: tools/local-gate.sh [--full | --changed [<ref>]] [--list]
#                           [--base <rev>] [--skip-targets]
#   --full          run the release Linux gate (the default)
#   --changed       select steps from the committed diff since the merge base
#                   with <ref> (default: origin/main)
#   --list          print the selected steps without executing them
#   --base          trusted revision for the lock checks
#                   (default: merge base with the comparison ref or origin/main)
#   --skip-targets  skip the ten-target `cargo check` (for quick re-runs only;
#                   also skips desktop cross-checks, invalid for merge)
# Environment:
#   TOP_X32_SDK      prefix holding Binutils 2.44 for m68k-elf and sh-elf
#                    (default ~/.local/opt/top-x32-binutils-2.44; build it with
#                    tools/build-x32-binutils.sh)
#   CARGO_TARGET_DIR default: a fresh directory under ~/.cache/top-local-gate,
#                    deleted when the gate exits. Give concurrent worktrees
#                    distinct target directories and allow room for a full build.
#                    An explicit CARGO_TARGET_DIR is used as given and kept.
# Debug builds use CARGO_PROFILE_DEV_DEBUG=0 to keep the cache small.
set -uo pipefail
root=$(git rev-parse --show-toplevel) && cd "$root" || exit 2

base=""
mode=""
compare=""
merge_base=""
list=0
targets=1
while (($#)); do
    case "$1" in
        --full|--changed)
            if [[ -n $mode ]]; then echo "choose one gate mode" >&2; exit 2; fi
            mode=$1
            shift
            if [[ $mode == --changed && ${1:-} && $1 != -* ]]; then
                compare=$1
                shift
            fi
            ;;
        --base)
            if [[ -z ${2:-} || $2 == -* ]]; then echo "--base needs a revision" >&2; exit 2; fi
            base=$2
            shift 2
            ;;
        --list) list=1; shift ;;
        --skip-targets) targets=0; shift ;;
        *) echo "unknown argument: $1" >&2; exit 2 ;;
    esac
done
if [[ -z $compare && ( $mode == --changed || -z $base ) ]]; then
    git fetch -q origin main 2>/dev/null || true
fi
if [[ $mode == --changed || -z $base ]]; then
    compare=${compare:-origin/main}
    compare_sha=$(git rev-parse --verify --end-of-options "$compare^{commit}") || exit 2
    merge_base=$(git merge-base HEAD "$compare_sha") || exit 2
    base=${base:-$merge_base}
fi
base=$(git rev-parse --verify --end-of-options "$base^{commit}") || exit 2

scratch=$(mktemp -d "${TMPDIR:-/tmp}/top-local-gate.XXXXXX") || exit 2
owned_target=""
trap 'rm -rf "$scratch" ${owned_target:+"$owned_target"}' EXIT

declare -A reasons=()
full_reason=""
docs_only=1

mark() {
    local path=$1 group
    shift
    for group in "$@"; do
        # One example path per group keeps plans readable for large PRs.
        reasons[$group]=${reasons[$group]:-"changed $path"}
    done
}

select_changed() {
    local path
    # Treat a rename as deletion plus addition so both paths select checks.
    git diff --name-only --no-renames -z "$merge_base" HEAD -- >"$scratch/paths" || return 2
    if [[ ! -s $scratch/paths ]]; then
        docs_only=0
    fi
    while IFS= read -r -d '' path; do
        case "$path" in
            docs/hacks/REGISTRY.toml) ;;
            docs/*|README.md|CONTRIBUTING.md|corpus/README.md)
                mark "$path" docs
                [[ $path != docs/specs/* ]] || mark "$path" specs
                [[ $path != docs/unknowns/* ]] || mark "$path" unknowns
                continue
                ;;
        esac
        docs_only=0
        # A crate manifest affects both dependencies and the owning component.
        case "$path" in
            Cargo.toml|*/Cargo.toml|Cargo.lock|*/Cargo.lock|NOTICE|LICENSE)
                mark "$path" dependencies
                ;;
        esac
        case "$path" in
            */options.rs|*/hack_registry.rs) mark "$path" libretro ;;
        esac
        case "$path" in
            crates/top-core/*|crates/top-bus/*|crates/top-time/*|*/scheduler/*|*/scheduler.rs|*/bus.rs)
                full_reason="shared emulation code changed: $path"
                return
                ;;
            crates/top-ui/*|apps/top-app/*|crates/top-platform-sdl/*|crates/top-runtime/*|tools/frontend-mf1.sh)
                mark "$path" desktop
                [[ $path != crates/top-runtime/src/session.rs ]] || mark "$path" libretro
                ;;
            crates/top-libretro*/*|crates/top-session/*|crates/top-host-api/*|tools/libretro-fixtures.py|tools/libretro-loopback.sh)
                mark "$path" libretro
                [[ $path != crates/top-session/* && $path != crates/top-host-api/* ]] || mark "$path" wasm
                ;;
            docs/hacks/REGISTRY.toml) mark "$path" libretro arch ;;
            crates/top-gfx*/*) mark "$path" shaders desktop ;;
            shaders/*|crates/top-shader/*|tools/shader-corpus.sh) mark "$path" shaders ;;
            crates/top-m68000/*|corpus/singlestep/m68000.*) mark "$path" m68000 cpu ;;
            crates/top-z80/*|corpus/singlestep/z80.*) mark "$path" z80 cpu ;;
            crates/top-sh7604/*) mark "$path" sh2 cpu ;;
            crates/top-vdp/*) mark "$path" vdp ;;
            crates/top-psg/*|corpus/oracles/psg.sha256|corpus/oracles/scripts/psg/*) mark "$path" psg ;;
            crates/top-opn2/*|corpus/oracles/opn2.sha256|corpus/oracles/scripts/opn2/*) mark "$path" opn2 ;;
            tools/local-gate.sh) mark "$path" gate_script ;;
            tools/arch_lint.py|tools/arch_lint.d/*|tools/unknowns_index.py) mark "$path" arch tools_tests ;;
            tools/tests/*) mark "$path" tools_tests ;;
            tools/check-targets.txt) mark "$path" dependencies ;;
            # A manifest matches this row only at the root. Another crate's
            # manifest falls through to the full gate, as its sources do.
            Cargo.toml|Cargo.lock|NOTICE|LICENSE|*/options.rs|*/hack_registry.rs) ;;
            *)
                full_reason="unmapped path changed: $path"
                return
                ;;
        esac
    done < "$scratch/paths"
    if ((!docs_only)); then
        reasons[rust]="baseline for the changed gate"
    fi
}

if [[ $mode == --changed ]]; then
    if ((!list)); then
        status=$(git status --porcelain) || exit 2
        if [[ -n $status ]]; then
            echo "changed gate requires a clean checkout of the commit being tested" >&2
            exit 2
        fi
    fi
    select_changed || exit 2
    echo "changed gate against $compare ($(git rev-parse --short "$merge_base"))"
else
    full_reason="full gate requested"
fi

sdk=${TOP_X32_SDK:-$HOME/.local/opt/top-x32-binutils-2.44}
export CARGO_PROFILE_DEV_DEBUG=${CARGO_PROFILE_DEV_DEBUG:-0}
if ((!list)) && [[ $mode != --changed || $docs_only == 0 ]]; then
    if [[ $mode == --changed && ! ${RUSTC_WRAPPER+x} ]] && command -v sccache >/dev/null; then
        export RUSTC_WRAPPER=sccache
    fi
    if [[ -z ${CARGO_TARGET_DIR:-} ]]; then
        mkdir -p "$HOME/.cache/top-local-gate" || exit 2
        owned_target=$(mktemp -d "$HOME/.cache/top-local-gate/run.XXXXXX") || exit 2
        export CARGO_TARGET_DIR=$owned_target
    fi
fi

failed=()
step() {
    local name=$1; shift
    local start=$SECONDS
    if "$@" >"$scratch/step.log" 2>&1; then
        printf 'PASS  %-58s %4ss\n' "$name" $((SECONDS - start))
    else
        printf 'FAIL  %-58s %4ss\n' "$name" $((SECONDS - start))
        tail -40 "$scratch/step.log" | sed 's/^/      | /'
        failed+=("$name")
    fi
}

gate_step() {
    local group=$1 reason=""
    shift
    if [[ $group == +* ]]; then
        # Changed-mode-only check. A full fallback uses the original suite.
        [[ -z $full_reason ]] || return 0
        reason=${reasons[${group#+}]:-}
    else
        local candidate
        for candidate in $group; do
            reason=${full_reason:-${reasons[$candidate]:-}}
            [[ -z $reason ]] || break
        done
    fi
    [[ -n $reason ]] || return 0
    if [[ $mode == --changed ]] || ((list)); then
        printf 'SELECT  %s (%s)\n' "$1" "$reason"
    fi
    ((list)) || step "$@"
}

x32_gates() {
    [[ -x "$sdk/bin/sh-elf-as" ]] || { echo "no Binutils 2.44 in $sdk; run tools/build-x32-binutils.sh"; return 1; }
    export PATH="$sdk/bin:$PATH"
    export TOP_X32_FIXTURE_DIR="$scratch/x32-fixture"
    tools/test-compressed-dwarf.sh &&
    testroms/x32/build.sh "$TOP_X32_FIXTURE_DIR" &&
    cargo test --locked -p top-core --lib boot_comm -- --ignored &&
    cargo clippy --locked -p top-run --all-targets --features serial-measurement -- -D warnings &&
    cargo test --locked -p top-core --features serial-measurement --lib measured -- --include-ignored &&
    cargo test --locked -p top-run --features serial-measurement &&
    cargo test --locked -p top-run --features serial-measurement boot_comm_measurements -- --ignored
}

mcd_gate() {
    export TOP_MCD_FIXTURE_DIR="$scratch/mcd-fixture"
    testroms/mcd/build.sh "$TOP_MCD_FIXTURE_DIR" &&
    cargo test --locked -p top-core --lib mcd:: -- --include-ignored &&
    # The CDC strobe/wait/effect and stream counters are asserted only with
    # serial measurement. The warmed cost row is a manual host measurement.
    cargo test --locked -p top-core --features serial-measurement --lib mcd:: -- \
        --include-ignored --skip cost_per_emulated_second
}

tables() {
    python3 tools/spec_extract_check.py &&
    python3 tools/extract_vs_vectors.py --skip-absent &&
    cargo run --locked -q -p tablegen &&
    git diff --exit-code -- crates/top-m68000/src/tables.rs crates/top-z80/src/tables.rs \
        crates/top-sh7604/src/revision.rs schemas/ actions.lock continuations.lock
}

locks() {
    git show "$base:actions.lock" | cargo run --locked -q -p tablegen -- --check --base-actions &&
    python3 tools/check_schema_history.py --base "$base"
}

target_checks() {
    local exclusions=() crate target
    for crate in top-gfx-sdl top-gfx-gl top-shader top-platform-sdl top-app; do
        if [[ -f "crates/$crate/Cargo.toml" || -f "apps/$crate/Cargo.toml" ]]; then
            exclusions+=(--exclude "$crate")
        fi
    done
    while read -r target; do
        [[ -n $target ]] || continue
        rustup target add "$target" >/dev/null 2>&1
        local -a target_exclusions=("${exclusions[@]}")
        if [[ $target == wasm32-unknown-unknown ]]; then
            target_exclusions+=(--exclude top-content --exclude top-run)
        fi
        tools/check-cargo-target.sh "$target" --workspace "${target_exclusions[@]}" || return 1
    done < tools/check-targets.txt
}

# The desktop app outside Linux, type-checked without linking SDL: the
# ten-target check excludes the SDL crates, and a Linux-only item left
# unused there broke the macOS build under -D warnings (review of reference 337).
# The override stands in for SDL3's link metadata, which only a native
# build of SDL provides.
desktop_targets() {
    local target
    for target in aarch64-apple-darwin x86_64-pc-windows-msvc; do
        rustup target add "$target" >/dev/null 2>&1
        # glslang and SPIRV-Cross provide Rust declarations without their
        # native C++ libraries in docs.rs mode. This step only type-checks.
        local -a check_env=() shader_flags=()
        if [[ $target == aarch64-apple-darwin ]]; then
            check_env=(DOCS_RS=1)
            shader_flags=(-p top-shader --features top-shader/portable-hash)
        fi
        env "${check_env[@]}" tools/check-cargo-target.sh "$target" -p top-app "${shader_flags[@]}" --bin topemu \
            --config "target.$target.SDL3.rustc-link-lib=[]" \
            --config "target.$target.SDL3.rustc-cfg=['feature=\"assert-level-debug\"']" || return 1
    done
}

bare_wasm() {
    local packages=(-p top-host-api -p top-test-pattern) crate
    for crate in top-probe top-session; do
        [[ -f "crates/$crate/Cargo.toml" ]] && packages+=(-p "$crate")
    done
    cargo build --locked --target wasm32-unknown-unknown "${packages[@]}"
}

echo "local gate on $(git rev-parse --short HEAD), lock base $(git rev-parse --short "$base")"
gate_step rust "fmt"                                     cargo fmt --all -- --check
gate_step rust "clippy --workspace --all-targets"        cargo clippy --workspace --all-targets -- -D warnings
gate_step full "test --workspace"                        cargo test --workspace
gate_step +desktop "top-ui and top-app tests"            cargo test --locked -p top-ui -p top-app
gate_step +m68000 "top-m68000 tests"                     cargo test --locked -p top-m68000
gate_step +m68000 "68000 bus vectors"                    cargo test --locked -p top-vectors --test m68000
gate_step +z80 "top-z80 tests"                           cargo test --locked -p top-z80
gate_step +sh2 "top-sh7604 and SH-2 lockstep tests"      cargo test --locked -p top-sh7604 -p top-sh2-lockstep
gate_step +vdp "top-vdp tests"                           cargo test --locked -p top-vdp
gate_step +psg "top-psg tests"                           cargo test --locked -p top-psg
gate_step +psg "PSG oracle vectors"                      cargo test --locked -p top-vectors --test psg_oracle
gate_step +opn2 "top-opn2 tests"                         cargo test --locked -p top-opn2
gate_step +opn2 "OPN2 oracle vectors"                    cargo test --locked -p top-vectors --test opn2_oracle
gate_step full "live 32X boot and crossing gates"        x32_gates
gate_step full "Mega CD Sub and gate-array crossings"    mcd_gate
gate_step desktop "M-F1 native headless app"             tools/frontend-mf1.sh
gate_step shaders "F18 OpenGL shader corpus on llvmpipe" tools/shader-corpus.sh
gate_step "m68000 vdp" "VDP span + 68000 phase coverage"  cargo test --locked -p top-core --features span-coverage,m68000-fold-coverage --test cartridge_machine deferred_dots_match_one_edge_per_dot
gate_step psg "PSG span coverage"                        cargo test --locked -p top-core --features psg-coverage --test cartridge_machine psg_noise_sources_match_exact_with_sinks
gate_step opn2 "OPN2 slot coverage"                      cargo test --locked -p top-core --features opn2-coverage --test cartridge_machine opn2_paths_match_exact_with_sinks
gate_step sh2 "SH-2 fold coverage"                       cargo test --locked -p top-sh7604 --features fold-coverage --test fold
gate_step "+cpu" "CPU file vectors"                      cargo test --locked -p top-vectors --test file_cpu
gate_step "+cpu" "MD cartridge machine tests"            cargo test --locked -p top-core --test cartridge_machine
gate_step cpu "spec extracts + regenerated tables"       tables
gate_step cpu "CPU action revisions vs trusted base"     locks
gate_step libretro "libretro C ABI + host fixtures"      python3 tools/libretro-fixtures.py
gate_step libretro "libretro L1 loop-back"                tools/libretro-loopback.sh
gate_step libretro "clippy, libretro loop-back feature"  cargo clippy --locked -p top-libretro --all-targets --features loopback -- -D warnings
gate_step "dependencies arch" "architecture + hack-registry lint" python3 tools/arch_lint.py
gate_step tools_tests "tools tests"                      python3 -B -m unittest discover -s tools/tests
if ((targets)); then
    gate_step dependencies "cargo check, all ten targets" target_checks
    gate_step "desktop dependencies" "desktop app for macOS ARM64 and Windows" desktop_targets
fi
gate_step wasm "pure frontend crates for bare Wasm"      bare_wasm
gate_step +docs "documentation diff"                    git diff --check "$merge_base" HEAD --
gate_step +specs "spec extracts"                         python3 tools/spec_extract_check.py
gate_step unknowns "unknowns ledger"                     python3 tools/unknowns_index.py --check
gate_step +gate_script "local gate Bash syntax"          bash -n tools/local-gate.sh

((!list)) || exit 0

if ((${#failed[@]})); then
    echo "LOCAL GATE FAILED on $(git rev-parse --short HEAD): ${failed[*]}"
    exit 1
fi
echo "LOCAL GATE PASSED on $(git rev-parse HEAD)$( ((targets)) || echo ' (targets skipped: not valid for merge)')"
