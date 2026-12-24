// SPDX-License-Identifier: MPL-2.0
use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use crate::model::{Map, Result, require};
use crate::validate::Digest;

const BEHAVIOUR: &str = "behaviour_rev";

pub struct Revision {
    pub rev: u16,
    same_continuation: Option<(String, String)>,
}

pub struct Action {
    pub revision: Revision,
    pub conds: BTreeSet<String>,
}

pub struct Actions {
    pub behaviour: Revision,
    pub arms: Map<Action>,
}

fn revision_number(value: Option<&str>) -> Result<u16> {
    let rev = value
        .ok_or("missing revision")?
        .parse::<u16>()
        .map_err(|e| e.to_string())?;
    require(rev > 0, || "revision must be positive".into())?;
    Ok(rev)
}

fn valid_digest(value: &str) -> bool {
    value.len() == 16
        && value
            .bytes()
            .all(|c| c.is_ascii_digit() || matches!(c, b'a'..=b'f'))
}

fn revision(name: &str, rev: u16, approval: Option<&str>) -> Result<Revision> {
    let same_continuation = approval
        .map(|approval| match approval.split_once(' ') {
            Some((digest, reason)) if valid_digest(digest) && !reason.trim().is_empty() => {
                Ok((digest.into(), reason.into()))
            }
            _ => Err(format!(
                "same-continuation requires a new digest and reason for {name}"
            )),
        })
        .transpose()?;
    Ok(Revision {
        rev,
        same_continuation,
    })
}

pub fn parse_actions(source: &str) -> Result<Actions> {
    let mut behaviour = None;
    let mut arms = Map::new();
    for line in rows(source) {
        let mut cols = line.splitn(3, ' ');
        let name = cols.next().unwrap_or_default();
        let rev = revision_number(cols.next())?;
        if name == BEHAVIOUR {
            require(behaviour.is_none(), || format!("duplicate {BEHAVIOUR}"))?;
            behaviour = Some(revision(name, rev, cols.next())?);
            continue;
        }
        enum_identifier(name)?;
        let declared = cols.next().ok_or("missing conditions")?;
        let (declared, approval) = declared
            .split_once(' ')
            .map_or((declared, None), |(d, a)| (d, Some(a)));
        let mut conds = BTreeSet::new();
        for cond in declared.split(',') {
            enum_identifier(cond)?;
            require(conds.insert(cond.to_owned()), || {
                format!("duplicate condition {cond} for {name}")
            })?;
        }
        let revision = revision(name, rev, approval)?;
        require(
            arms.insert(name.into(), Action { revision, conds })
                .is_none(),
            || format!("duplicate action {name}"),
        )?;
    }
    Ok(Actions {
        behaviour: behaviour.ok_or("missing behaviour_rev")?,
        arms,
    })
}

fn enum_identifier(name: &str) -> Result<()> {
    require(
        name.starts_with(|c: char| c.is_ascii_uppercase())
            && name.bytes().all(|b| b.is_ascii_alphanumeric()),
        || format!("expected Rust enum name: {name:?}"),
    )
}

fn arm_digests(path: &Path, actions: &Map<Action>) -> Result<Map<String>> {
    let body = match fs::read_to_string(path) {
        Ok(body) => body,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Map::new()),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    digest_arms(&body, actions)
}

fn digest_arms(source: &str, actions: &Map<Action>) -> Result<Map<String>> {
    let source = source.replace("\r\n", "\n");
    let mut name: Option<&str> = None;
    let mut arm = String::new();
    let mut digests = std::collections::BTreeMap::new();
    let mut ended = false;
    for line in source.lines() {
        if let Some(marker) = line.trim().strip_prefix("// tablegen: ") {
            if matches!(marker, "selector" | "data") {
                continue;
            }
            require(!ended, || "check 6: action marker after end".into())?;
            if let Some(prior) = name.take() {
                // `OwnAct` holds the actions that only a second processor has.
                let expected = format!("Act::{prior} =>");
                let head = arm.trim_start();
                let head = head.strip_prefix("Own").unwrap_or(head);
                require(head.starts_with(&expected), || {
                    format!("check 6: marker {prior} has no matching Act arm")
                })?;
                let mut digest = Digest::new();
                digest.add(&arm);
                require(
                    digests
                        .insert(prior, format!("{:016x}", digest.finish()))
                        .is_none(),
                    || format!("check 6: duplicate arm {prior}"),
                )?;
                arm.clear();
            }
            ended = marker == "end";
            if !ended {
                name = Some(marker);
            }
        } else if name.is_some() {
            writeln!(arm, "{line}").expect("write to String");
        }
    }
    require(
        ended
            && actions
                .keys()
                .map(String::as_str)
                .eq(digests.keys().copied()),
        || "check 6: source markers do not cover every action".into(),
    )?;
    Ok(digests
        .into_iter()
        .map(|(name, digest)| (name.into(), digest))
        .collect())
}

