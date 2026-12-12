#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
"""Phase-count model of the Mega Drive scheduler loop, for ADR-0009 §14.

It replays the phases of the 68000 and the Z80 through the merged loop of
`crates/top-core/src/md/scheduler.rs` and counts scheduler entries and
change passes. It then replays them under the rules of ADR-0009 revision 3.
It models the two CPU cores and nothing else: no VDP, no hold, no FIFO
wait, no bus request, no reset, no host event and no step budget.

Ticks: a 68000 clock is 21 and a Z80 clock is 45. Timings are the
placeholders main implements: a 68000 cycle of four clocks with its effect
at its end; a Z80 fetch of four clocks with its effect two clocks before
its end; a Z80 read or write with its effect at its end; every Z80 cycle
with its sample one clock before its end.

Policies:
    merged           main at a504b3b
    J2               the private bound; no early start
    J3               the whole rule
    J3K              J3 with the DMA claim floor on every 68000 start
    J3sfonly         J3 on an arbiter whose waiters inhibit (gamma = rho)
    J3underP         J3 with closed starts also held under the private bound
Options: no_own_clip, no_f8, sf_now, and old=True for revision 1's stop
points. They exist to attribute the entries revision 1's model missed.

Usage:
    adr9_entry_model.py table            the tables of §14.3 and §14.4
    adr9_entry_model.py sensitivity      the table of §14.5
    adr9_entry_model.py validate TRACE   compare with a trace of main

The trace. `validate` needs a trace of `md-bench both` with the board's
external refresh off, so that the two programs keep one phase. It was
taken from a scratch build with two prints, which are not in the tree:
at the end of `Runtime::run_master`, for entries whose edge is in
[322159050, 322159050 + 3150000),

    E <master> <at> <bound> <grant> <stop> <now after> ...

and in `Runtime::run`, before a change pass in the same window,

    C edge=<edge>

with every edge relative to 322159050. `validate` reads fields 1, 2 and 6
of an E line. On that trace the model's log is identical at all 64,348
positions.
"""
import sys
from math import inf

M, Z = 21, 45
LEAD_M = 84    # 68000 write: grant to effect
LEAD_Z = 135   # bridged Z80 write: grant to effect
TICKS_PER_SECOND = 3 * 53_693_175


def align(edge, period):
    return edge + (-edge) % period


class Master:
    def __init__(self, i, prog, now, idx, pos, g):
        self.i, self.prog, self.now, self.idx, self.pos, self.g = i, prog, now, idx, pos, g
        self.mode = 'run'     # run | wait (Posted)
        self.rec = None       # None | ('posted',) | ('granted', effect, applied)
        self.end = None       # end of the closed cycle the master is inside
        self.entries = self.cycles = self.posts = self.early = 0

    def op(self):
        return self.prog[self.idx % len(self.prog)]

    def next_op(self, now):
        self.idx += 1
        self.pos, self.now, self.g, self.end = 'start', now, now, None


