// SPDX-License-Identifier: MPL-2.0
//! Total decode and continuation identity of both profiles for the V810 phase engine.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write as _,
    path::Path,
};

use crate::{
    Output, locks,
    model::{Result, require},
    read,
    validate::Digest,
};

const PREDICATES: [u16; 16] = [
    0xf0f0, 0xff00, 0xaaaa, 0xffaa, 0xcccc, 0xffff, 0x3c3c, 0xbebe, 0x0f0f, 0x00ff, 0x5555, 0x0055,
    0x3333, 0x0000, 0xc3c3, 0x4141,
];

// Ordered phase contracts. Back edges return through a clock, bus receipt or
// architectural progress checkpoint. 'Applied' consumes a grant's result;
// following its edge cannot get back to that grant's 'Request'.
const FETCH: &str = "Boundary Alert AddressTrap -> Decode:Short/Long/Illegal | First/Tail: Cache:Hit/Refill/Bypass, fetch R16/R32, fill @2/@3, bypass tail @2";
const TRANSFER: &str = "Transfer:Clock -> Request -> Grant -> Complete(Applied) -> Consume -> NextBeat(new sequence) or Return";
const EXCEPTION: &str = "Exception:Regular/Duplex/Fatal/Interrupt/Nmi/Reset | fatal W32/W16+W16 @0 x3, complete before halt";
const PATHS: &[(&str, &str, &[&str])] = &[
    (
        "Simple",
        "Prepare -> Execute:Clock -> Commit/Exception -> Retire",
        &["Clock", "Commit", "Exception"],
    ),
    (
        "Branch",
        "Prepare -> predicate false @1 or taken @3 + ICE/bit1 -> Commit -> Retire",
        &["Clock", "Commit"],
    ),
    (
        "Redirect",
        "Prepare -> @3 + ICE/bit1 -> Commit -> Retire",
        &["Clock", "Commit"],
    ),
    (
        "Abortable",
        "Prepare -> Execute:Clock -> Abort after a completed clock before Commit/Exception -> Retire",
        &["Clock", "Abort", "Commit", "Exception"],
    ),
    (
        "Load",
        "Prepare -> @1 -> Bus memory R8/R16/R32 or R16+R16 -> Long @0/Load @1 or @3/Other @2 or @4 -> Commit -> Retire",
        &["Clock", "Bus", "Commit"],
    ),
    (
        "Store",
        "Prepare -> @1 -> Bus memory W8/W16/W32 or W16+W16 -> Store @1 or @3 -> Commit -> Retire",
        &["Clock", "Bus", "Commit"],
    ),
    (
        "Input",
        "Prepare -> @3 or @5 -> Bus I/O R8/R16/R32 or R16+R16, misaligned @3 no beat -> Commit -> Retire",
        &["Clock", "Bus", "Commit"],
    ),
    (
        "Output",
        "Prepare -> @1 -> Bus I/O W8/W16/W32 or W16+W16 -> Out @1 or @3 -> Commit -> Retire",
        &["Clock", "Bus", "Commit"],
    ),
    (
        "Interlocked",
        "Prepare -> @26 -> locked Bus memory R32 or R16+R16 -> locked W32 or W16+W16 -> Commit -> Retire",
        &["Clock", "Bus", "Commit"],
    ),
    (
        "Cache",
        "Prepare -> Execute:Clock -> Commit or Maintenance (Cache:Clear/Dump/Restore) -> R/W32 or 2xR/W16 @2 per beat -> next index (<384) -> Retire",
        &["Clock", "Maintenance", "Commit"],
    ),
    (
        "Search",
        "Prepare -> String:Clock -> Read R32 or 2xR16 @2 plus @1 -> Progress -> Abort/Commit or Read(next word)",
        &["Clock", "String", "Abort", "Commit"],
    ),
    (
        "String",
        "Prepare -> String:Clock -> read source then conditional destination R32 or 2xR16 @2 -> write W32 or 2xW16 @2 -> publish -> Abort/Commit or read/consume next word",
        &["Clock", "String", "Abort", "Commit"],
    ),
];

