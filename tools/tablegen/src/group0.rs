// SPDX-License-Identifier: MPL-2.0
use std::collections::BTreeMap;
use std::fmt::Write as _;

use crate::model::{Result, require};
use crate::validate::Program;

const SPEC: &str = include_str!("../../../docs/specs/md/m68000-fault-paths.tsv");

pub fn emit(out: &mut String, program: &Program) -> Result<()> {
    let forms: BTreeMap<_, _> = program
        .entries
        .iter()
        .enumerate()
        .map(|(index, entry)| (entry.name.as_str(), index))
        .collect();
    let mut paths = BTreeMap::new();
    for line in SPEC.lines().skip(1) {
        let fields: Vec<_> = line.split('\t').collect();
        let [
            form,
            direction,
            access,
            _,
            sst_pc,
            fx_pc,
            sst_regs,
            fx_regs,
            sr,
            _,
        ] = fields.as_slice()
        else {
            return Err(format!("invalid MC68000 fault path: {line}"));
        };
        let entry = *forms
            .get(form)
            .ok_or_else(|| format!("unknown form {form}"))?;
        let access: u8 = access
            .parse()
            .map_err(|_| format!("invalid access: {line}"))?;
        let write = match *direction {
            "re" => false,
            "we" => true,
            _ => return Err(format!("invalid fault direction: {line}")),
        };
        let pc = match if *fx_pc == "=" { *sst_pc } else { *fx_pc } {
            "target" => "FaultPc::Target".into(),
            offset @ ("P+2" | "P+4" | "P+6" | "P+8" | "P+10") => {
                format!("FaultPc::InstructionPlus({})", &offset[2..])
            }
            _ => return Err(format!("invalid fault PC: {line}")),
        };
        let sr = match *sr {
            "entry" | "popped" => "Unchanged",
            "MOVE" => "Move",
            "low" => "MoveLow",
            "partial" => "MovePartial",
            _ => return Err(format!("invalid fault SR: {line}")),
        };
        let divergence = match (*sst_regs, *fx_regs, *fx_pc) {
            ("Ay+2", "—", "=") => "Postincrement",
            (_, _, "P+2") if *form == "DBcc.W" => "Dbcc",
            (_, _, "P+2") if form.starts_with("JSR.") => "Jsr",
            (_, _, "P+4") if form.starts_with("MOVEM-load.") => "Movem",
            (_, _, "=") | ("·", _, _) => "None",
            _ => return Err(format!("unclassified fault divergence: {line}")),
        };
        let advanced = write && form.starts_with("MOVE.W.") && form.ends_with("-pre");
        let advance = if advanced { "true" } else { "false" };
        let row = format!(
            "    (({entry}, {access}, {write}), FaultPath {{ pc: {pc}, sr: FaultSr::{sr}, advance_ird: {advance}, divergence: FaultDivergence::{divergence} }}), // {form}"
        );
        require(paths.insert((entry, access, write), row).is_none(), || {
            format!("duplicate fault path: {line}")
        })?;
    }
    out.push_str("\n// MC68000 §6.2.4, generated from m68000-fault-paths.tsv.\n");
    writeln!(
        out,
        "#[rustfmt::skip]\npub(super) static FAULT_PATHS: [((u16, u8, bool), FaultPath); {}] = [",
        paths.len()
    )
    .expect("write to String");
    for row in paths.values() {
        writeln!(out, "{row}").expect("write to String");
    }
    out.push_str("];\n");
    Ok(())
}
