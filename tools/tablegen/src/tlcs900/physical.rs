// SPDX-License-Identifier: MPL-2.0
//! Compare the raw extract's byte stream with the emitted program using
//! the engine's physical decisions. Addresses represent alignment classes.
//! Each external beat carries its own symbolic hold, outside the budget.
use super::{Description, Op, PathSpec, Prefix, Program, Result, require, timing};

pub(super) fn contract(d: &Description) -> Result<()> {
    require(
        d.signals
            == serde_json::json!({"default":"retire","repeat":"element","entry":"defer","haltRun":"CLK rising","edge":null})
            && d.counts["k"] == serde_json::json!([0, 4, "floor(effective shift count / 4)"])
            && d.counts["n"][0] == 1
            && d.counts["n"][1] == 65536,
        || "unsupported TLCS sample or count rule".into(),
    )?;
    for (name, total, order) in [
        ("irq", 18, "i6 pushPC pushSR v x i2"),
        ("nmi", 18, "i6 pushPC pushSR v x i2"),
        ("irq8x8", 23, "i1 pushPC pushSR v x i2"),
        ("irq16x8", 22, "i6 pushPC pushSR v x i2"),
        ("irq8x16", 24, "i6 pushPC pushSR v x i2"),
        ("illegal", 19, "i7 pushPC pushSR v x i2"),
        ("haltRun", 2, "idle idle"),
    ] {
        require(
            d.entries
                .get(name)
                .is_some_and(|(t, s)| t == total && s == order),
            || format!("bad {name} entry"),
        )?;
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Event {
    Consume(u8),
    Beat {
        role: &'static str,
        address: u8,
        offset: u8,
        bytes: u8,
        lanes: u8,
        states: u16,
        hold: bool,
    },
    Idle(u16),
    Flush,
    Halt,
}
impl Event {
    fn cost(self) -> u16 {
        match self {
            Self::Beat { states, .. } | Self::Idle(states) => states,
            _ => 0,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Case {
    queued: u8,
    parity: u8,
    wide: bool,
    wait: u8,
    edge_stack: bool,
    edge_vector: bool,
}
impl Case {
    fn width(self, role: &str) -> bool {
        match role {
            "pushPC" | "pushSR" if self.edge_stack => false,
            "v" if self.edge_vector => false,
            _ => self.wide,
        }
    }
    fn quote(self, model: bool) -> (u16, bool) {
        if model {
            let (waits, hold) = timing::waits(self.wait);
            (2 + u16::from(waits), hold)
        } else {
            [(4, false), (3, false), (3, true), (2, false)][usize::from(self.wait)]
        }
    }

    fn classes(edge: &str) -> impl Iterator<Item = Self> {
        (0..=4).flat_map(move |queued| {
            (0..=1).flat_map(move |parity| {
                [false, true].into_iter().flat_map(move |wide| {
                    (0..=3).map(move |wait| Self {
                        queued,
                        parity,
                        wide,
                        wait,
                        edge_stack: edge.starts_with("irq8x"),
                        edge_vector: edge.ends_with("x8"),
                    })
                })
            })
        })
    }
}

struct Trace {
    case: Case,
    events: Vec<Event>,
    pc: u8,
    queue: u8,
    debt: u16,
    consumed: u8,
    sample: Option<usize>,
    excess: u16,
}
impl Trace {
    fn new(case: Case) -> Self {
        Self {
            case,
            events: vec![],
            pc: case.parity,
            queue: case.queued,
            debt: 0,
            consumed: 0,
            sample: None,
            excess: 0,
        }
    }

    // Extract side groups consecutive bytes by bus word. The emitted
    // side walks the engine's bounded transfer loop by remaining length.
    fn transfer(&mut self, role: &'static str, len: u8, model: bool, window_offset: u8) {
        let fetch = matches!(role, "demand" | "refill");
        let base = if fetch {
            self.pc + self.queue
        } else {
            self.case.parity
        };
        let wide = self.case.width(role);
        let mut offset = 0;
        while offset < len {
            let address = base + offset;
            let (bytes, lanes) = if model {
                timing::beat(u32::from(address), len - offset, wide)
            } else {
                let lane = if wide { 1 << (address % 2) } else { 1 };
                if wide && offset + 1 < len && address / 2 == address.div_ceil(2) {
                    (2, 3)
                } else {
                    (1, lane)
                }
            };
            let (states, hold) = self.case.quote(model);
            self.events.push(Event::Beat {
                role,
                address,
                offset: offset + window_offset,
                bytes,
                lanes,
                states,
                hold,
            });
            if fetch {
                self.queue += bytes;
                break;
            }
            offset += bytes;
        }
    }

    fn consume(&mut self, n: u8, lowered: Option<(u8, u8)>) {
        for _ in 0..n {
            if self.queue == 0 {
                self.transfer("demand", 2, lowered.is_some(), 0);
                if self.consumed == 0 {
                    self.excess += self.case.quote(false).0;
                } else {
                    self.debt += self.case.quote(lowered.is_some()).0;
                    // A suffix / inline miss is a candidate until superseded.
                    if lowered.is_some_and(|(prefix, inline)| {
                        timing::candidate(self.consumed, prefix, inline, self.queue)
                    }) {
                        self.sample = Some(self.events.len() - 1);
                    }
                }
            }
            self.events.push(Event::Consume(self.pc));
            self.pc += 1;
            self.queue -= 1;
            self.consumed += 1;
        }
    }

    fn window(&mut self, n: u8, model: bool) {
        let quote = self.case.quote(model).0;
        let mut budget = if model {
            timing::window(n, &mut self.debt)
        } else {
            let paid = self.debt.min(u16::from(n));
            self.excess += self.debt - paid;
            self.debt = 0;
            u16::from(n) - paid
        };
        let initial = self.queue;
        while if model {
            timing::refill(self.queue, budget, quote)
        } else {
            4 - self.queue >= 2 && budget / quote > 0
        } {
            self.transfer("refill", 2, model, self.queue - initial);
            budget -= quote;
        }
        if budget != 0 {
            self.events.push(Event::Idle(budget));
        }
    }

    fn flush(&mut self) {
        self.events.push(Event::Flush);
        self.pc = 16 + self.case.parity;
        self.queue = 0;
    }

    fn extract(&mut self, raw: &str, k: u8) -> Result<()> {
        let mut tokens = raw.split_ascii_whitespace().peekable();
        while let Some(t) = tokens.next() {
            match t {
                "f" => self.consume(1, None),
                "idle" => self.events.push(Event::Idle(1)),
                "x" => self.flush(),
                "halt" => self.events.push(Event::Halt),
                _ if t.starts_with('d') => self.consume(super::number(&t[1..], 5)?, None),
                _ if t.starts_with('i') => {
                    let mut n = super::number(&t[1..], 26)?;
                    if tokens.next_if_eq(&"ik").is_some() {
                        n += k;
                    }
                    self.window(n, false);
                }
                _ => {
                    let (role, len) = match t {
                        "v" => ("v", 4),
                        "vReset" => ("vReset", 3),
                        "rDE" => ("rDE", 2),
                        "rHL" => ("rHL", 2),
                        "pushPC" => ("pushPC", 4),
                        "popPC" => ("popPC", 4),
                        "pushSR" => ("pushSR", 2),
                        "popSR" => ("popSR", 2),
                        _ => {
                            let (role, size) = t.split_at(t.len() - 1);
                            let role = match role {
                                "r" => "r",
                                "w" => "w",
                                "push" => "push",
                                "pop" => "pop",
                                _ => return Err(t.into()),
                            };
                            let len = match size {
                                "B" => 1,
                                "W" => 2,
                                "L" => 4,
                                _ => return Err(t.into()),
                            };
                            (role, len)
                        }
                    };
                    self.transfer(role, len, false, 0);
                }
            }
        }
        Ok(())
    }

    fn lowered(&mut self, p: &Program, prefix: Option<&Prefix>, k: u8, defer: bool) {
        if let Some(prefix) = prefix {
            let layout = Some((prefix.bytes, p.inline));
            self.consume(prefix.bytes, layout);
            if prefix.window > 0 {
                self.window(prefix.window, true);
            }
            self.consume(1 + p.inline, layout);
        }
        for (i, &op) in p.ops.iter().enumerate() {
            let before = self.events.len();
            match op {
                Op::Window(n) => self.window(n, true),
                Op::Shift(n) => self.window(n + k, true),
                Op::Read(n) => self.transfer("r", n, true, 0),
                Op::Write(n) => self.transfer("w", n, true, 0),
                Op::Push(n) => self.transfer("push", n, true, 0),
                Op::Pop(n) => self.transfer("pop", n, true, 0),
                Op::PushPc => self.transfer("pushPC", 4, true, 0),
                Op::PopPc => self.transfer("popPC", 4, true, 0),
                Op::PushSr => self.transfer("pushSR", 2, true, 0),
                Op::PopSr => self.transfer("popSR", 2, true, 0),
                Op::De => self.transfer("rDE", 2, true, 0),
                Op::Hl => self.transfer("rHL", 2, true, 0),
                Op::Vector => self.transfer("v", 4, true, 0),
                Op::Reset => self.transfer("vReset", 3, true, 0),
                Op::Idle => self.events.push(Event::Idle(1)),
                Op::Redirect => self.flush(),
                Op::Halt => self.events.push(Event::Halt),
            }
            if !defer
                && self.events.len() > before
                && self.events.last().is_some_and(|e| e.cost() > 0)
                && timing::final_step(&p.ops, i)
            {
                self.sample = Some(self.events.len() - 1);
            }
        }
    }
}

pub(super) fn check(
    spec: &PathSpec,
    p: &Program,
    prefix: Option<&Prefix>,
    edge: &str,
    defer: bool,
) -> Result<()> {
    let extra = prefix.map_or(0, |p| p.window);
    let raw = format!("{} {}", prefix.map_or("", |p| p.sequence.as_str()), spec.1);
    let mut paths = vec![(raw, prefix)];
    if matches!(edge, "repeat" | "final") {
        paths.push((
            spec.1
                .strip_prefix("f ")
                .ok_or("missing repeat opcode")?
                .to_owned(),
            None,
        ));
    }
    for (raw, prefix) in paths {
        for k in 0..=if raw.contains("ik") { 4 } else { 0 } {
            for case in Case::classes(edge) {
                let mut expected = Trace::new(case);
                expected.extract(&raw, k)?;
                let mut actual = Trace::new(case);
                actual.lowered(p, prefix, k, defer);
                let last = expected
                    .events
                    .iter()
                    .rposition(|e| e.cost() > 0)
                    .ok_or("no progress")?;

                require(
                    actual.events == expected.events
                        && actual.sample == (!defer).then_some(last)
                        && actual.queue == expected.queue
                        && actual.queue <= 4,
                    || {
                        format!(
                            "physical mismatch {raw} {case:?}: {:?} {:?} expected {:?} {last}",
                            actual.events, actual.sample, expected.events
                        )
                    },
                )?;
                // At nominal widths/alignment, compare the cold
                // surcharge separately from the printed warm total.
                if case.wide && case.parity == 0 && case.wait == 3 && !spec.0.is_null() {
                    let total = spec.0.as_u64().unwrap_or(3 + u64::from(k))
                        + u64::from(if prefix.is_some() { extra } else { 0 });
                    let states: u64 = actual.events.iter().map(|e| u64::from(e.cost())).sum();
                    require(
                        states == total + u64::from(expected.excess)
                            && (case.queued != 4 || expected.excess == 0),
                        || {
                            format!(
                                "nominal {raw} costs {states}, expected {total} + {}",
                                expected.excess
                            )
                        },
                    )?;
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_equal_cost_entry_reordering() {
        let path = (18.into(), "i6 pushPC pushSR v x i2".into());
        let mut p = super::super::program(&path, Some("irq")).unwrap();
        check(&path, &p, None, "irq", true).unwrap();
        p.ops.swap(1, 2);
        assert!(check(&path, &p, None, "irq", true).is_err());
    }
}
