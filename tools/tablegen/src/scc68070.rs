// SPDX-License-Identifier: MPL-2.0
//! The SCC68070 profile of `top-m68000`: the MC68000 description with an
//! overlay of forms, and lock sections of its own. See
//! `docs/research/cdi/m68000-68070-profile.md` §1.2 and §4.
use std::path::{Path, PathBuf};

use crate::clocks::{Clocks, Long};
use crate::model::{Description, Extract, Formula, Map, Result, require};
use crate::validate::Revisions;
use crate::{Output, emit, locks, read, read_json, validate};

/// The directory that only this processor compiles.
pub fn directory() -> Result<&'static str> {
    let listed = locks::left_out("m68000")?;
    listed
        .first()
        .copied()
        .ok_or_else(|| "left-out.txt: the m68000 section leaves no directory out".to_owned())
}

/// Replace the forms, segments and counters of the same name and add the rest.
/// A replaced form keeps its id, and a condition keeps the id it has.
pub fn merge(mut base: Description, overlay: Description) -> Result<Description> {
    for (name, id) in overlay.condition_ids {
        require(
            base.condition_ids.insert(name.clone(), id).is_none(),
            || format!("overlay: condition {name} has an id already"),
        )?;
    }
    for form in overlay.forms {
        if let Some(slot) = base.forms.iter_mut().find(|old| old.name == form.name) {
            require(slot.id == form.id, || {
                format!("overlay: {} must keep form id {}", form.name, slot.id)
            })?;
            *slot = form;
        } else {
            base.forms.push(form);
        }
    }
    base.ea.extend(overlay.ea);
    base.counts.extend(overlay.counts);
    Ok(base)
}

/// The cycle orders and totals that the overlay must match. They are the
/// MC68000's, changed by the rules P1, P2, P3, P8 and P10 of the design, so a wrong
/// or missing form of the overlay fails the comparison.
pub fn reference(mut extract: Extract) -> Result<Extract> {
    let mut derived = Vec::new();
    // P1: a format word ends every frame but those of bus and address errors.
    let mut short_frame = |order: &mut String| {
        if order.contains("wPCl") && !order.contains("wIR") {
            let own = order.replace("wPCh", "wPCh wFV");
            derived.push((std::mem::replace(order, own.clone()), own, [4, 0, 1]));
        }
    };
    extract.entries.values_mut().for_each(&mut short_frame);
    let paths = extract
        .forms
        .values_mut()
        .flat_map(|f| f.paths.values_mut());
    paths.for_each(&mut short_frame);
    // P8: CLR writes without reading first.
    let clears = extract.forms.iter_mut().filter(|(name, form)| {
        name.starts_with("CLR.") && form.ea.as_deref().is_some_and(|ea| ea != "Dn")
    });
    for order in clears.flat_map(|(_, form)| form.paths.values_mut()) {
        let words: Vec<_> = order.split(' ').collect();
        let kept: Vec<_> = words
            .iter()
            .copied()
            .filter(|word| !matches!(*word, "rb" | "rw" | "rh" | "rl"))
            .collect();
        let reads = i32::try_from(words.len() - kept.len()).map_err(|e| e.to_string())?;
        let own = kept.join(" ");
        derived.push((
            std::mem::replace(order, own.clone()),
            own,
            [-4 * reads, -reads, 0],
        ));
    }
    for (base, own, delta) in derived {
        let mut totals = extract
            .sequences
            .get(&base)
            .ok_or_else(|| format!("no totals for {base:?}"))?
            .clone();
        for (total, delta) in totals.iter_mut().zip(delta) {
            let Formula::Constant(clocks) = total else {
                return Err(format!("{base:?} has a counted loop"));
            };
            *clocks += delta;
        }
        add_order(&mut extract, own, totals)?;
    }
    // P7: a divide has one idle of a fixed length in place of the counted one.
    for (name, form) in &mut extract.forms {
        if !name.starts_with("DIV") {
            continue;
        }
        let order = form
            .paths
            .get_mut("nonzero")
            .ok_or_else(|| format!("no quotient path in {name}"))?;
        let own = order.replace("i*k", "i*2");
        let base = std::mem::replace(order, own.clone());
        let mut totals = extract
            .sequences
            .get(&base)
            .ok_or_else(|| format!("no totals for {base:?}"))?
            .clone();
        let Formula::Affine(clocks) = &totals[0] else {
            return Err(format!("{base:?} has no counted loop"));
        };
        let fixed = clocks
            .strip_suffix("+2*k")
            .and_then(|n| n.parse::<i32>().ok());
        totals[0] = Formula::Constant(fixed.ok_or("a counted idle of 2 clocks")? + 4);
        let known = extract.sequences.insert(own.clone(), totals.clone());
        require(known.is_none_or(|known| known == totals), || {
            format!("{own:?} has two totals")
        })?;
    }
    own_orders(&mut extract)?;
    Ok(extract)
}