class Sim:
    def __init__(self, progs, init, policy, target, grid_m=0, opts=()):
        self.m = [Master(i, progs[i], *init[i]) for i in (0, 1)]
        self.policy, self.T, self.at, self.grid_m = policy, target, 0, grid_m
        self.opts = set(opts)
        self.changes = 0
        self.log = []
        self.keep_log = False
        self.release = [0, 0]   # release of the reservation standing on main, sound

    # ---- the loop ------------------------------------------------------
    def source(self, i):
        x = self.m[i]
        return (max(x.now, self.at), x.mode == 'wait')

    def pending(self, i):
        r = self.m[i].rec
        return r[1] if r and r[0] == 'granted' and not r[2] else inf

    def pending_dev(self, i):
        x = self.m[i]
        r = x.rec
        if r and r[0] == 'granted' and not r[2] and x.op()[0] == 'dev':
            return r[1]
        return inf

    def start_frontier(self, i):
        """ADR-0009 §2.1. An internal Z80 cycle counts as `now`."""
        x = self.m[i]
        if x.mode != 'wait' and x.end is not None and 'sf_now' not in self.opts:
            return max(x.end, self.at)
        return max(x.now, self.at)

    def run(self):
        while True:
            src = [self.source(0), self.source(1)]
            first = 1 if (src[1], 1) < (src[0], 0) else 0
            other = first ^ 1
            at, grant = src[first]
            change = min(self.pending(0), self.pending(1))
            edge = min(at, change)
            if edge >= self.T:
                break
            self.at = edge
            if change <= at:
                self.changes += 1
                for x in self.m:
                    r = x.rec
                    if r and r[0] == 'granted' and not r[2] and r[1] == edge:
                        x.rec = ('granted', r[1], True)
                if self.keep_log:
                    self.log.append(('C', edge))
                continue
            own = inf if 'no_own_clip' in self.opts else self.pending(first)
            frontier = min(own, self.pending(other), self.T, src[other][0])
            bound = at + 1 if (at >= frontier or grant) else frontier
            self.enter(first, at, bound, grant, src)

    # ---- one entry -----------------------------------------------------
    def enter(self, i, at, bound, grant, src):
        x = self.m[i]
        x.entries += 1
        self.B = bound                       # the shared bound
        self.src_other = src[i ^ 1][0]
        self.grant = grant
        sf = self.sf_other = self.start_frontier(i ^ 1)
        # The effect horizon of ADR-0008: the Z80's reset floor. Main reads
        # the 68000's source. ADR-0009 reads its start frontier.
        if i == 1:
            base = self.src_other if self.policy == 'merged' else sf
            self.H = min(self.T, base + LEAD_M)
        else:
            self.H = self.T
        if self.policy == 'merged' or grant:
            self.P = bound
        else:
            p = min(self.T, sf + (LEAD_M if i == 1 else LEAD_Z))
            # c1: a granted, unapplied device effect, of either master
            p = min(p, self.pending_dev(i ^ 1), self.pending_dev(i))
            self.P = max(bound, p)
        self.P0 = self.P
        x.mode = 'run'
        steps = 1 if grant else 10 ** 9
        while steps:
            steps -= 1
            if not self.step(x):
                break
        if self.keep_log:
            self.log.append(('E', i, at, x.now))

    # ---- the port ------------------------------------------------------
    def look_ok(self, x, kind, e):
        if kind == 'dev' or e >= self.H or e >= self.T:
            return False
        # R-K12's F8: a Z80 fetch whose effect is on the 68000's clock grid
        if x.i == 1 and kind == 'fetch' and 'no_f8' not in self.opts \
                and (e - self.grid_m) % M == 0:
            return False
        return True

    def inline_ok(self, x, kind, e):
        return kind != 'dev' and e < self.B and e < self.src_other

    def closed(self, x, kind, g, ram):
        """ADR-0009 r3, T1 to T8, for the two CPUs of the Mega Drive."""
        if not self.policy.startswith('J3'):
            return False
        if kind == 'dev' or x.rec is not None or g >= self.T:
            return False
        if 'underP' in self.policy and g >= self.P0:
            return False
        sf = self.sf_other
        if x.i == 1:
            # T5, the reset floor. The gate of the 68000's reach of the
            # sound bus has the same floor.
            return g < sf + LEAD_M
        if not ram and g >= sf + LEAD_Z:               # T3: the boot select
            return False
        if 'K' in self.policy and g >= sf + LEAD_Z:    # T4 (e): the DMA claim
            return False
        if 'sfonly' in self.policy:                    # gamma = rho
            return g < sf
        return g < align(max(sf, self.release[0]), Z)  # T4 (d)

    def cycle(self, x, kind, g, e, result_first, ram=False):
        """Returns 'posted', 'refused', 'done' or 'granted'."""
        posted = x.rec is not None and x.rec[0] == 'posted'
        if g >= self.B and not self.grant:
            if self.policy == 'merged':
                raise AssertionError('main never calls early')
            if posted or not self.closed(x, kind, g, ram):
                return 'refused'
            x.early += 1
        elif not self.grant and g >= self.src_other:
            if not posted:
                x.rec = ('posted',)
                x.posts += 1
            return 'posted'
        x.cycles += 1
        self.release[x.i] = e if x.i == 0 else x.end
        if result_first and (self.inline_ok(x, kind, e) or self.look_ok(x, kind, e)):
            x.rec = None
            return 'done'
        x.rec = ('granted', e, False)
        if kind == 'dev':
            # an effect that is not quiet lowers both bounds to its edge
            self.B = min(self.B, e)
            self.P = min(self.P, e)
        return 'granted'

    def finish(self, x, kind, e):
        r = x.rec
        if r[2]:
            x.rec = None
            return True
        look = self.look_ok(x, kind, e)
        if e >= self.B and not look:
            return False
        if look or self.inline_ok(x, kind, e):
            x.rec = None
            return True
        return False

    # ---- the engines ---------------------------------------------------
    def step(self, x):
        op = x.op()
        return self.step_m(x, op) if x.i == 0 else self.step_z(x, op)

    def start_allowed(self, x, g):
        """A start below the shared bound is due. At or after it main
        returns; ADR-0009 J3 may call for a fresh request."""
        if g < self.B or self.grant:
            return True
        return self.policy != 'merged' and x.rec is None

    def step_m(self, x, op):
        kind = op[0]
        if x.pos == 'start':
            g = x.now
            if kind == 'int':                  # idle clocks: a stop point
                if g >= self.P:
                    return False
                x.next_op(g + op[1] * M)
                return True
            if kind == 'idlefree':             # revision 1: not a stop point
                x.next_op(g + op[1] * M)
                return True
            if len(op) > 2 and op[2] and x.g != -1:
                if g >= self.P:                # the instruction's interrupt sample
                    return False
                x.g = -1
            if not self.start_allowed(x, g):
                return False
            e = g + 4 * M
            res = self.cycle(x, kind, g, e, True, ram=op[1])
            if res == 'refused':
                return False
            if res == 'posted':
                x.mode = 'wait'
                return False
            if res == 'done':
                x.next_op(e)
                return True
            x.pos, x.now, x.end = 'finish', e, e
            return True
        e = x.now
        if not self.finish(x, kind, e):
            return False
        x.next_op(e)
        return True

    def step_z(self, x, op):
        kind, n = op
        if x.pos == 'start':
            g = x.now
            if kind == 'int':                  # an internal cycle: a stop point
                if g >= self.P:
                    return False
                x.g, x.pos, x.now, x.end = g, 'sample', g + (n - 1) * Z, None
                return True
            if kind == 'intfree':              # revision 1: not a stop point
                x.g, x.pos, x.now, x.end = g, 'sample', g + (n - 1) * Z, None
                return True
            if not self.start_allowed(x, g):
                return False
            end = g + n * Z
            fetch = kind == 'fetch'
            e = g + 2 * Z if fetch else end
            x.end = end
            res = self.cycle(x, kind, g, e, fetch)
            if res in ('refused', 'posted'):
                x.end = None
                if res == 'posted':
                    x.mode = 'wait'
                return False
            x.g = g
            if res == 'done' or not fetch:
                x.pos, x.now = 'sample', g + (n - 1) * Z
            else:
                x.pos, x.now = 'finish', e
            return True
        if x.pos == 'sample':
            if x.now >= self.P:
                return False
            end = x.g + n * Z
            if kind in ('int', 'intfree', 'fetch'):
                x.next_op(end)
            else:
                x.pos, x.now = 'finish', end
            return True
        e = x.now
        if not self.finish(x, kind, e):
            return False
        if kind == 'fetch':
            x.pos, x.now = 'sample', x.g + (n - 1) * Z
        else:
            x.next_op(e)
        return True


