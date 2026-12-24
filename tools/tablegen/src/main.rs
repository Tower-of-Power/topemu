// SPDX-License-Identifier: MPL-2.0
mod arm60;
mod emit;
mod graph;
mod group0;
mod huc6280;
mod locks;
mod model;
mod scc68070;
mod sh7604;
mod tlcs900;
mod v810;
mod validate;
mod z80;

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::io::Read as _;
use std::path::{Path, PathBuf};

use model::{Description, Extract, Result, require};

fn read(path: &Path) -> Result<String> {
    fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))
}

fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T> {
    serde_json::from_str(&read(path)?).map_err(|error| format!("{}: {error}", path.display()))
}

fn previous(path: &Path, update: bool) -> Result<String> {
    if update && !path.exists() {
        Ok(String::new())
    } else {
        read(path)
    }
}

fn write(path: &Path, code: &str) -> Result<()> {
    fs::write(path, code).map_err(|error| format!("{}: {error}", path.display()))
}

struct Output {
    file: PathBuf,
    generated: String,
    actions: String,
    continuations: String,
    summary: String,
}

type Signatures = model::Map<std::collections::BTreeSet<String>>;

fn list_actions(actions: &Signatures) {
    println!("behaviour_rev 1");
    for (name, conds) in actions {
        println!(
            "{name} 1 {}",
            conds.iter().cloned().collect::<Vec<_>>().join(",")
        );
    }
}

fn generate(
    root: &Path,
    cpu: &str,
    old_actions: &str,
    old_cont: &str,
    trusted_actions: Option<&str>,
    list: bool,
) -> Result<Option<Output>> {
    let chip = root.join(format!("crates/top-{cpu}"));
    let extract_file = root.join(format!("docs/specs/md/{cpu}.extract.json"));
    let desc_file = chip.join("microprogram.json");
    let output_file = chip.join("src/tables.rs");
    let actions = if list {
        None
    } else {
        Some(locks::parse_actions(&read(&chip.join("actions.txt"))?)?)
    };
    let behaviour_rev = actions.as_ref().map_or(1, |actions| actions.behaviour.rev);
    let revs: BTreeMap<_, _> = actions
        .iter()
        .flat_map(|actions| &actions.arms)
        .map(|(name, act)| (name.clone(), act.revision.rev))
        .collect();
    let (mut generated, nodes, paths, opcodes, signatures, entries) = if cpu == "tlcs900" {
        tlcs900::generate(root, &revs, behaviour_rev)?
    } else if cpu == "z80" {
        let desc = read_json(&desc_file)?;
        let extract = read_json(&extract_file)?;
        let prog = z80::validate(&desc, &extract, &revs, behaviour_rev)?;
        let (generated, nodes) = z80::source(&prog)?;
        let entries: Vec<_> = prog
            .entries
            .into_iter()
            .map(|e| (e.id, e.name, e.continuation))
            .collect();
        (
            generated,
            nodes,
            prog.paths,
            prog.decode.len() * prog.decode[0].len(),
            prog.actions,
            entries,
        )
    } else {
        let desc: Description = read_json(&desc_file)?;
        let extract: Extract = read_json(&extract_file)?;
        let prog = validate::validate(&desc, &extract, &revs, behaviour_rev)?;
        let (generated, nodes) = emit::source(&prog)?;
        let entries = prog
            .entries
            .into_iter()
            .map(|e| (e.id, e.name, e.continuation))
            .collect();
        (
            generated,
            nodes,
            prog.paths,
            prog.decode.len(),
            prog.actions,
            entries,
        )
    };

    let Some(actions) = actions else {
        list_actions(&signatures);
        return Ok(None);
    };
    let declarations = actions
        .arms
        .iter()
        .map(|(name, act)| (name.clone(), (act.revision.rev, act.conds.clone())))
        .collect();
    validate::verify_actions(&signatures, &declarations)?;
    // The revision already participates in every form digest (ADR-0007 D1).
    generated.file_revision(behaviour_rev)?;
    let continuations = locks::continuation_lock(
        cpu,
        entries
            .iter()
            .map(|(id, name, digest)| (*id, name.as_str(), *digest)),
        old_cont,
    )?;
    generated.behaviour_item(|out| out.push_str(&continuations.dispatch));
    let continuations = continuations.text;
    let (generated, generated_behaviour) = generated.finish();
    let mut excluded = vec![output_file.clone()];
    excluded.extend(
        locks::left_out(cpu)?
            .iter()
            .map(|directory| chip.join(directory)),
    );
    let behaviour = locks::behaviour_digest_excluding(&chip, &excluded, generated_behaviour)?;
    let actions = locks::action_lock(
        cpu,
        &chip.join("src/actions.rs"),
        &actions,
        &behaviour,
        old_actions,
        trusted_actions,
    )?;
    let summary = format!(
        "{cpu}: {opcodes} opcodes, {} forms/entries, {nodes} micro-ops, {paths} paths, {} actions",
        entries.len(),
        signatures.len()
    );
    Ok(Some(Output {
        file: output_file,
        generated,
        actions,
        continuations,
        summary,
    }))
}

