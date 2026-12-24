// SPDX-License-Identifier: MPL-2.0
//! The SCC68070 profile of `top-m68000`: the MC68000 description with an
//! overlay of forms, and lock sections of its own. See
//! `docs/research/cdi/m68000-68070-profile.md` §1.2 and §4.
use std::path::{Path, PathBuf};

use crate::model::{Description, Extract, Map, Result, require};
use crate::validate::Revisions;
use crate::{Output, emit, locks, read, read_json, validate};

/// Directory under the crate's `src/` that only this processor compiles.
pub const DIRECTORY: &str = "src/scc68070";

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
    let file = chip.join(DIRECTORY).join("tables.rs");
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
    let extract: Extract = read_json(&root.join("docs/specs/md/m68000.extract.json"))?;
    let behaviour_rev = own.behaviour.rev;
    let revisions = Revisions {
        identity: "scc68070.v1",
        actions: &revs,
        behaviour: behaviour_rev,
    };
    let program = validate::validate_as(&desc, &extract, revisions)?;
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
        &chip.join(DIRECTORY).join("actions.rs"),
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
