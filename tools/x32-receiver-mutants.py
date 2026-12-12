#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
"""Run B/3 production-source mutants in a private export of the current commit.

No ROMs are used. Target must be a new directory below ~/.cache. Source and
build outputs are deleted on exit; --json retains only source edits/short kill lines.
"""
import argparse
import hashlib
import io
import json
import os
from pathlib import Path
import shutil
import subprocess
import tarfile
import tempfile

INPUT = 'crates/top-core/src/x32/input.rs'
DEVICES = 'crates/top-core/src/x32/devices.rs'
DRIVER = 'crates/top-core/src/x32/driver.rs'
VIDEO = 'crates/top-core/src/x32/video.rs'
PEER = 'every_peer_programming_cause_sweeps_boundary_and_dmac_issuer'
OWNERS = 'all_fm_writers_follow_gain_and_relinquish_table_at_each_cut'
ORDER = 'device_advance_keeps_drain_readiness_first_word_and_fill_in_order'
DRAIN = '    if state.video.drain_edge() == at {\n        state.video.drain();\n    }\n'
MD = '    let md = md_ready(state.video, state.receiver);\n'
FILL = '    if state.video.fill_edge() == at { state.video.finish_fill(); }\n'
MUTANTS = (
    ('inclusive-grid', INPUT, '(at / QUANTUM + 1).saturating_mul(QUANTUM)',
     'at.div_ceil(QUANTUM).saturating_mul(QUANTUM)', OWNERS, 'pending ownership invalid at exclusive grid cut'),
    ('peer-hen-immediate', INPUT, '            c.targets = 1 << (chip ^ 1);',
     '            if kind == ENCODER { self.views[chip ^ 1].irq.access(req, aden); }\n            c.targets = 1 << (chip ^ 1);', PEER, 'peer before grid'),
    ('peer-h-interval-immediate', INPUT, '            c.targets = 1 << (chip ^ 1);',
     '            if kind == INTERVAL { self.views[chip ^ 1].irq.access(req, aden); }\n            c.targets = 1 << (chip ^ 1);', PEER, 'peer before grid'),
    ('peer-pwm-immediate', INPUT, '            self.views[chip].pwm.adopt(programming, at);',
     '            self.views[chip].pwm.adopt(programming, at);\n            self.views[chip ^ 1].pwm.adopt(programming, at);', PEER, 'peer before grid'),
    ('peer-mode-immediate', INPUT, '            self.views[chip].raster.adopt_mode(raster);',
     '            self.views[chip].raster.adopt_mode(raster);\n            self.views[chip ^ 1].raster.adopt_mode(raster);', PEER, 'peer before grid'),
    ('fifo-pop-drives-peer', INPUT, 'out.push(Pin::Dreq(Dreq0, level, 1 << chip));',
     'out.push(Pin::Dreq(Dreq0, level, BOTH));', 'fifo_pops_delay_only_the_other_chip_and_never_replay_obsolete_high', 'FIFO pop reached the other SH before the grid'),
    ('fifo-replays-obsolete-level', INPUT, 'Pin::Dreq(Dreq0, fifo.level(), c.targets)',
     'Pin::Dreq(Dreq0, c.level != 0, c.targets)', 'fifo_pops_delay_only_the_other_chip_and_never_replay_obsolete_high', 'obsolete FIFO high replayed'),
    ('gain-is-immediate', INPUT, '        if side != fm {',
     '        if side != fm || side == fm {', OWNERS, 'authorization view changed inside the cell'),
    ('peer-relinquishes-immediately', INPUT, '        self.push(Change::new(at, OWNERSHIP, u8::from(fm)));',
     '        for p in 0..3 { if p != party(master) { self.ownership[p] = fm; } }\n        self.push(Change::new(at, OWNERSHIP, u8::from(fm)));', OWNERS, 'authorization view changed inside the cell'),
    ('raw-fm-authorizes-access', DEVICES, 'let fm = if GRID {\n            state.receiver.fm(req)\n        } else {\n            map.irq.fm\n        };',
     'let fm = map.irq.fm;', 'raw_fm_cannot_authorize_an_early_access_or_revoke_the_peer_early', 'raw FM authorized an early access'),
    ('omit-gaining-side-hold', INPUT, '        gain\n    }\n    pub fn ownership_write',
     '        gain.filter(|_| false)\n    }\n    pub fn ownership_write', 'gaining_sh_video_stays_open_across_boundary_cut_then_becomes_ready', 'gaining SH access did not hold until adoption'),
    ('omit-local-supersession', INPUT, '            self.discard(kind, 1 << chip);',
     '', 'immediate_programming_supersedes_only_its_view_and_kind', 'older interval undid local programming'),
    ('omit-pwm-supersession', INPUT, '            self.discard(PWM, 1 << chip);',
     '', 'queued_programming_cannot_undo_newer_local_programming', 'older PWM snapshot undid local programming'),
    ('omit-mode-supersession', INPUT, '            self.discard(RASTER, 1 << chip);',
     '', 'queued_programming_cannot_undo_newer_local_programming', 'older raster snapshot undid local programming'),
    ('ignore-slave-pwm-edge', INPUT, 'a.pwm.deadline().min(b.pwm.deadline())',
     'a.pwm.deadline()', 'pwm_edges_follow_each_views_programming_without_retroactive_irq', 'PWM view missed its programmed edge'),
    ('ignore-slave-raster-edge', INPUT, '.min(self.state.views[1].raster.edge(at))',
     '', 'slave_raster_view_can_bound_the_receiver_before_the_master_view', 'slave raster deadline omitted'),
    ('device-phase-immediate', DRIVER, '                if GRID {\n                    self.x\n                        .receiver\n                        .phase_write(window.map_changed.unwrap_or(cursor.saturating_sub(1)), next);',
     '                if GRID {\n                    self.x.video.adopt_phase(next);\n                    self.x\n                        .receiver\n                        .phase_write(window.map_changed.unwrap_or(cursor.saturating_sub(1)), next);',
     'b3_live_md_handovers_and_raster_changes_match_exact_at_ties_cuts_and_reload', 'fixture did not retain an MD phase change'),
    ('adoption-reanchors-phase', VIDEO, 'self.regs.origin = phase.origin;',
     'self.regs.origin = (phase.origin + 1) % (self.lines() * Self::LINE);', 'raster_origin_and_mode_have_independent_supersession', 'adopted phase was reanchored'),
    ('md-readiness-before-drain', DEVICES, DRAIN + MD, MD + DRAIN, ORDER, 'MD readiness preceded buffered drain'),
    ('fill-before-md-readiness', DEVICES, MD, FILL + MD, ORDER, 'MD readiness ran after fill completion'),
    ('fill-before-sh-first-word', DEVICES, MD, MD + FILL, ORDER, 'SH first word ran after fill completion'),
)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--scratch', required=True)
    parser.add_argument('--target', required=True)
    parser.add_argument('--json', required=True)
    parser.add_argument('--only', choices=[m[0] for m in MUTANTS])
    args = parser.parse_args()
    root, target = Path(args.scratch).resolve(), Path(args.target).resolve()
    assert target.is_relative_to(Path.home() / '.cache') and not target.exists()
    root.mkdir(parents=True, exist_ok=True)
    source = subprocess.check_output(['git', 'rev-parse', 'HEAD'], text=True).strip()
    result = {'source_commit': source, 'debug_assertions': True, 'mutants': []}
    archive = subprocess.check_output(['git', 'archive', source])
    target.mkdir(parents=True)
    try:
        with tempfile.TemporaryDirectory(prefix='receiver-mutants-', dir=root) as temporary:
            tree = Path(temporary)
            with tarfile.open(fileobj=io.BytesIO(archive)) as tar:
                tar.extractall(tree, filter='data')
            originals = {path: (tree / path).read_text() for path in (INPUT, DEVICES, DRIVER, VIDEO)}
            env = dict(os.environ, CARGO_TARGET_DIR=str(target), CARGO_BUILD_JOBS='2',
                       CARGO_PROFILE_DEV_DEBUG='0', CARGO_PROFILE_TEST_DEBUG='0',
                       RUST_MIN_STACK='67108864', CARGO_TERM_COLOR='never')
            for name, path, before, after, test, reason in MUTANTS:
                if args.only and args.only != name:
                    continue
                subprocess.run(['df', '-h', '/home'], check=True, stdout=subprocess.DEVNULL)
                pool = subprocess.check_output(['sudo', '-n', 'vdostats', '--human-readable'], text=True)
                if any(int(row.split()[-2].rstrip('%')) > 90 for row in pool.splitlines()[1:] if row.strip()):
                    raise SystemExit('VDO pool exceeds 90%')
                for file, text in originals.items():
                    (tree / file).write_text(text)
                text = originals[path]
                assert text.count(before) == 1, (name, text.count(before))
                changed = text.replace(before, after, 1)
                (tree / path).write_text(changed)
                print(name, flush=True)
                run = subprocess.run(['nice', '-n', '10', 'cargo', 'test', '-p', 'top-core', '--lib',
                                      '--features', 'x32-bench', test, '--', '--nocapture'],
                                     cwd=tree, env=env, text=True, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
                killed = run.returncode != 0 and 'running 1 test' in run.stdout and f'::{test} ... FAILED' in run.stdout and 'test result: FAILED' in run.stdout and reason in run.stdout
                result['mutants'].append({'name': name, 'test': test, 'exit': run.returncode, 'killed': killed,
                    'path': path, 'before': before, 'after': after,
                    'mutated_source_sha256': hashlib.sha256(changed.encode()).hexdigest(),
                    'kill_line': f'{test}: {reason}' if killed else 'targeted fixture/assertion not reached'})
                Path(args.json).write_text(json.dumps(result, indent=2) + '\n')
                if not killed:
                    print(run.stdout[-8000:], flush=True)
                    raise SystemExit(f'{name} survived or failed to compile/run its contract assertion')
    finally:
        shutil.rmtree(target)


if __name__ == '__main__':
    main()
