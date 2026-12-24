// SPDX-License-Identifier: MPL-2.0
//! The times of the SCC68070 (P6 and P7 of
//! `docs/research/cdi/m68000-68070-profile.md` §3). The manual gives one total
//! for each instruction, so where the internal clocks fall is a choice
//! (U-4601). The total is not: it is the transcribed row, or the form is in the
//! list of those that run long.
//!
//! A bus cycle has 4 clocks and a value of its own on top. An idle has only its
//! value, which can be 0.
use std::collections::BTreeMap;

use crate::graph::{Graph, Node};
use crate::model::{Form, Kind, Result, require};

/// Clocks of an external bus cycle without waits.
const BUS: i32 = 4;
/// Clocks of a pin edge, of the pause inside `TAS` and of the entry to `STOP`.
const FIXED: i32 = 2;
/// The manual prints the reset exception up to the first fetch. Two fetches
/// follow here.
const RESET_FETCHES: i32 = 2 * BUS;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Row {
    clocks: i32,
    per_n: i32,
    /// Clocks to add to the operand time, if the operand time is added.
    operand: Option<i32>,
}

/// Table, instruction, size and form of a row, as printed.
type Key = (String, String, String);

pub struct Clocks {
    rows: BTreeMap<Key, Row>,
    /// Operand size and mode as printed: total and bus cycles.
    operands: BTreeMap<(String, String), (i32, i32)>,
}

/// A path whose bus cycles alone take longer than its printed total.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct Long {
    pub form: String,
    pub path: String,
    pub printed: i32,
    pub taken: i32,
}

fn mode(name: &str) -> Result<&'static str> {
    Ok(match name {
        "Dn" | "An" => "Rn",
        "ind" | "Ind" => "(An)",
        "post" | "Post" => "(An)+",
        "pre" | "Pre" => "-(An)",
        "disp" | "Disp" => "d(An)",
        "idx" | "Idx" => "d(An,Xi)",
        "absW" | "AbsW" => "xxx.S",
        "absL" | "AbsL" | "AbsLInterleaved" => "xxx.L",
        "pcDisp" | "PcDisp" => "d(PC)",
        "pcIdx" | "PcIdx" => "d(PC,Xi)",
        "imm" | "Imm" => "#xxx",
        _ => return Err(format!("no printed name for the mode {name}")),
    })
}

impl Clocks {
    pub fn parse(source: &str) -> Result<Self> {
        let mut found = Self {
            rows: BTreeMap::new(),
            operands: BTreeMap::new(),
        };
        let rows = source
            .lines()
            .filter(|line| !line.is_empty() && !line.starts_with('#'));
        for line in rows.skip(1) {
            let cols: Vec<_> = line.split('\t').collect();
            let [
                table,
                instr,
                size,
                form,
                clocks,
                per_n,
                reads,
                _,
                operand,
                note,
            ] = cols[..]
            else {
                return Err(format!("clock table: bad row {line:?}"));
            };
            let number = |text: &str| {
                text.parse::<i32>()
                    .map_err(|error| format!("clock table: {line:?}: {error}"))
            };
            let clocks = number(clocks)?;
            if table == "11" {
                found
                    .operands
                    .insert((size.into(), form.into()), (clocks, number(reads)?));
                continue;
            }
            let operand = match operand {
                "-" => None,
                "ea" => Some(0),
                "ea-4" => Some(-4),
                "ea-8" => Some(-8),
                // NBCD. Without the operand time, NBCD (An) would have 10
                // clocks for three bus cycles, and every other entry that reads
                // and writes its operand adds the time in full (U-4603).
                "-4" if instr == "NBCD" && note == "N5" => Some(0),
                other => return Err(format!("clock table: operand time {other:?} in {line:?}")),
            };
            let row = Row {
                clocks,
                per_n: number(per_n)?,
                operand,
            };
            let key = (instr.to_owned(), size.to_owned(), form.to_owned());
            require(found.rows.insert(key, row).is_none(), || {
                format!("clock table: two rows for {line:?}")
            })?;
        }
        Ok(found)
    }