# ---- workloads -----------------------------------------------------------
def programs(name, old=False):
    """68000 ops are (kind, work RAM?, first cycle of an instruction?)."""
    idle = 'idlefree' if old else 'int'
    zint = 'intfree' if old else 'int'
    dev = 'device' in name
    data = ('dev', True) if dev else ('cyc', True)
    if name.startswith('both'):
        # BRA.S, then ADDQ.W #1,$FF0000, then the two idle clocks of BRA.S
        m = [('cyc', False, True), ('cyc', False),
             ('cyc', False, True), ('cyc', False), ('cyc', True), ('cyc', False),
             data, (idle, 2)]
    else:
        # gaps: eight idle clocks in seven cycles
        m = [('cyc', False, True), ('cyc', False), (idle, 2), ('cyc', True), ('cyc', False),
             (idle, 2), data, (idle, 2), ('cyc', False, True), ('cyc', False), (idle, 2)]
    # INC (HL) / JR: fetch, read, write, fetch, operand, five internal clocks
    z = [('fetch', 4), ('mem', 4), ('dev', 3) if dev else ('mem', 3),
         ('fetch', 4), ('mem', 3), (zint, 5)]
    return m, z


def run(name, policy, seconds, shift=0, opts=(), old=False):
    m, z = programs(name, old)
    target = int(seconds * TICKS_PER_SECOND)
    init = ((shift * M, 0, 'start', shift * M), (0, 0, 'start', 0))
    sim = Sim((m, z), init, policy, target, opts=opts)
    sim.run()
    return sim


def rate(name, policy, opts=(), old=False, seconds=0.01):
    """Millions per emulated second, the mean over the fifteen phases the
    two clocks can have: (entries 68000, entries Z80, change passes,
    cycles 68000, cycles Z80, early starts)."""
    tot = [0.0] * 6
    for shift in range(15):
        s = run(name, policy, seconds, shift, opts, old)
        k = 1e6 * seconds
        vals = (s.m[0].entries / k, s.m[1].entries / k, s.changes / k,
                s.m[0].cycles / k, s.m[1].cycles / k, (s.m[0].early + s.m[1].early) / k)
        tot = [a + b / 15 for a, b in zip(tot, vals)]
    return tot