fn huc6280_only(root: &Path, check: bool) -> Result<()> {
    let actions_file = root.join("actions.lock");
    let cont_file = root.join("continuations.lock");
    let old_actions = read(&actions_file)?;
    let old_cont = read(&cont_file)?;
    let (other_actions, old_cpu_actions) = huc6280::split(&old_actions);
    let (other_cont, old_cpu_cont) = huc6280::split(&old_cont);
    let (actions, cont) = huc6280::generate(root, old_cpu_actions, old_cpu_cont, None, check)?;
    if check {
        require(actions == old_cpu_actions && cont == old_cpu_cont, || {
            "HuC6280 lock drift; review revisions before updating locks".into()
        })
    } else {
        write(&actions_file, &format!("{other_actions}{actions}"))?;
        write(&cont_file, &format!("{other_cont}{cont}"))
    }
}

// Keep V810 development possible when an unrelated CPU lock on main is
// between revisions. The default CI command still validates every section.
fn v810_only(root: &Path, args: &[String]) -> Result<()> {
    let (check, trusted) = match args
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        ["--v810", "--update-locks"] => (false, None),
        ["--v810", "--check"] => (true, None),
        ["--v810", "--check", "--base-actions"] => {
            let mut trusted = String::new();
            std::io::stdin()
                .read_to_string(&mut trusted)
                .map_err(|e| e.to_string())?;
            (true, Some(trusted))
        }
        _ => {
            return Err(
                "usage: tablegen --v810 [--check [--base-actions] | --update-locks]".into(),
            );
        }
    };
    let actions_file = root.join("actions.lock");
    let cont_file = root.join("continuations.lock");
    let actions = read(&actions_file)?;
    let continuations = read(&cont_file)?;
    let (actions, huc_actions) = huc6280::split(&actions);
    let (other_actions, old) = v810::split(actions);
    let (continuations, huc_cont) = huc6280::split(&continuations);
    let (other_continuations, previous) = v810::split(continuations);
    let base = trusted
        .as_deref()
        .map(|lock| v810::split(huc6280::split(lock).0).1)
        .filter(|lock| !lock.is_empty());
    let output = v810::generate(root, old, previous, base)?;
    if check {
        let generated = read(&output.file)?;
        require(
            output.actions == old
                && output.continuations == previous
                && generated == output.generated,
            || "stale V810 generated output".into(),
        )?;
    } else {
        write(
            &actions_file,
            &format!("{other_actions}{}{huc_actions}", output.actions),
        )?;
        write(
            &cont_file,
            &format!("{other_continuations}{}{huc_cont}", output.continuations),
        )?;
        write(&output.file, &output.generated)?;
    }
    println!("{}", output.summary);
    Ok(())
}

fn jrisc_digest(root: &Path) -> Result<()> {
    let chip = root.join("crates/top-jrisc");
    let actions = locks::parse_actions(&read(&chip.join("actions.txt"))?)?;
    let mut input = validate::Digest::new();
    input.frame(&actions.behaviour.rev.to_be_bytes());
    let digest = locks::behaviour_digest(&chip, Path::new(""), input)?;
    println!("jrisc behaviour_rev {} {digest}", actions.behaviour.rev);
    Ok(())
}

fn run() -> Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    if args.iter().any(|arg| arg == "--v810") {
        return v810_only(&root, &args);
    }
    let (check, update, trusted) = match args
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        [] => (false, false, None),
        ["--check", "huc6280"] => return huc6280_only(&root, true),
        ["--update-locks", "huc6280"] => return huc6280_only(&root, false),
        ["--check"] => (true, false, None),
        ["--check", "--base-actions"] => {
            let mut trusted = String::new();
            std::io::stdin()
                .read_to_string(&mut trusted)
                .map_err(|error| format!("read trusted actions.lock from stdin: {error}"))?;
            (true, false, Some(trusted))
        }
        ["--update-locks"] => (false, true, None),
        ["--jrisc-digest"] => return jrisc_digest(&root),
        ["--list-actions"] | ["--list-actions", "m68000"] => {
            generate(&root, "m68000", "", "", None, true)?;
            return Ok(());
        }
        ["--list-actions", cpu] if matches!(*cpu, "z80" | "tlcs900") => {
            generate(&root, cpu, "", "", None, true)?;
            return Ok(());
        }
        _ => {
            return Err(
                "usage: tablegen [--check [--base-actions|huc6280] | --update-locks [huc6280] | --jrisc-digest | --list-actions [m68000|z80|tlcs900]]".into(),
            );
        }
    };

    run_tables(&root, check, update, trusted.as_deref())
}