    fn operand(&self, size: &str, mode: &str) -> Result<(i32, i32)> {
        let size = if size == "L" { "L" } else { "BW" };
        self.operands
            .get(&(size.to_owned(), mode.to_owned()))
            .copied()
            .ok_or_else(|| format!("clock table: no operand time for {size} {mode}"))
    }

    /// Clocks of an operand mode that are not bus cycles.
    fn address(&self, mode: &str) -> Result<i32> {
        let (clocks, cycles) = self.operand("BW", mode)?;
        Ok(clocks - BUS * cycles)
    }

    fn row(&self, instr: &str, size: &str, form: &str) -> Result<Row> {
        sizes(size)
            .into_iter()
            .find_map(|size| self.rows.get(&(instr.into(), size.into(), form.into())))
            .copied()
            .ok_or_else(|| format!("clock table: no row for {instr} {size} {form}"))
    }

    /// The printed time of one path: fixed clocks, and clocks for each round of
    /// its counted loop.
    pub fn printed(&self, form: &Form, path: &str) -> Result<(i32, i32)> {
        let (instr, operands, extra) = row_of(form, path)?;
        let row = self.row(&instr, &form.size, &operands)?;
        let operand = match (row.operand, form.ea.as_deref()) {
            (Some(delta), Some(ea)) => self.operand(&form.size, mode(ea)?)?.0 + delta,
            _ => 0,
        };
        Ok((row.clocks + operand + extra, row.per_n))
    }

    /// Set the clocks of a shared operand segment. Those that are not bus
    /// cycles are its idle, or are spent in the operand access, or in the last
    /// extension word if the access is not in the segment.
    pub fn segment(&self, name: &str, graph: &mut Graph) -> Result<()> {
        let stem = ["Read", "Write", "Address"]
            .iter()
            .find_map(|prefix| name.strip_prefix(prefix))
            .ok_or_else(|| format!("no mode in the segment name {name}"))?;
        let stem = if name.starts_with("Read") {
            &stem[..stem.len() - 1]
        } else {
            stem
        };
        let address = self.address(mode(stem)?)?;
        let place = |test: fn(Kind) -> bool| graph.nodes.iter().position(|n| test(n.op.kind));
        let index = place(|kind| kind == Kind::Idle)
            .or_else(|| place(is_access))
            .unwrap_or(graph.nodes.len() - 1);
        graph.nodes[index].clocks = narrow(address)?;
        Ok(())
    }