// These are the non-yielding edges of the phase engine. Repeated work in
// strings and maintenance reaches a separately clocked beat, and each
// retirement and IRQ decision exits advance(). The string substate whose
// source word expired can only move to a new source read.
const ZERO_EDGES: &[(&str, &str)] = &[
    ("Boundary", "FatalIssue"),
    ("First", "Tail"),
    ("First", "Prepare"),
    ("Tail", "Prepare"),
    ("Prepare", "Execute"),
    ("Prepare", "DataIssue"),
    ("Prepare", "StringStart"),
    ("Execute", "Retire"),
    ("Execute", "FatalIssue"),
    ("Execute", "CacheIssue"),
    ("DataApplied", "DataCommit"),
    ("DataApplied", "CaxiWriteIssue"),
    ("DataCommit", "Retire"),
    ("StringStart", "StringWork"),
    ("StringStart", "Retire"),
    ("StringBoundary", "StringWork"),
    ("StringWork", "StringReadIssue"),
    ("StringWork", "StringWriteIssue"),
    ("StringReadApplied", "StringWork"),
    ("StringReadApplied", "StringSearchClock"),
    ("CacheApplied", "CacheIssue"),
    ("CacheApplied", "Retire"),
    ("FatalApplied", "FatalIssue"),
];

// Enumerate the persistent stages of one sequence. A granted write can be
// applied only on the Grant -> Applied edge. The next physical beat always
// leaves this sequence, even when both halves have the same emulated time.
const RECEIPT_EDGES: &[(u8, u8, u8)] = &[
    (0, 1, 0), // post
    (1, 2, 0), // grant
    (2, 3, 1), // apply
    (3, 4, 0), // consume and end this sequence
];

fn verify_paths() -> Result<()> {
    for &(root, _) in ZERO_EDGES {
        let mut pending = vec![(root, 0)];
        while let Some((phase, distance)) = pending.pop() {
            require(distance <= ZERO_EDGES.len(), || {
                fail("zero-time phase cycle")
            })?;
            pending.extend(
                ZERO_EDGES
                    .iter()
                    .filter(|(from, _)| *from == phase)
                    .map(|&(_, to)| (to, distance + 1)),
            );
        }
    }
    let mut pending = vec![(0, 0)];
    while let Some((phase, writes)) = pending.pop() {
        let mut has_next = false;
        for &(from, to, applies) in RECEIPT_EDGES.iter().filter(|(from, _, _)| *from == phase) {
            require(from < to && writes + applies <= 1, || {
                fail("repeated applied write or receipt cycle")
            })?;
            pending.push((to, writes + applies));
            has_next = true;
        }
        require(has_next || (phase == 4 && writes == 1), || {
            fail("receipt dropped before write completion")
        })?;
    }
    Ok(())
}

struct Form<'a> {
    id: u16,
    selector: &'a str,
    name: &'a str,
    mnemonic: &'a str,
    format: &'a str,
    clocks: u8,
    flags: &'a str,
    path: &'a str,
    class: &'a str,
    implicit: &'a str,
    row: &'a str,
}

impl<'a> Form<'a> {
    fn parse(row: &'a str) -> Result<Self> {
        let parts: Vec<_> = row.split_ascii_whitespace().collect();
        let [
            id,
            selector,
            name,
            mnemonic,
            format,
            clocks,
            flags,
            path,
            class,
            implicit,
        ] = parts[..]
        else {
            return Err(format!("invalid V810 form: {row}"));
        };
        Ok(Self {
            id: id.parse::<u16>().map_err(|e| e.to_string())?,
            clocks: clocks.parse::<u8>().map_err(|e| e.to_string())?,
            selector,
            name,
            mnemonic,
            format,
            flags,
            path,
            class,
            implicit,
            row,
        })
    }