WORKLOADS = ('both', 'both device', 'gaps', 'gaps device')


def table():
    print('merged loop, millions of entries per emulated second')
    for name in WORKLOADS:
        r = rate(name, 'merged')
        r1 = rate(name, 'merged', ('no_own_clip', 'no_f8'), old=True)
        clip = rate(name, 'merged', ('no_f8',), old=True)
        stops = rate(name, 'merged', ('no_own_clip', 'no_f8'))
        both = rate(name, 'merged', ('no_f8',))
        print(f'  {name:12s} main {r[0]:.3f} + {r[1]:.3f} = {r[0] + r[1]:.3f}, '
              f'change passes {r[2]:.3f}, cycles {r[3]:.3f} / {r[4]:.3f} | '
              f'revision 1 {r1[0] + r1[1]:.3f} | + own-effect clip {clip[0] + clip[1]:.3f} | '
              f'+ bus-free stop points {stops[0] + stops[1]:.3f} | + both {both[0] + both[1]:.3f}',
              flush=True)
    print('by policy: entries (against merged), change passes, early starts')
    for name in WORKLOADS:
        base = None
        out = []
        for pol, opts in (('merged', ()), ('J2', ()), ('J3', ()), ('J3K', ()), ('J3sfonly', ()),
                          ('J3underP', ()), ('J3', ('sf_now',))):
            r = rate(name, pol, opts)
            tot = r[0] + r[1]
            base = base or (tot, r[2])
            passes = 100 * ((tot + r[2]) / (base[0] + base[1]) - 1)
            out.append(f'{pol}{"/sf_now" if opts else ""} {tot:.2f} ({100 * (tot / base[0] - 1):+.0f}%, '
                       f'passes {passes:+.0f}%) ch {r[2]:.2f} es {r[5]:.2f}')
        print(f'  {name:12s} ' + ' | '.join(out), flush=True)


def sensitivity():
    """Each row against the merged loop at the same leads."""
    global LEAD_M, LEAD_Z
    try:
        for name in ('both device', 'gaps device'):
            for LEAD_M, LEAD_Z in ((84, 135), (63, 135), (42, 135), (21, 45)):
                base = rate(name, 'merged')
                bt = base[0] + base[1]
                cols = [f'merged {bt:.2f}']
                for pol in ('J2', 'J3K', 'J3Ksfonly'):
                    r = rate(name, pol)
                    cols.append(f'{pol} {100 * ((r[0] + r[1]) / bt - 1):+.0f}%')
                print(f'{name} leads {LEAD_M}/{LEAD_Z}: ' + '  '.join(cols), flush=True)
    finally:
        LEAD_M, LEAD_Z = 84, 135


def validate(path):
    # The refresh-off trace starts with the Z80 at the sample of the INC
    # fetch and the 68000 at its third cycle, at 60. The 68000's clock grid
    # is 18 mod 21 in the trace's relative edges.
    m, z = programs('both')
    target = 3_150_000
    sim = Sim((m, z), ((60, 2, 'start', 60), (0, 0, 'sample', -135)), 'merged', target, grid_m=18)
    sim.m[1].end = 45
    sim.keep_log = True
    sim.run()
    ref = []
    for line in open(path):
        f = line.split()
        if f[0] == 'C':
            ref.append(('C', int(f[1].split('=')[1])))
        else:
            ref.append(('E', int(f[1]), int(f[2]), int(f[6])))
    same = 0
    for a, b in zip(sim.log, ref):
        if a != b:
            break
        same += 1
    print(f'model {len(sim.log)} records, trace {len(ref)}, identical prefix {same}')
    sec = target / TICKS_PER_SECOND
    print(f'model entries per emulated second: 68000 {sim.m[0].entries / sec / 1e6:.3f} M, '
          f'Z80 {sim.m[1].entries / sec / 1e6:.3f} M, change passes {sim.changes / sec / 1e6:.3f} M')
    return same == len(ref) == len(sim.log)


if __name__ == '__main__':
    cmd = sys.argv[1] if len(sys.argv) > 1 else 'table'
    if cmd == 'table':
        table()
    elif cmd == 'sensitivity':
        sensitivity()
    elif cmd == 'validate' and len(sys.argv) == 3:
        sys.exit(0 if validate(sys.argv[2]) else 1)
    else:
        sys.exit(__doc__)