    /// Set the clocks of a form's own micro-operations, so that every path with
    /// its operand segments has the printed total. The paths that cannot are
    /// returned.
    pub fn form(&self, form: &Form, graph: &mut Graph, operands: &[&Graph]) -> Result<Vec<Long>> {
        let segments: i32 = operands.iter().flat_map(|g| &g.nodes).map(taken).sum();
        let mut paths = Vec::new();
        for path in form.paths.keys() {
            paths.push((graph.route(path)?, path));
        }
        paths.retain(|(route, _)| !route.is_empty());
        let mut frozen = vec![false; graph.nodes.len()];
        self.embedded_operand(form, graph, &paths, &mut frozen)?;
        // A short path has the fewest places for its clocks, so it goes first.
        paths.sort_by_key(|(route, path)| (route.len(), *path));
        let mut long = Vec::new();
        for (done, (route, path)) in paths.iter().enumerate() {
            let (total, per_round) = self.printed(form, path)?;
            rounds(graph, route, per_round, &mut frozen)
                .map_err(|e| format!("path {path}: {e}"))?;
            let steps: Vec<_> = route.iter().filter(|s| !s.1).map(|s| s.0).collect();
            let own: i32 = steps.iter().map(|&i| taken(&graph.nodes[i])).sum();
            let mut rest = total - segments - own;
            if rest < 0 {
                long.push(Long {
                    form: form.name.clone(),
                    path: (*path).clone(),
                    printed: total,
                    taken: total - rest,
                });
                rest = 0;
            }
            // Every idle that is still open keeps the MC68000's 2 clocks.
            for &i in &steps {
                if graph.nodes[i].op.kind == Kind::Idle && !frozen[i] {
                    let clocks = rest.min(FIXED);
                    graph.nodes[i].clocks = narrow(clocks)?;
                    rest -= clocks;
                }
            }
            if rest > 0 {
                let later = &paths[done + 1..];
                let shared = |i: usize| {
                    later
                        .iter()
                        .any(|(route, _)| route.iter().any(|s| s.0 == i))
                };
                let idle = |i: usize| graph.nodes[i].op.kind == Kind::Idle;
                let fetch = |i: usize| is_fetch(graph.nodes[i].op.kind);
                let open = |test: &dyn Fn(usize) -> bool| {
                    steps.iter().rev().copied().find(|&i| !frozen[i] && test(i))
                };
                // The last idle, else the last fetch.
                let sink = open(&|i| !shared(i) && idle(i))
                    .or_else(|| open(&|i| !shared(i) && fetch(i)))
                    .or_else(|| open(&|i| !shared(i)))
                    .or_else(|| open(&idle))
                    .or_else(|| open(&|_| true))
                    .ok_or_else(|| format!("path {path}: no place for {rest} clocks"))?;
                let node = &mut graph.nodes[sink];
                node.clocks = narrow(i32::from(node.clocks) + rest)?;
            }
            for &i in &steps {
                frozen[i] = true;
            }
        }
        Ok(long)
    }

    /// The address clocks of an operand that the form reads itself, spent like
    /// those of a segment.
    fn embedded_operand(
        &self,
        form: &Form,
        graph: &mut Graph,
        paths: &[(Vec<(usize, bool)>, &String)],
        frozen: &mut [bool],
    ) -> Result<()> {
        let (None, Some(ea), [(route, path)]) = (&form.source, &form.ea, paths) else {
            return Ok(());
        };
        let (instr, operands, _) = row_of(form, path)?;
        if self.row(&instr, &form.size, &operands)?.operand.is_none() {
            return Ok(());
        }
        let clocks = self.address(mode(ea)?)?;
        let kind = |at: &usize| graph.nodes[route[*at].0].op.kind;
        let Some(access) = (0..route.len()).find(|at| is_access(kind(at))) else {
            return Ok(());
        };
        let idle = (0..access).find(|at| kind(at) == Kind::Idle);
        let index = route[idle.unwrap_or(access)].0;
        graph.nodes[index].clocks = narrow(clocks)?;
        frozen[index] = true;
        Ok(())
    }

    /// Whether every row but the operand times is the time of a path.
    #[cfg(test)]
    pub fn unused<'a>(&self, forms: impl IntoIterator<Item = &'a Form>) -> Result<Vec<Key>> {
        let mut rows = self.rows.clone();
        for form in forms {
            for path in form.paths.keys().filter(|_| form.name != "@halt") {
                let (instr, operands, _) = row_of(form, path)?;
                for size in sizes(&form.size) {
                    let key = (instr.clone(), size.to_owned(), operands.clone());
                    if self.rows.contains_key(&key) {
                        rows.remove(&key);
                        break;
                    }
                }
            }
        }
        Ok(rows.into_keys().collect())
    }
}

/// The sizes a row can have for an operand size, the closest first. An
/// exception entry has no size, and `CHK` is printed as a word instruction.
fn sizes(size: &str) -> [&str; 3] {
    match size {
        "-" => ["-", "W", "BW"],
        "L" => ["L", "-", "-"],
        _ => [size, "BW", "-"],
    }
}

fn narrow(clocks: i32) -> Result<u8> {
    u8::try_from(clocks).map_err(|_| format!("{clocks} clocks in one micro-operation"))
}