fn rows(source: &str) -> impl Iterator<Item = &str> {
    source
        .lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
}

fn source_files(chip: &Path, dir: &Path, files: &mut Map<PathBuf>) -> Result<()> {
    for entry in fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))? {
        let entry = entry.map_err(|e| format!("{}: {e}", dir.display()))?;
        let path = entry.path();
        let kind = entry
            .file_type()
            .map_err(|e| format!("{}: {e}", path.display()))?;
        if kind.is_dir() {
            source_files(chip, &path, files)?;
        } else {
            require(kind.is_file(), || {
                format!("expected regular source file: {}", path.display())
            })?;
            let relative = path.strip_prefix(chip).expect("path under chip crate");
            let name = relative
                .iter()
                .map(|part| {
                    part.to_str()
                        .ok_or_else(|| format!("non-UTF-8 source path: {}", path.display()))
                })
                .collect::<Result<Vec<_>>>()?
                .join("/");
            files.insert(name, path);
        }
    }
    Ok(())
}

// Hash the generator-owned remainder first, then the sorted path/content pairs.
pub fn behaviour_digest(chip: &Path, output: &Path, digest: Digest) -> Result<String> {
    behaviour_digest_in(chip, &chip.join("src"), output, digest)
}

/// Directories under a crate that the section of `cpu` leaves out: only
/// another section's processor compiles them, and that section hashes the whole
/// tree. `tools/arch_lint.py` reads the same file and refuses the same rows.
pub fn left_out(cpu: &str) -> Result<Vec<&'static str>> {
    left_out_in(include_str!("../left-out.txt"), cpu)
}

pub fn left_out_in<'a>(source: &'a str, cpu: &str) -> Result<Vec<&'a str>> {
    let mut directories = Vec::new();
    for (i, row) in source.lines().enumerate() {
        if row.trim().is_empty() || row.starts_with('#') {
            continue;
        }
        let line = i + 1;
        let fields: Vec<_> = row.split_whitespace().collect();
        let [section, _, directory] = fields[..] else {
            return Err(format!(
                "left-out.txt: line {line}: expected section, crate and directory"
            ));
        };
        require(
            directory
                .strip_prefix("src/")
                .is_some_and(|rest| !rest.is_empty()),
            || format!("left-out.txt: line {line}: {directory} is not a directory under src/"),
        )?;
        if section == cpu {
            directories.push(directory);
        }
    }
    Ok(directories)
}

/// The digest of a crate that holds more than one processor. `excluded` holds
/// generated files, and a directory that only another section's processor
/// compiles, whose section hashes the whole tree (ADR-0007 §12.1).
pub fn behaviour_digest_excluding(
    chip: &Path,
    excluded: &[PathBuf],
    digest: Digest,
) -> Result<String> {
    digest_tree(chip, &chip.join("src"), digest, |path| {
        excluded.iter().any(|skip| path.starts_with(skip))
    })
}

pub fn behaviour_digest_in(
    chip: &Path,
    dir: &Path,
    output: &Path,
    digest: Digest,
) -> Result<String> {
    digest_tree(chip, dir, digest, |path| path == output)
}

fn digest_tree(
    chip: &Path,
    dir: &Path,
    mut digest: Digest,
    excluded: impl Fn(&Path) -> bool,
) -> Result<String> {
    let mut files = Map::new();
    source_files(chip, dir, &mut files)?;
    for (name, path) in files {
        if !excluded(&path) {
            let bytes = fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            let mut content = Vec::with_capacity(bytes.len());
            let mut offset = 0;
            while offset < bytes.len() {
                if bytes[offset..].starts_with(b"\r\n") {
                    offset += 1;
                }
                content.push(bytes[offset]);
                offset += 1;
            }
            digest.frame(name.as_bytes());
            digest.frame(&content);
        }
    }
    Ok(format!("{:016x}", digest.finish()))
}

pub fn action_lock(
    cpu: &str,
    source: &Path,
    actions: &Actions,
    behaviour: &str,
    previous: &str,
    trusted: Option<&str>,
) -> Result<String> {
    lock_actions(
        cpu,
        actions,
        &arm_digests(source, &actions.arms)?,
        behaviour,
        previous,
        trusted,
    )
}