    fn long(&self) -> bool {
        matches!(self.format, "IV" | "V" | "VI" | "VII")
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Selector {
    Form(usize),
    String,
    Float,
}

struct Tables {
    primary: [Selector; 64],
    string: [usize; 32],
    float: [usize; 64],
}

fn fail(message: &str) -> String {
    format!("V810: {message}")
}

/// Selector groups that only the NVC profile has, with the common group each
/// one extends.
const NVC_GROUPS: [(&str, &str); 2] = [("N", "P"), ("G", "F")];

fn tables(forms: &[Form<'_>], nvc: bool) -> Result<Tables> {
    require(
        forms
            .first()
            .is_some_and(|f| f.id == 0 && f.name == "IllegalShort" && !f.long())
            && forms
                .get(1)
                .is_some_and(|f| f.id == 1 && f.name == "IllegalLong" && f.long()),
        || fail("missing illegal outcomes"),
    )?;
    let mut dispatched = [None; 64];
    let mut strings = [None; 32];
    let mut floats = [None; 64];
    let mut masks = Vec::new();
    let mut names = BTreeSet::new();
    for (index, f) in forms.iter().enumerate() {
        require(
            names.insert(f.name)
                && (index == 0 || f.id > forms[index - 1].id)
                && f.clocks > 0
                && PATHS.iter().any(|(path, _, _)| *path == f.path),
            || fail(f.row),
        )?;
        let (mut group, code) = f.selector.split_at(1);
        if let Some((_, common)) = NVC_GROUPS.iter().find(|(own, _)| *own == group) {
            if !nvc {
                continue;
            }
            group = common;
        }
        if group == "-" {
            require(index <= 1, || {
                fail("only illegal forms may be selector defaults")
            })?;
            continue;
        }
        let code = usize::from(u8::from_str_radix(code, 16).map_err(|e| e.to_string())?);
        match group {
            "P" if code < 64 => {
                let (mask, base, span) = if f.format == "III" {
                    (0xe000, code & !7, 8)
                } else {
                    (0xfc00, code, 1)
                };
                require(code == base, || fail("branch mask must start at its base"))?;
                masks.push((mask, base << 10, index));
                for slot in &mut dispatched[base..base + span] {
                    require(slot.replace(Selector::Form(index)).is_none(), || {
                        fail("overlapping primary rows")
                    })?;
                }
            }
            "S" if code < 32 => require(strings[code].replace(index).is_none(), || {
                fail("duplicate BSTR selector")
            })?,
            "F" if code < 64 => require(floats[code].replace(index).is_none(), || {
                fail("duplicate FPP selector")
            })?,
            _ => return Err(fail(f.row)),
        }
    }
    require(
        dispatched[0x1f].replace(Selector::String).is_none()
            && dispatched[0x3e].replace(Selector::Float).is_none(),
        || fail("primary row shadows an extension selector"),
    )?;
    let tables = Tables {
        primary: dispatched.map(|slot| slot.unwrap_or(Selector::Form(0))),
        string: strings.map(|slot| slot.unwrap_or(0)),
        float: floats.map(|slot| slot.unwrap_or(1)),
    };
    validate(forms, &tables, &masks, nvc)?;
    Ok(tables)
}

fn validate(
    forms: &[Form<'_>],
    tables: &Tables,
    masks: &[(usize, usize, usize)],
    nvc: bool,
) -> Result<()> {
    let mut seen = BTreeSet::new();
    for a in 0..=usize::from(u16::MAX) {
        let primary = a / 1024;
        let x = a % 32;
        let y = (a / 32) % 32;
        let mut matched = masks.iter().filter(|&(mask, value, _)| a & mask == *value);
        let one = matched.next().map(|&(_, _, index)| Selector::Form(index));
        let expected = match primary {
            0x1f => Selector::String,
            0x3e => Selector::Float,
            _ => one.unwrap_or(Selector::Form(0)),
        };
        require(
            matched.next().is_none()
                && expected == tables.primary[primary]
                && x == a & 31
                && y == (a >> 5) & 31,
            || fail("primary mask or operand extraction"),
        )?;
        let form = match expected {
            Selector::Form(form) => form,
            Selector::String => tables.string[x],
            Selector::Float => continue,
        };
        let hole = matches!(primary, 0x1b | 0x32 | 0x36)
            || (!nvc && matches!(primary, 0x16 | 0x1e))
            || (primary == 0x1f && !matches!(x, 0..=3 | 8..=15));
        let long = matches!(primary, 0x28..=0x31 | 0x33..=0x35 | 0x37..=0x3f);
        require((form == 0) == hole && forms[form].long() == long, || {
            fail("primary legality or length")
        })?;
        if primary & 0x38 == 0x20 {
            let code = (a >> 9) & 15;
            let raw = i32::try_from(a & 0x1fe).expect("nine-bit field");
            let expected = if a & 0x100 == 0 { raw } else { raw - 512 };
            require(
                a / 512 % 16 == code && sx(raw, 9) == expected && forms[form].format == "III",
                || fail("branch fields"),
            )?;
        }
        seen.insert(form);
    }
    for b in 0..=usize::from(u16::MAX) {
        let selector = b / 1024;
        let form = tables.float[b >> 10];
        require(
            (form != 1)
                == (matches!(selector, 0 | 2..=7 | 11) || (nvc && matches!(selector, 8..=10 | 12)))
                && forms[form].long(),
            || fail("FPP legality, RFU bits, or extension length"),
        )?;
        seen.insert(form);
    }
    let reachable = forms
        .iter()
        .filter(|f| {
            nvc || NVC_GROUPS
                .iter()
                .all(|(own, _)| !f.selector.starts_with(own))
        })
        .count();
    require(seen.len() == reachable, || fail("unreachable form"))?;
    validate_fields()
}

/// Sign extension and branch conditions, the same in both profiles.
fn validate_fields() -> Result<()> {
    for (bits, expected) in [
        (0, 0),
        (1, 0),
        (0x1ff_ffff, 33_554_430),
        (0x200_0000, -33_554_432),
        (0x3ff_ffff, -2),
    ] {
        let high = bits >> 16;
        let low = bits & 0xffff;
        require(sx((high << 16) | (low & !1), 26) == expected, || {
            fail("relative displacement")
        })?;
    }
    for raw in 0..32 {
        require(sx(raw, 5) == if raw < 16 { raw } else { raw - 32 }, || {
            fail("imm5")
        })?;
    }
    for raw in [0, 1, 0x7fff, 0x8000, 0xffff] {
        require(
            sx(raw, 16) == if raw < 0x8000 { raw } else { raw - 0x1_0000 },
            || fail("imm16"),
        )?;
    }
    for flags in 0..16 {
        let (z, s, ov, cy) = (
            flags & 1 != 0,
            flags & 2 != 0,
            flags & 4 != 0,
            flags & 8 != 0,
        );
        let low = [ov, cy, z, cy || z, s, true, s != ov, s != ov || z];
        for (code, mask) in PREDICATES.into_iter().enumerate() {
            require(
                (mask & (1 << flags) != 0) == (low[code & 7] ^ (code >= 8)),
                || fail("branch/SETF truth table"),
            )?;
        }
    }
    Ok(())
}

fn sx(raw: i32, width: u32) -> i32 {
    (raw << (32 - width)) >> (32 - width)
}

pub(crate) fn split(lock: &str) -> (&str, &str) {
    lock.find("\n# v810 ")
        .map_or((lock, ""), |i| lock.split_at(i + 1))
}

fn lock_digests(
    chip: &Path,
    actions: &locks::Actions,
    forms: &[Form<'_>],
) -> Result<BTreeMap<String, String>> {
    let execute_paths: BTreeSet<_> = forms
        .iter()
        .flat_map(|f| {
            PATHS
                .iter()
                .filter(move |(path, _, _)| *path == f.path)
                .flat_map(|(_, _, cases)| cases.iter().copied())
        })
        .collect();
    let mut result = BTreeMap::new();
    for (name, conditions, sources) in [
        (
            "Decode",
            &["Short", "Long", "Illegal"][..],
            &["decode.rs"][..],
        ),
        (
            "Execute",
            &execute_paths.into_iter().collect::<Vec<_>>(),
            &["execute.rs", "float.rs", "psw.rs"],
        ),
        (
            "Transfer",
            &["Clock", "Request", "Grant", "Complete", "NextBeat"],
            &["bus.rs", "cpu.rs"],
        ),
        (
            "String",
            &["Clock", "Read", "Write", "Progress", "Commit", "Abort"],
            &["string.rs"],
        ),
        (
            "Cache",
            &["Hit", "Refill", "Bypass", "Clear", "Dump", "Restore"],
            &["cache.rs"],
        ),
        (
            "Exception",
            &["Regular", "Duplex", "Fatal", "Interrupt", "Nmi", "Reset"],
            &["cpu.rs"],
        ),
    ] {
        let action = actions.arms.get(name).ok_or_else(|| fail(name))?;
        require(
            action
                .conds
                .iter()
                .map(String::as_str)
                .collect::<BTreeSet<_>>()
                == conditions.iter().copied().collect(),
            || fail(&format!("action {name} has wrong outcomes")),
        )?;
        let mut digest = Digest::new();
        for src in sources {
            digest.frame(
                read(&chip.join("src").join(src))?
                    .replace("\r\n", "\n")
                    .as_bytes(),
            );
        }
        for condition in &action.conds {
            digest.frame(condition.as_bytes());
        }
        result.insert(name.to_owned(), format!("{:016x}", digest.finish()));
    }
    require(actions.arms.len() == result.len(), || {
        fail("unknown action")
    })?;
    Ok(result)
}

/// Continuation identity of one form: its row, the phase edges, its ordered
/// path contracts and the revision of every action. The action source text is
/// left out. `actions.lock` guards it, and an edit that keeps the continuation
/// must not reject a state saved in the middle of an instruction.
fn form_digest(form: &Form<'_>, actions: &locks::Actions) -> u64 {
    let mut digest = Digest::new();
    digest.frame(form.row.as_bytes());
    for (from, to) in ZERO_EDGES {
        digest.frame(from.as_bytes());
        digest.frame(to.as_bytes());
    }
    for &(from, to, applies) in RECEIPT_EDGES {
        digest.frame(&[from, to, applies]);
    }
    for graph in [
        FETCH,
        TRANSFER,
        EXCEPTION,
        PATHS
            .iter()
            .find(|(path, _, _)| *path == form.path)
            .unwrap()
            .1,
    ] {
        digest.frame(graph.as_bytes());
    }
    for (name, action) in &actions.arms {
        digest.frame(name.as_bytes());
        digest.frame(&action.revision.rev.to_be_bytes());
    }
    digest.finish()
}

fn emit(
    forms: &[Form<'_>],
    tables: &Tables,
    nvc: &Tables,
    digests: &[u64],
    revision: u16,
) -> String {
    let mut out = format!(
        "// SPDX-License-Identifier: MPL-2.0\n// Generated by tablegen.\npub const BEHAVIOUR_REV: u16 = {revision};\n"
    );
    out.push_str("/// Stable form identifiers of every profile.\n#[derive(Clone, Copy, Debug, Eq, PartialEq)]\n#[repr(u16)]\npub enum Op {\n");
    for f in forms {
        writeln!(out, "    {} = {},", f.name, f.id).unwrap();
    }
    out.push_str("}\nimpl Op {\n    /// Static metadata for this instruction form.\n    #[must_use]\n    pub const fn form(self) -> Form {\n        FORMS[self as usize]\n    }\n    /// Digest of the stable continuation path and its action revisions.\n    #[must_use]\n    pub const fn continuation_digest(self) -> u64 {\n        DIGESTS[self as usize]\n    }\n}\n");
    // Indexed by form id. No `Op` names a gap, so any row can fill it.
    let count = forms.iter().map(|f| usize::from(f.id)).max().unwrap_or(0) + 1;
    let rows: Vec<_> = (0..count)
        .map(|id| forms.iter().position(|f| usize::from(f.id) == id))
        .collect();
    writeln!(out, "#[rustfmt::skip]\nconst FORMS: &[Form; {count}] = &[").unwrap();
    for row in &rows {
        let f = &forms[row.unwrap_or(0)];
        writeln!(out, "    Form {{ op: Op::{}, mnemonic: {:?}, format: Format::{}, clocks: {}, flags: Flags::{}, path: Path::{}, class: Class::{}, implicit: Implicit::{} }},",
            f.name, f.mnemonic, f.format, f.clocks, f.flags, f.path, f.class, f.implicit).unwrap();
    }
    writeln!(
        out,
        "];\n#[rustfmt::skip]\nconst DIGESTS: &[u64; {count}] = &["
    )
    .unwrap();
    for row in &rows {
        let hex = format!("{:016x}", row.map_or(0, |row| digests[row]));
        writeln!(
            out,
            "    0x{}_{}_{}_{},",
            &hex[..4],
            &hex[4..8],
            &hex[8..12],
            &hex[12..]
        )
        .unwrap();
    }
    out.push_str("];\n");
    for (name, primary) in [("PRIMARY", tables.primary), ("NVC_PRIMARY", nvc.primary)] {
        writeln!(out, "pub(crate) const {name}: [Selector; 64] = [").unwrap();
        for selector in primary {
            match selector {
                Selector::Form(index) => {
                    writeln!(out, "    Selector::Form(Op::{}),", forms[index].name)
                }
                Selector::String => writeln!(out, "    Selector::String,"),
                Selector::Float => writeln!(out, "    Selector::Float,"),
            }
            .unwrap();
        }
        out.push_str("];\n");
    }
    for (name, table) in [
        ("STRING", tables.string.as_slice()),
        ("FLOAT", tables.float.as_slice()),
        ("NVC_FLOAT", nvc.float.as_slice()),
    ] {
        writeln!(
            out,
            "#[rustfmt::skip]\n{}const {name}: [Op; {}] = [",
            if name == "STRING" { "" } else { "pub(crate) " },
            table.len()
        )
        .unwrap();
        for chunk in table.chunks(4) {
            out.push_str("    ");
            for index in chunk {
                write!(out, "Op::{}, ", forms[*index].name).unwrap();
            }
            out.pop();
            out.push('\n');
        }
        out.push_str("];\n");
    }
    out.push_str("#[rustfmt::skip]\nconst PREDICATES: [u16; 16] = [\n");
    for masks in PREDICATES.chunks(8) {
        out.push_str("    ");
        for bits in masks {
            write!(out, "0x{bits:04x}, ").unwrap();
        }
        out.pop();
        out.push('\n');
    }
    out.push_str("];\n");
    out
}

pub(crate) fn generate(
    root: &Path,
    old: &str,
    previous: &str,
    base: Option<&str>,
) -> Result<Output> {
    verify_paths()?;
    let chip = root.join("crates/top-v810");
    let file = chip.join("src/generated.rs");
    let source = read(&chip.join("forms.txt"))?;
    let forms = source
        .lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(Form::parse)
        .collect::<Result<Vec<_>>>()?;
    let nvc = tables(&forms, true)?;
    let tables = tables(&forms, false)?;
    require(nvc.string == tables.string, || {
        fail("profiles share the BSTR selectors")
    })?;
    let actions = locks::parse_actions(&read(&chip.join("actions.txt"))?)?;
    let action_digests = lock_digests(&chip, &actions, &forms)?;
    let graphs: Vec<_> = forms
        .iter()
        .map(|form| form_digest(form, &actions))
        .collect();
    // Reject reintroduction even under the same name. The shared formatter
    // preserves rows for which no new implementation is supplied.
    for row in previous
        .lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
    {
        let fields: Vec<_> = row.split_ascii_whitespace().collect();
        if let [status, id, name, _, rest @ ..] = fields.as_slice() {
            let id = id.parse::<u16>().map_err(|e| e.to_string())?;
            require(rest.is_empty(), || {
                fail("V810 requires explicit legacy dispatch support")
            })?;
            require(
                forms.iter().all(|f| {
                    (f.id != id && f.name != *name)
                        || (*status != "retired" && f.id == id && f.name == *name)
                }),
                || fail("retired or renamed form identity"),
            )?;
        }
    }
    let continuation = locks::continuation_lock(
        "v810",
        forms
            .iter()
            .zip(&graphs)
            .map(|(f, digest)| (f.id, f.name, *digest)),
        previous,
    )?;
    let generated = emit(&forms, &tables, &nvc, &graphs, actions.behaviour.rev);
    let mut digest = Digest::new();
    digest.frame(generated.as_bytes());
    let behaviour = locks::behaviour_digest(&chip, &file, digest)?;
    let actions = locks::lock_actions("v810", &actions, &action_digests, &behaviour, old, base)?;
    Ok(Output {
        file,
        generated,
        actions,
        continuations: continuation.text,
        summary: format!(
            "v810: 65536 first halfwords, 32 BSTR selectors, 64 FPP selectors, {} forms",
            forms.len()
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn form_digest_follows_revisions_not_source_text() {
        let form = Form::parse("16 P00 Mov MOV I 1 Keep Simple Other None").unwrap();
        let digest = |actions: &str| {
            let actions = format!("behaviour_rev 1\n{actions}");
            form_digest(&form, &locks::parse_actions(&actions).unwrap())
        };
        let base = digest("Cache 1 Hit");
        // An approved source edit keeps the revision and names the new digest.
        assert_eq!(base, digest("Cache 1 Hit 0123456789abcdef Moved a helper."));
        assert_ne!(base, digest("Cache 2 Hit"));
        assert_ne!(base, digest("Fetch 1 Hit"));
    }
}