fn run_tables(root: &Path, check: bool, update: bool, trusted: Option<&str>) -> Result<()> {
    let actions_file = root.join("actions.lock");
    let cont_file = root.join("continuations.lock");
    let old_actions = previous(&actions_file, update)?;
    let old_cont = previous(&cont_file, update)?;
    let (legacy, huc_actions) = huc6280::split(&old_actions);
    let (legacy, v810_actions) = v810::split(legacy);
    let (legacy, arm60_actions) = arm60::split(legacy);
    let (legacy_cont, huc_cont) = huc6280::split(&old_cont);
    let (legacy_cont, v810_cont) = v810::split(legacy_cont);
    let (trusted, base_huc) = trusted.map_or((None, None), |lock| {
        let (legacy, part) = huc6280::split(lock);
        (Some(legacy), (!part.is_empty()).then_some(part))
    });
    let (trusted, base_v810) = trusted.map_or((None, None), |lock| {
        let (legacy, part) = v810::split(lock);
        (Some(legacy), (!part.is_empty()).then_some(part))
    });
    let (legacy, sh_actions) = sh7604::split(legacy);
    let (legacy, tlcs_actions) = tlcs900::split(legacy);
    let (old_cont_legacy, tlcs_cont) = tlcs900::split(legacy_cont);
    let (m68k_actions, scc_actions, z80_actions) = locks::split_cpu_sections(legacy);
    let (m68k_cont, scc_cont, z80_cont) = locks::split_cpu_sections(old_cont_legacy);
    let (base_m68k, base_scc, base_z80, base_tlcs) =
        trusted.map_or((None, None, None, None), |lock| {
            let (legacy, tlcs) = tlcs900::split(sh7604::split(arm60::split(lock).0).0);
            let (m68k, scc, z80) = locks::split_cpu_sections(legacy);
            (
                Some(m68k),
                (!scc.is_empty()).then_some(scc),
                Some(z80),
                (!tlcs.is_empty()).then_some(tlcs),
            )
        });
    let v810 = v810::generate(root, v810_actions, v810_cont, base_v810)?;
    let m68000 = generate(root, "m68000", m68k_actions, m68k_cont, base_m68k, false)?
        .expect("generation mode");
    let scc68070 = scc68070::generate(root, &m68000.generated, scc_actions, scc_cont, base_scc)?;
    let outputs = [
        m68000,
        scc68070,
        generate(root, "z80", z80_actions, z80_cont, base_z80, false)?.expect("generation mode"),
        generate(root, "tlcs900", tlcs_actions, tlcs_cont, base_tlcs, false)?
            .expect("generation mode"),
    ];
    let mut new_actions: String = outputs
        .iter()
        .map(|output| output.actions.as_str())
        .collect();
    let base = trusted
        .map(|lock| sh7604::split(arm60::split(lock).0).1)
        .filter(|part| !part.is_empty());
    new_actions += &sh7604::generate(root, sh_actions, base, check)?;
    let base_arm60 = trusted.and_then(|lock| {
        let (_, part) = arm60::split(lock);
        (!part.is_empty()).then_some(part)
    });
    new_actions += &arm60::generate(root, arm60_actions, base_arm60, check)?;
    let mut new_cont: String = outputs
        .iter()
        .map(|output| output.continuations.as_str())
        .collect();

    new_actions += &v810.actions;
    new_cont += &v810.continuations;
    let (actions, continuations) = huc6280::generate(root, huc_actions, huc_cont, base_huc, check)?;
    new_actions += &actions;
    new_cont += &continuations;

    if update {
        for (file, content) in [(actions_file, new_actions.as_str()), (cont_file, &new_cont)] {
            write(&file, content)?;
        }
    } else {
        require(new_actions == old_actions && new_cont == old_cont, || {
            "check 6: lock drift; review the revision and layout changes before updating locks"
                .into()
        })?;
    }
    install(outputs.into_iter().chain([v810]), check)
}

fn install(outputs: impl IntoIterator<Item = Output>, check: bool) -> Result<()> {
    for output in outputs {
        if check {
            require(read(&output.file)? == output.generated, || {
                format!(
                    "check 7: {} differs from regenerated output",
                    output.file.display()
                )
            })?;
        } else {
            write(&output.file, &output.generated)?;
        }
        println!("{}", output.summary);
    }
    Ok(())
}

fn main() -> std::process::ExitCode {
    match run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("tablegen: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests;