/// The orders that do not follow from one of the MC68000's.
fn own_orders(extract: &mut Extract) -> Result<()> {
    // P2: bus and address errors stack 17 words.
    let long = "i*4 wPCl wSR wPCh wFV wSSW wFV*5 wAH wAL wFV*5 vh vl p i !p";
    for name in ["addressError", "busError"] {
        let order = extract.entries.get_mut(name);
        *order.ok_or_else(|| format!("no entry {name}"))? = long.into();
    }
    add_order(extract, long.into(), [94, 4, 17].map(Formula::Constant))?;
    // P3: RTE reads the format word, looks at it for two idles, and returns or
    // raises vector 14. P10: RESET takes 154 clocks.
    for (form, path, order, totals) in [
        ("RTE.-", "formatShort", "rs i i rs rs rs p !p", [28, 6, 0]),
        // P3 with the long frame: the special status word decides. 17 words and
        // two fetches, or the exception.
        (
            "RTE.-",
            "longReturn",
            "rs i rs i rs*12 rs rs rs p !p",
            [80, 19, 0],
        ),
        (
            "RTE.-",
            "longRerun",
            "rs i rs i i wPCl wSR wPCh wFV vh vl p i !p",
            [48, 6, 4],
        ),
        (
            "RTE.-",
            "formatError",
            "rs i i i wPCl wSR wPCh wFV vh vl p i !p",
            [44, 5, 4],
        ),
        ("RESET.-", "normal", "i*75 !p", [154, 1, 0]),
    ] {
        let paths = &mut extract
            .forms
            .get_mut(form)
            .ok_or_else(|| format!("no form {form}"))?
            .paths;
        if path == "formatShort" {
            paths.clear();
        }
        paths.insert(path.into(), order.into());
        add_order(extract, order.into(), totals.map(Formula::Constant))?;
    }
    Ok(())
}

fn add_order(extract: &mut Extract, order: String, totals: [Formula; 3]) -> Result<()> {
    let known = extract.sequences.get(&order);
    require(known.is_none_or(|known| *known == totals), || {
        format!("{order:?} has two totals")
    })?;
    extract.sequences.insert(order, totals);
    Ok(())
}

/// The approved list and the paths that run long must be the same.
pub fn check_long<'a>(approved: &str, found: impl Iterator<Item = &'a Long>) -> Result<()> {
    let mut listed: Vec<_> = approved
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .collect();
    let mut errors = Vec::new();
    for long in found {
        let row = format!(
            "{} {} {} {}",
            long.form, long.path, long.printed, long.taken
        );
        if let Some(at) = listed.iter().position(|line| *line == row) {
            listed.remove(at);
        } else {
            errors.push(format!("not approved: {row}"));
        }
    }
    errors.extend(listed.iter().map(|row| format!("no longer long: {row}")));
    require(errors.is_empty(), || {
        format!("scc68070.long.txt: {}", errors.join("; "))
    })
}

/// `m68000` is the generated MC68000 source. The digest covers it because the
/// shared bodies are compiled against it.
pub fn generate(
    root: &Path,
    m68000: &str,
    old_actions: &str,
    old_cont: &str,
    trusted_actions: Option<&str>,
) -> Result<Output> {
    let chip = root.join("crates/top-m68000");
    let file = chip.join(directory()?).join("tables.rs");
    let shared = locks::parse_actions(&read(&chip.join("actions.txt"))?)?;
    let own = locks::parse_actions(&read(&chip.join("scc68070.actions.txt"))?)?;
    if let Some(name) = own.arms.keys().find(|name| shared.arms.contains_key(*name)) {
        return Err(format!("overlay: {name} is an MC68000 action"));
    }
    let revs: Map<u16> = shared
        .arms
        .iter()
        .chain(&own.arms)
        .map(|(name, act)| (name.clone(), act.revision.rev))
        .collect();
    let desc = merge(
        read_json(&chip.join("microprogram.json"))?,
        read_json(&chip.join("scc68070.json"))?,
    )?;
    let extract = reference(read_json(&root.join("docs/specs/md/m68000.extract.json"))?)?;
    let behaviour_rev = own.behaviour.rev;
    let clocks = Clocks::parse(&read(&root.join("docs/specs/cdi/scc68070-clocks.tsv"))?)?;
    let revisions = Revisions {
        identity: "scc68070.v1",
        actions: &revs,
        behaviour: behaviour_rev,
        clocks: Some(&clocks),
    };
    let program = validate::validate_as(&desc, &extract, revisions)?;
    let long = program.entries.iter().flat_map(|entry| &entry.long);
    check_long(&read(&chip.join("scc68070.long.txt"))?, long)?;
    // A shared body must return the conditions the MC68000 declares for it. An
    // MC68000 action that only a replaced form ran is not an action here.
    let declared = shared
        .arms
        .iter()
        .filter(|(name, _)| program.actions.contains_key(*name))
        .chain(&own.arms)
        .map(|(name, act)| (name.clone(), (act.revision.rev, act.conds.clone())))
        .collect();
    validate::verify_actions(&program.actions, &declared)?;

    let base = shared
        .arms
        .iter()
        .map(|(name, act)| (name.clone(), act.conds.clone()))
        .collect();
    let (mut generated, nodes) = emit::scc68070(&program, &base)?;
    generated.file_revision(behaviour_rev)?;
    let continuations = locks::continuation_lock(
        "scc68070",
        program
            .entries
            .iter()
            .map(|e| (e.id, e.name.as_str(), e.continuation)),
        old_cont,
    )?;
    generated.behaviour_item(|out| out.push_str(&continuations.dispatch));
    let (generated, mut digest) = generated.finish();
    digest.frame(m68000.as_bytes());
    let outputs: [PathBuf; 2] = [file.clone(), chip.join("src/tables.rs")];
    let behaviour = locks::behaviour_digest_excluding(&chip, &outputs, digest)?;
    let actions = locks::action_lock(
        "scc68070",
        &chip.join(directory()?).join("actions.rs"),
        &own,
        &behaviour,
        old_actions,
        trusted_actions,
    )?;
    let summary = format!(
        "scc68070: {} opcodes, {} forms/entries, {nodes} micro-ops, {} paths, {} actions, {} of its own",
        program.decode.len(),
        program.entries.len(),
        program.paths,
        program.actions.len(),
        own.arms.len(),
    );
    Ok(Output {
        file,
        generated,
        actions,
        continuations: continuations.text,
        summary,
    })
}