fn compare_actions(
    cpu: &str,
    current: &Map<(&Revision, &str)>,
    previous: &str,
    label: &str,
) -> Result<()> {
    let mut seen = BTreeSet::new();
    for row in rows(previous) {
        let cols: Vec<_> = row.split_whitespace().collect();
        let [name, rev, prior] = cols.as_slice() else {
            return Err(format!("{label} {cpu}: bad actions.lock row: {row}"));
        };
        require(
            seen.insert(*name)
                && (valid_digest(prior) || (*name != BEHAVIOUR && *prior == "pending")),
            || format!("{label} {cpu}: invalid digest or duplicate row for {name}"),
        )?;
        let rev = revision_number(Some(rev))?;
        let &(revision, digest) = current
            .get(*name)
            .ok_or_else(|| format!("check 6: {label} {cpu}: missing row {name}"))?;
        require(revision.rev >= rev, || {
            format!(
                "check 6: {label} {cpu}: {name} revision decreased from {rev} to {}",
                revision.rev
            )
        })?;
        let approved = revision
            .same_continuation
            .as_ref()
            .is_some_and(|(hash, _)| hash == digest);
        require(
            (*prior == digest || revision.rev > rev || approved)
                && (*prior == "pending" || digest != "pending"),
            || {
                format!(
                    "check 6: {label} {cpu}: {name} digest changed to {digest}; bump its revision or give a same-continuation reason"
                )
            },
        )?;
    }
    Ok(())
}

pub(crate) fn lock_actions(
    cpu: &str,
    actions: &Actions,
    digests: &Map<String>,
    behaviour: &str,
    previous: &str,
    trusted: Option<&str>,
) -> Result<String> {
    let mut current: Map<_> = actions
        .arms
        .iter()
        .map(|(name, action)| {
            let digest = digests.get(name).map_or("pending", String::as_str);
            (name.clone(), (&action.revision, digest))
        })
        .collect();
    current.insert(BEHAVIOUR.into(), (&actions.behaviour, behaviour));
    compare_actions(cpu, &current, previous, "tree lock")?;
    if let Some(trusted) = trusted {
        require(rows(trusted).next().is_some(), || {
            format!("trusted base {cpu}: missing actions.lock rows")
        })?;
        compare_actions(cpu, &current, trusted, "trusted base")?;
    }
    let mut text = format!(
        "# {cpu} action revisions, source-arm digests and CPU behaviour digest (FNV-1a)\n# pending means the action body has yet to be implemented.\n",
    );
    writeln!(text, "{BEHAVIOUR} {} {behaviour}", actions.behaviour.rev).expect("write to String");
    current.remove(BEHAVIOUR);
    for (name, (revision, digest)) in current {
        writeln!(text, "{name} {} {digest}", revision.rev).expect("write to String");
    }
    Ok(text)
}

pub struct ContinuationLock {
    pub text: String,
    pub dispatch: String,
}

pub fn continuation_lock<'a>(
    cpu: &str,
    entries: impl IntoIterator<Item = (u16, &'a str, u64)>,
    previous: &str,
) -> Result<ContinuationLock> {
    let entries: Vec<_> = entries.into_iter().collect();
    let mut seen = std::collections::BTreeMap::new();
    let mut released = std::collections::BTreeMap::new();
    for row in rows(previous) {
        let cols: Vec<_> = row.split_whitespace().collect();
        let [status, id, name, digest, compatibility @ ..] = cols.as_slice() else {
            return Err(format!("bad continuations.lock row {row}"));
        };
        let id = id.parse::<u16>().map_err(|e| e.to_string())?;
        if *status == "released" {
            let handler = match compatibility {
                [] => None,
                [mode, rev, handler] if matches!(*mode, "migration" | "legacy") => {
                    require(
                        valid_digest(digest)
                            && handler.starts_with("resume_")
                            && handler
                                .bytes()
                                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_'),
                        || format!("invalid continuation handler in {row}"),
                    )?;
                    Some((*mode, revision_number(Some(rev))?, *handler))
                }
                _ => return Err(format!("invalid released continuation: {row}")),
            };
            require(
                released.insert((id, *name, *digest), handler).is_none(),
                || format!("duplicate released continuation: {row}"),
            )?;
        } else {
            require(
                compatibility.is_empty()
                    && matches!(*status, "current" | "retired")
                    && seen.insert(id, (*name, *digest)).is_none(),
                || format!("bad continuations.lock entry for {id}"),
            )?;
        }
    }
    let mut text = format!(
        "# {cpu} form id, stable name and continuation FNV-1a digest\n# Released rows are retained until a major-version boundary.\n",
    );
    for &(id, name, digest) in &entries {
        if let Some((prior_name, _)) = seen.remove(&id) {
            require(name == prior_name, || {
                format!("check 6: form id {id} belonged to {prior_name}")
            })?;
        }
        writeln!(text, "current {id} {name} {digest:016x}").expect("write to String");
    }
    for (id, (name, digest)) in seen {
        writeln!(text, "retired {id} {name} {digest}").expect("write to String");
    }
    // The type a file is decoded into, and the module of its handlers.
    let (state, handlers) = match cpu {
        "z80" => ("Z80State", "file"),
        "scc68070" => ("Scc68070Scalars", "scc68070"),
        _ => ("Scalars", "file"),
    };
    let args = if released.values().any(Option::is_some) {
        ("state", "address")
    } else {
        ("_state", "_address")
    };
    let (state_arg, address_arg) = args;
    let mut dispatch = format!(
        "#[rustfmt::skip]\npub(crate) fn resume_previous({state_arg}: &mut crate::{state}, {address_arg}: top_state::file::Continuation) -> Option<(u16, u16)> {{\n"
    );
    for ((id, name, digest), handler) in released {
        require(
            handler.is_some()
                || entries
                    .iter()
                    .any(|&(current_id, current_name, current_digest)| {
                        current_id == id
                            && current_name == name
                            && format!("{current_digest:016x}") == digest
                    }),
            || {
                format!(
                    "check 6: released continuation {id}/{name}/{digest} needs migration or legacy code"
                )
            },
        )?;
        write!(text, "released {id} {name} {digest}").expect("write to String");
        if let Some((mode, rev, handler)) = handler {
            write!(text, " {mode} {rev} {handler}").expect("write to String");
            writeln!(dispatch,"    if (address.form, address.digest, address.behaviour_rev) == ({id}, 0x{digest}, {rev}) {{ return crate::{handlers}::{handler}(state, address); }}").expect("write to String");
        }
        text.push('\n');
    }
    dispatch.push_str("    None\n}\n");
    Ok(ContinuationLock { text, dispatch })
}