fn is_fetch(kind: Kind) -> bool {
    matches!(kind, Kind::Fetch | Kind::SupervisorFetch)
}

fn is_access(kind: Kind) -> bool {
    kind.has_bus() && !is_fetch(kind)
}

pub fn taken(node: &Node) -> i32 {
    let base = match node.op.kind {
        Kind::Idle => 0,
        kind if kind.has_bus() => BUS,
        _ => FIXED,
    };
    base + i32::from(node.clocks)
}

/// The clocks of a round go to its first micro-operation.
fn rounds(
    graph: &mut Graph,
    route: &[(usize, bool)],
    clocks: i32,
    frozen: &mut [bool],
) -> Result<()> {
    let body: Vec<_> = route.iter().filter(|s| s.1).map(|s| s.0).collect();
    let Some(&first) = body.first() else {
        return require(clocks == 0, || "a counted time without a loop".into());
    };
    let cycles: i32 = body.iter().map(|&i| taken(&graph.nodes[i])).sum();
    graph.nodes[first].clocks = narrow(clocks - cycles)?;
    for i in body {
        frozen[i] = true;
    }
    Ok(())
}

/// Instruction and operands as printed, and the clocks to add to the row.
#[allow(clippy::too_many_lines)] // One table: a row for each instruction.
fn row_of(form: &Form, path: &str) -> Result<(String, String, i32)> {
    let name = form
        .name
        .split_once('.')
        .map_or(form.name.as_str(), |(name, _)| name);
    let ea = form.ea.as_deref();
    let register = matches!(ea, Some("Dn" | "An"));
    let place = |register_name: &str| {
        let own = if register { register_name } else { "M" };
        own.to_owned()
    };
    let printed_mode = || mode(ea.ok_or_else(|| format!("{name} has no operand"))?);
    let exception = |row: &str| Ok(("exception".into(), row.into(), 0));
    let plain = |instr: &str, operands: &str| Ok((instr.into(), operands.into(), 0));
    if let Some((instr, "to-Dn")) = name.split_once('-') {
        return plain(instr, "<ea>,Dn");
    }
    if let Some((instr, "from-Dn")) = name.split_once('-') {
        return plain(instr, if register { "<ea>,Dn" } else { "Dn,M" });
    }
    if let Some((instr, status @ ("CCR" | "SR"))) = name.split_once('-')
        && !matches!(instr, "TO" | "FROM")
    {
        return plain(instr, &format!("#,{status}"));
    }
    if let Some((instr, kind @ ("imm" | "reg" | "mem"))) = name.split_once('-')
        && matches!(&instr[..2], "AS" | "LS" | "RO")
    {
        let stem = &instr[..instr.len() - 1];
        let operands = if kind == "mem" { "M" } else { "Dn" };
        return plain(&format!("{stem}R,{stem}L"), operands);
    }
    Ok(match name {
        "MOVE" | "MOVEA" => {
            let to = mode(form.dst.as_deref().ok_or("MOVE has no destination")?)?;
            return plain("MOVE", &format!("{},{to}", printed_mode()?));
        }
        "ADDA" | "SUBA" | "CMPA" => return plain(&name[..3], "<ea>,An"),
        "ORI" | "ANDI" | "SUBI" | "ADDI" | "EORI" | "CMPI" => {
            (name.into(), format!("#,{}", place("Dn")), 0)
        }
        "ADDQ" | "SUBQ" => (name.into(), format!("#,{}", place(ea.unwrap_or("Dn"))), 0),
        "MOVEQ" => return plain(name, "#,Dn"),
        "BTST-imm" | "BCHG-imm" | "BCLR-imm" | "BSET-imm" => {
            (name[..4].into(), format!("#,{}", place("Dn")), 0)
        }
        "BTST-reg" | "BCHG-reg" | "BCLR-reg" | "BSET-reg" => {
            (name[..4].into(), format!("Dn,{}", place("Dn")), 0)
        }
        "MOVEP-load" => return plain("MOVEP", "M,Dn"),
        "MOVEP-store" => return plain("MOVEP", "Dn,M"),
        "CLR" | "NEG" | "NEGX" | "NOT" | "TST" | "NBCD" | "Scc" | "TAS" => {
            (name.into(), place("Rn"), 0)
        }
        "ADDX-reg" | "SUBX-reg" | "ABCD-reg" | "SBCD-reg" => return plain(&name[..4], "Dn,Dn"),
        "ADDX-pre" | "SUBX-pre" | "ABCD-pre" | "SBCD-pre" => return plain(&name[..4], "M,M"),
        "CMPM" => return plain(name, "M,M"),
        "EXG8" | "EXG9" | "EXG17" => return plain("EXG", "-"),
        "EXT-W" | "EXT-L" => return plain("EXT", "Dn"),
        "SWAP" | "LINK" | "UNLK" | "NOP" | "RESET" | "RTR" | "RTS" | "STOP" => {
            return plain(name, "-");
        }
        "FROM-SR" => ("MOVE".into(), format!("SR,{}", place("Rn")), 0),
        "TO-CCR" | "TO-SR" => {
            let from = if register { "Rn" } else { "<ea>" };
            return plain("MOVE", &format!("{from},{}", &name[3..]));
        }
        "MOVE-USP" => return plain("MOVE", "USP,An"),
        "LEA" | "PEA" | "JMP" | "JSR" => return plain(name, printed_mode()?),
        "MOVEM-load" => return plain("MOVEM", &format!("{},regs", printed_mode()?)),
        "MOVEM-store" => return plain("MOVEM", &format!("regs,{}", printed_mode()?)),
        "MULU" | "MULS" => return plain(name, "<ea>,Dn"),
        "DIVU" | "DIVS" if path == "nonzero" => return plain(name, "<ea>,Dn"),
        "DIVU" | "DIVS" | "@divideZero" => return exception("divide-by-zero"),
        "CHK" if path == "inRange" => return plain(name, "no-trap"),
        "CHK" => return plain(name, "trap"),
        "@chkUpper" | "@chkNegative" => ("CHK".into(), "trap".into(), 0),
        "DBcc" => {
            let case = match path {
                "condition" => "cc-true",
                "branch" => "cc-false,taken",
                _ => "cc-false,not-taken",
            };
            return plain(name, case);
        }
        "BRA" | "BSR" => return plain(name, "taken"),
        "TRAP" | "@trap" => return exception("trap"),
        "TRAPV" if path == "V=0" => return plain(name, "no-trap"),
        "TRAPV" | "@trapV" => return plain("TRAPV", "trap"),
        "RTE" if path == "formatShort" => return plain(name, "short"),
        "RTE" if path == "longReturn" => return plain(name, "long,no-rerun"),
        // Not printed: the reads of the refused frame, then the time of an
        // illegal instruction.
        "RTE" => {
            let reads = if path == "longRerun" { 2 } else { 1 };
            ("exception".into(), "illegal".into(), reads * BUS)
        }
        // Lines A and F are not printed either.
        "ILLEGAL" | "lineA" | "lineF" | "@illegal" | "@lineA" | "@lineF" => {
            return exception("illegal");
        }
        "@privilege" => return exception("privilege"),
        "@trace" => return exception("trace"),
        "@interrupt" => return exception("interrupt"),
        // The manual does not print a bus error (U-4603).
        "@addressError" | "@busError" => return exception("address-error"),
        "@reset" => ("exception".into(), "reset".into(), RESET_FETCHES),
        _ if name.starts_with("Bcc") => {
            return plain(
                "Bcc",
                if path == "taken" {
                    "taken"
                } else {
                    "not-taken"
                },
            );
        }
        _ => return Err(format!("no row of the clock table for {name}")),
    })
}