/// Split the lock's first sections: MC68000, SCC68070 and Z80.
pub fn split_cpu_sections(source: &str) -> (&str, &str, &str) {
    let cut = |source, marker| {
        str::find(source, marker).map_or((source, ""), |offset| str::split_at(source, offset + 1))
    };
    let (source, z80) = cut(source, "\n# z80 ");
    let (m68000, scc68070) = cut(source, "\n# scc68070 ");
    (m68000, scc68070, z80)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn action_edit_requires_revision_or_justification() {
        let original = "// tablegen: Nop\nAct::Nop => Cond::Next,\n// tablegen: end";
        let changed = original.replace("Cond::Next", "run_nop()");
        let actions = parse_actions("behaviour_rev 1\nNop 2 Next").unwrap();
        let first = digest_arms(original, &actions.arms).unwrap();
        let second = digest_arms(&changed, &actions.arms).unwrap();
        let behaviour = "0000000000000000";
        let lock = |actions, digests, previous, trusted| {
            lock_actions("m68000", actions, digests, behaviour, previous, trusted)
        };
        let base = lock(&actions, &first, "", None).unwrap();
        assert_eq!(base, lock(&actions, &first, &base, Some(&base)).unwrap());
        assert!(lock(&actions, &second, &base, None).is_err());
        let rewritten = lock(&actions, &second, "", None).unwrap();
        assert!(lock(&actions, &second, &rewritten, Some(&base)).is_err());
        let bumped = parse_actions("behaviour_rev 1\nNop 3 Next").unwrap();
        assert!(lock(&bumped, &second, &base, Some(&base)).is_ok());
        let justified = parse_actions(&format!(
            "behaviour_rev 1\nNop 2 Next {} Formatting only",
            second["Nop"]
        ))
        .unwrap();
        assert!(lock(&justified, &second, &base, Some(&base)).is_ok());
        let lower = parse_actions("behaviour_rev 1\nNop 1 Next").unwrap();
        let rewritten = lock(&lower, &first, "", None).unwrap();
        let error = lock(&lower, &first, &rewritten, Some(&base)).unwrap_err();
        assert!(
            error.contains("trusted base m68000: Nop revision decreased"),
            "{error}"
        );
    }
}

#[cfg(test)]
mod released_file_tests {
    use super::continuation_lock;
    #[test]
    fn released_positions_require_current_digest_or_a_compiled_handler() {
        let rows = "released 7 Example 0123456789abcdef";
        let current = [(7, "Example", 5)];
        assert!(continuation_lock("z80", current, rows).is_err());
        for mode in ["migration", "legacy"] {
            let input = format!("{rows} {mode} 2 resume_example");
            let result = continuation_lock("z80", current, &input).unwrap();
            assert!(result.text.contains(&input));
            assert!(result.dispatch.contains("crate::file::resume_example("));
            assert!(result.dispatch.contains("0x0123456789abcdef, 2"));
        }
    }
}
