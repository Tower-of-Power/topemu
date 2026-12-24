// SPDX-License-Identifier: MPL-2.0
use crate::locks::parse_actions;
use crate::model::{Description, Extract, Map, Term, signature, totals};
use crate::validate::{validate, verify_actions};

const DESCRIPTION: &str = include_str!("../../../crates/top-m68000/microprogram.json");
const EXTRACT: &str = include_str!("../../../docs/specs/md/m68000.extract.json");
const ACTIONS: &str = include_str!("../../../crates/top-m68000/actions.txt");

fn inputs() -> (Description, Extract) {
    (
        serde_json::from_str(DESCRIPTION).unwrap(),
        serde_json::from_str(EXTRACT).unwrap(),
    )
}

fn code<'a>(desc: &'a mut Description, form: &str) -> &'a mut String {
    &mut desc
        .forms
        .iter_mut()
        .find(|f| f.name == form)
        .unwrap()
        .paths
        .get_mut("normal")
        .unwrap()
        .code
}

fn reject(desc: &Description, extract: &Extract, expected: &str) {
    let Err(error) = validate(desc, extract, &Map::new(), 1) else {
        panic!("mutation was accepted");
    };
    assert!(error.contains(expected), "{error}");
}

fn timing(s: &str) -> Vec<crate::model::Run> {
    signature(&Term::parse(s, false).unwrap())
}

#[test]
fn rejects_swapped_read_and_write_with_equal_totals() {
    let (mut desc, extract) = inputs();
    let code = code(&mut desc, "ADDI.W.ind");
    let before = timing(code);
    *code = code.replace("rw/", "ww/").replace("!ww/", "!rw/");
    let printed = &extract.sequences["p rw p !ww"];
    totals(&before, printed).unwrap();
    totals(&timing(code), printed).unwrap();
    reject(&desc, &extract, "check 2: ordered events differ");
}

#[test]
fn rejects_reversed_movem_iteration_with_equal_totals() {
    let (mut desc, extract) = inputs();
    let code = code(&mut desc, "MOVEM-store.L.pre");
    let before = timing(code);
    *code = code.replace("wl/", "wh/").replace("+wh/", "+wl/");
    let printed = &extract.sequences["p wl+wh*k !p"];
    totals(&before, printed).unwrap();
    totals(&timing(code), printed).unwrap();
    reject(&desc, &extract, "check 2: ordered events differ");
}

#[test]
fn rejects_poll_moved_across_idle_with_equal_totals() {
    let (mut desc, extract) = inputs();
    let code = code(&mut desc, "EXG8.L");
    let before = timing(code);
    *code = code.replace("!p/", "p/").replace(" i/", " !i/");
    let printed = &extract.sequences["!p i"];
    totals(&before, printed).unwrap();
    totals(&timing(code), printed).unwrap();
    reject(&desc, &extract, "check 2: ordered events differ");
}

#[test]
fn rejects_missing_opcode() {
    let (mut desc, extract) = inputs();
    desc.forms.retain(|f| f.name != "NOP.-");
    reject(&desc, &extract, "check 1: missing opcode 4e71");
}

#[test]
fn rejects_two_bus_cycles_in_one_step() {
    let (mut desc, extract) = inputs();
    let code = code(&mut desc, "NOP.-");
    *code = code.replace("!p/", "!p&rw/");
    reject(&desc, &extract, "check 3: multiple cycles");
}

#[test]
fn rejects_misdeclared_sample_contract() {
    let (mut desc, extract) = inputs();
    desc.forms
        .iter_mut()
        .find(|f| f.name == "NOP.-")
        .unwrap()
        .paths
        .get_mut("normal")
        .unwrap()
        .contract = crate::model::Contract::PollC;
    reject(&desc, &extract, "check 4: PollC");
}

#[test]
fn rejects_undefined_unused_and_misdeclared_actions() {
    let (desc, extract) = inputs();
    let program = validate(&desc, &extract, &Map::new(), 1).unwrap();
    let actions = parse_actions(ACTIONS).unwrap().arms;
    let mut declarations: Map<_> = actions
        .into_iter()
        .map(|(name, act)| (name, (act.revision.rev, act.conds)))
        .collect();
    verify_actions(&program.actions, &declarations).unwrap();

    let key = declarations.first_key_value().unwrap().0.clone();
    let value = declarations.remove(&key).unwrap();
    let error = verify_actions(&program.actions, &declarations).unwrap_err();
    assert!(error.contains("check 5: undefined action"));

    declarations.insert(key.clone(), value.clone());
    declarations.insert("Unused".into(), value.clone());
    let error = verify_actions(&program.actions, &declarations).unwrap_err();
    assert!(error.contains("check 5: unused action"));

    declarations.remove("Unused");
    declarations.insert(key, (value.0, ["WrongCond".into()].into()));
    let error = verify_actions(&program.actions, &declarations).unwrap_err();
    assert!(error.contains("check 5:") && error.contains("WrongCond"));
}

#[test]
fn matches_counted_loops_and_uses_independent_reference() {
    assert_eq!(timing("i/Decision i/Iteration*k-1 !p"), timing("i*k !p"));
    assert_ne!(timing("p wh+wl*k !p"), timing("p wh*k wl*k !p"));
    assert_ne!(timing("p fh+fl*k fw !p"), timing("p rh+rl*k rw !p"));
    assert_ne!(timing("p wb !p"), timing("p ww !p"));
}

#[test]
fn deterministic_generation_and_stable_form_ids() {
    let (mut desc, extract) = inputs();
    let actions = parse_actions(ACTIONS).unwrap().arms;
    let revs = actions
        .into_iter()
        .map(|(name, act)| (name, act.revision.rev))
        .collect();
    let first = validate(&desc, &extract, &revs, 1).unwrap();
    let (first_source, first_behaviour) = super::emit::source(&first).unwrap().0.finish();
    desc.forms.reverse();
    let second = validate(&desc, &extract, &revs, 1).unwrap();
    let (second_source, second_behaviour) = super::emit::source(&second).unwrap().0.finish();
    assert_eq!(first_source, second_source);
    assert_eq!(first_behaviour.finish(), second_behaviour.finish());
    assert_eq!(
        first.entries[usize::from(first.decode[0x4e71])].name,
        "NOP.-"
    );
    assert_eq!(
        first.entries[usize::from(first.decode[0x4afc])].name,
        "ILLEGAL"
    );
    assert_eq!(
        first.entries[usize::from(first.decode[0xa000])].name,
        "lineA.-"
    );
    assert_eq!(
        first.entries[usize::from(first.decode[0xffff])].name,
        "lineF.-"
    );
}

#[test]
fn rejects_poll_moved_between_equal_fetches_on_opposite_sides_of_idle() {
    let (mut desc, extract) = inputs();
    let entry = code(&mut desc, "@trace");
    let before = timing(entry);
    *entry = entry.replace("!p/", "p/").replace(" p:t/", " !p:t/");
    let expected = &extract.sequences["i i wPCl wSR wPCh vh vl p i !p"];
    totals(&before, expected).unwrap();
    totals(&timing(entry), expected).unwrap();
    reject(&desc, &extract, "check 2: ordered events differ");
}

#[test]
fn rejects_duplicate_outcome_keys() {
    let duplicate = DESCRIPTION.replacen(
        r#""paths":{"normal":"#,
        r#""paths":{"normal":{"contract":"PollA","code":"!p","totals":[4,1,0]},"normal":"#,
        1,
    );
    let Err(error) = serde_json::from_str::<Description>(&duplicate) else {
        panic!("duplicate path key was accepted");
    };
    assert!(error.to_string().contains("duplicate key normal"));
}

#[test]
fn class_b_write_polls_without_shifting_the_queue() {
    use crate::model::{INL, Kind, Op, POLL, SHIFT};

    let fetch = Op::parse("p/Prefetch/-/-").unwrap();
    let write = Op::parse("!ww/Write/-/-").unwrap();
    assert_ne!(fetch.flags & SHIFT, 0);
    assert_eq!((write.kind, write.flags), (Kind::WriteWord, POLL | INL));
}

struct LockFixture(std::path::PathBuf);

impl LockFixture {
    fn new(cpu: &str) -> Self {
        static COUNT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let repo = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let count = COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let name = format!("tablegen-lock-{}-{cpu}-{count}", std::process::id());
        let path = std::env::temp_dir().join(name);
        std::fs::create_dir(&path).unwrap();
        let fixture = Self(path);
        for input in [
            format!("crates/top-{cpu}/microprogram.json"),
            format!("crates/top-{cpu}/actions.txt"),
            format!("crates/top-{cpu}/src/actions.rs"),
            format!("docs/specs/md/{cpu}.extract.json"),
        ] {
            let target = fixture.0.join(&input);
            std::fs::create_dir_all(target.parent().unwrap()).unwrap();
            std::fs::copy(repo.join(input), target).unwrap();
        }
        fixture
    }

    fn generate(
        &self,
        cpu: &str,
        prior: &str,
        trusted: Option<&str>,
    ) -> Result<crate::Output, String> {
        crate::generate(&self.0, cpu, prior, "", trusted, false).map(|output| output.unwrap())
    }
}

impl Drop for LockFixture {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).expect("remove lock fixture");
    }
}

#[test]
fn both_cpu_locks_cover_helpers_and_enforce_the_trusted_revision() {
    for cpu in ["m68000", "z80"] {
        let fixture = LockFixture::new(cpu);
        let chip = fixture.0.join(format!("crates/top-{cpu}"));
        let helper = chip.join("src/nested/helper");
        std::fs::create_dir(helper.parent().unwrap()).unwrap();
        std::fs::write(&helper, "fn value() -> u8 { 1 }\n").unwrap();
        let base = fixture.generate(cpu, "", None).unwrap();

        // CRLF does not change the digest, and the generated output cannot feed
        // back into its own lock even if it exists on disk.
        std::fs::write(&helper, "fn value() -> u8 { 1 }\r\n").unwrap();
        std::fs::write(&base.file, "stale generated content\n").unwrap();
        let normalized = fixture.generate(cpu, &base.actions, None).unwrap();
        assert_eq!(normalized.actions, base.actions);

        for edit in [
            "fn value() -> u8 { 2 }\n",
            "fn value() -> u8 { 1 }\n// comment only\n",
        ] {
            std::fs::write(&helper, edit).unwrap();
            let error = fixture.generate(cpu, &base.actions, None).err().unwrap();
            assert!(
                error.contains("tree lock") && error.contains("behaviour_rev digest changed"),
                "{error}"
            );
            let rewritten = fixture.generate(cpu, "", None).unwrap();
            assert_ne!(rewritten.actions, base.actions);
            assert_eq!(rewritten.continuations, base.continuations);
            let error = fixture
                .generate(cpu, &rewritten.actions, Some(&base.actions))
                .err()
                .unwrap();
            assert!(
                error.contains("trusted base") && error.contains("behaviour_rev digest changed"),
                "{error}"
            );
        }

        let actions_path = chip.join("actions.txt");
        let declarations = std::fs::read_to_string(&actions_path).unwrap();
        let rewritten = fixture.generate(cpu, "", None).unwrap();
        let (revision, digest) = rewritten
            .actions
            .lines()
            .find_map(|line| line.strip_prefix("behaviour_rev "))
            .and_then(|row| row.split_once(' '))
            .unwrap();
        let current = format!("behaviour_rev {revision}");
        let wrong_approval = declarations.replace(
            &current,
            &format!("{current} 0000000000000000 Comment only"),
        );
        std::fs::write(&actions_path, wrong_approval).unwrap();
        assert!(
            fixture
                .generate(cpu, &rewritten.actions, Some(&base.actions))
                .is_err()
        );
        let approved = declarations.replace(&current, &format!("{current} {digest} Comment only"));
        std::fs::write(&actions_path, approved).unwrap();
        let approved = fixture
            .generate(cpu, &rewritten.actions, Some(&base.actions))
            .unwrap();
        assert_eq!(approved.continuations, base.continuations);

        let next = revision.parse::<u16>().unwrap() + 1;
        let bumped_revision = format!("behaviour_rev {next}");
        std::fs::write(
            &actions_path,
            declarations.replace(&current, &bumped_revision),
        )
        .unwrap();
        let bumped = fixture
            .generate(cpu, &base.actions, Some(&base.actions))
            .unwrap();
        assert!(
            bumped
                .actions
                .contains(&format!("{bumped_revision} {digest}"))
        );
        assert_eq!(
            base.continuations.lines().count(),
            bumped.continuations.lines().count()
        );
        for (before, after) in base.continuations.lines().zip(bumped.continuations.lines()) {
            if before.starts_with("current ") {
                let (before_form, before_hash) = before.rsplit_once(' ').unwrap();
                let (after_form, after_hash) = after.rsplit_once(' ').unwrap();
                assert_eq!(before_form, after_form);
                assert_ne!(before_hash, after_hash, "{cpu} {before_form}");
            }
        }

        std::fs::write(&actions_path, declarations).unwrap();
        let error = fixture
            .generate(cpu, &rewritten.actions, Some(&bumped.actions))
            .err()
            .unwrap();
        assert!(
            error.contains("trusted base") && error.contains("behaviour_rev revision decreased"),
            "{error}"
        );
    }
}

#[test]
fn m68000_decode_is_covered_by_the_behaviour_digest() {
    let (desc, extract) = inputs();
    let mut program = validate(&desc, &extract, &Map::new(), 1).unwrap();
    let (_, before) = crate::emit::source(&program).unwrap().0.finish();
    program.decode.swap(0x4e71, 0x4afc);
    let (_, after) = crate::emit::source(&program).unwrap().0.finish();
    assert_ne!(before.finish(), after.finish());
}

#[test]
fn inserting_a_condition_keeps_the_existing_saved_ids() {
    use crate::{emit::condition_enum, model::Map};
    let mut ids = Map::from([("Next".into(), 0), ("Taken".into(), 1)]);
    let mut actions = Map::from([("Branch".into(), ["Next".into(), "Taken".into()].into())]);
    let before = condition_enum(&ids, &actions).unwrap();
    actions.get_mut("Branch").unwrap().insert("Earlier".into());
    assert!(condition_enum(&ids, &actions).is_err());
    ids.insert("Earlier".into(), 1);
    assert!(condition_enum(&ids, &actions).is_err());
    ids.insert("Earlier".into(), 40);
    let after = condition_enum(&ids, &actions).unwrap();
    for row in [
        "Next = 0,",
        "Taken = 1,",
        "0 => Some(Self::Next),",
        "1 => Some(Self::Taken),",
    ] {
        assert!(before.contains(row));
        assert!(
            after.contains(row),
            "changed an existing id after insertion: {row}"
        );
    }
    assert!(after.contains("40 => Some(Self::Earlier),"));
}

/// ADR-0007 §12.1: one crate, two processors. No source file is in neither
/// digest, and an edit moves the digest of each processor it can reach.
#[test]
fn a_bad_row_of_the_left_out_directories_is_refused_with_its_line() {
    let read = |row: &str| {
        let source = format!("# a comment\n\n{row}\nz80 top-z80 src/other\n");
        crate::locks::left_out_in(&source, "m68000")
            .map(|found| found.into_iter().map(str::to_owned).collect::<Vec<_>>())
    };
    assert_eq!(
        read("m68000 top-m68000 src/scc68070").unwrap(),
        ["src/scc68070"]
    );
    for row in [
        "m68000 top-m68000",
        "m68000 top-m68000 src/scc68070 more",
        "m68000 top-m68000 scc68070",
        "m68000 top-m68000 tests/scc68070",
        "m68000 top-m68000 src/",
    ] {
        let error = read(row).unwrap_err();
        assert!(error.starts_with("left-out.txt: line 3: "), "{error}");
    }
}

#[test]
fn the_scc68070_section_hashes_the_whole_tree_and_the_m68000_skips_its_directory() {
    let fixture = LockFixture::new("m68000");
    let chip = fixture.0.join("crates/top-m68000");
    let repo = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../crates/top-m68000");
    for input in ["scc68070.json", "scc68070.actions.txt", "scc68070.long.txt"] {
        std::fs::copy(repo.join(input), chip.join(input)).unwrap();
    }
    let clocks = "docs/specs/cdi/scc68070-clocks.tsv";
    std::fs::create_dir_all(fixture.0.join("docs/specs/cdi")).unwrap();
    std::fs::copy(repo.join("../..").join(clocks), fixture.0.join(clocks)).unwrap();
    let own = chip
        .join(crate::scc68070::directory().unwrap())
        .join("mod.rs");
    let shared = chip.join("src/engine.rs");
    std::fs::create_dir(own.parent().unwrap()).unwrap();
    std::fs::write(&own, "// one\n").unwrap();
    std::fs::write(&shared, "// one\n").unwrap();
    let sections = || {
        let base = fixture.generate("m68000", "", None).unwrap();
        let own = crate::scc68070::generate(&fixture.0, &base.generated, "", "", None).unwrap();
        (base, own)
    };
    let (base, scc) = sections();
    assert_eq!(base.generated.matches("\n    AbcdPreStep1Idle,").count(), 1);
    // Two sections, and a lock splits back into them.
    let lock = format!("{}{}# z80 x\n", base.actions, scc.actions);
    assert_eq!(
        crate::locks::split_cpu_sections(&lock),
        (base.actions.as_str(), scc.actions.as_str(), "# z80 x\n")
    );
    // A form has the same id and another continuation.
    let rows = |text: &str| -> Vec<(String, String)> {
        text.lines()
            .filter_map(|line| line.strip_prefix("current ")?.rsplit_once(' '))
            .map(|(form, digest)| (form.into(), digest.into()))
            .collect()
    };
    let (before, after) = (rows(&base.continuations), rows(&scc.continuations));
    assert_eq!(before.len(), after.len());
    assert!(
        before
            .iter()
            .zip(&after)
            .all(|(a, b)| a.0 == b.0 && a.1 != b.1)
    );

    std::fs::write(&own, "// two\n").unwrap();
    let (base_own, scc_own) = sections();
    assert_eq!(base.actions, base_own.actions);
    assert_ne!(scc.actions, scc_own.actions);

    std::fs::write(&shared, "// two\n").unwrap();
    let (base_shared, scc_shared) = sections();
    assert_ne!(base_own.actions, base_shared.actions);
    assert_ne!(scc_own.actions, scc_shared.actions);
}

#[test]
fn an_overlay_replaces_by_name_and_keeps_ids() {
    let base = || inputs().0;
    let overlay = |change: &dyn Fn(&mut crate::model::Description)| {
        let mut over = base();
        over.condition_ids.clear();
        over.ea.clear();
        over.counts.clear();
        over.forms.truncate(1);
        change(&mut over);
        crate::scc68070::merge(base(), over)
    };
    let forms = base().forms.len();
    let first = base().forms.remove(0);

    let merged = overlay(&|over| over.forms[0].family = "Other".into()).unwrap();
    assert_eq!(merged.forms.len(), forms);
    assert_eq!(merged.forms[0].family, "Other");
    let merged = overlay(&|over| over.forms[0].name = "NEW".into()).unwrap();
    assert_eq!(merged.forms.len(), forms + 1);

    assert!(overlay(&|over| over.forms[0].id = first.id + 1).is_err());
    assert!(
        overlay(&|over| {
            over.condition_ids.insert("Next".into(), 200);
        })
        .is_err()
    );
}

#[test]
fn every_path_of_the_scc68070_has_its_printed_time() {
    use crate::clocks::{Clocks, taken};
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let chip = root.join("crates/top-m68000");
    let clocks =
        Clocks::parse(&crate::read(&root.join("docs/specs/cdi/scc68070-clocks.tsv")).unwrap())
            .unwrap();
    let desc = crate::scc68070::merge(
        crate::read_json(&chip.join("microprogram.json")).unwrap(),
        crate::read_json(&chip.join("scc68070.json")).unwrap(),
    )
    .unwrap();
    let extract = crate::read_json(&root.join("docs/specs/md/m68000.extract.json")).unwrap();
    let program = crate::validate::validate_as(
        &desc,
        &crate::scc68070::reference(extract).unwrap(),
        crate::validate::Revisions {
            identity: "test",
            actions: &Map::new(),
            behaviour: 1,
            clocks: Some(&clocks),
        },
    )
    .unwrap();
    for form in desc.forms.iter().filter(|form| form.name != "@halt") {
        let entry = program
            .entries
            .iter()
            .find(|e| e.name == form.name)
            .unwrap();
        let first = (entry.source.clone(), true);
        let second = (entry.destination.clone(), entry.source.is_none());
        let segments: i32 = [first, second]
            .into_iter()
            .filter_map(|(name, decode)| name.map(|name| &program.ea[&(name, decode)]))
            .flat_map(|graph| &graph.nodes)
            .map(taken)
            .sum();
        for path in form.paths.keys() {
            let route = entry.graph.route(path).unwrap();
            let sum = |counted: bool| -> i32 {
                let nodes = route.iter().filter(|step| step.1 == counted);
                nodes.map(|step| taken(&entry.graph.nodes[step.0])).sum()
            };
            let (fixed, round) = clocks.printed(form, path).unwrap();
            let late = entry.long.iter().find(|long| long.path == *path);
            let late = late.map_or(0, |long| long.taken - long.printed);
            assert_eq!(
                (segments + sum(false), sum(true)),
                (fixed + late, round),
                "{} {path}",
                form.name
            );
        }
    }
    // The long frame is not in yet. A form of MOVE USP covers both directions,
    // and the second line of Scc has no meaning that is known (note N6).
    let unused: Vec<_> = clocks
        .unused(&desc.forms)
        .unwrap()
        .into_iter()
        .map(|(instr, size, form)| format!("{instr} {size} {form}"))
        .collect();
    assert_eq!(
        unused,
        [
            "MOVE L An,USP",
            "RTE - long,TAS",
            "RTE - long,no-rerun",
            "RTE - long,rerun",
            "Scc L M",
            "Scc L Rn",
        ]
    );
}

#[test]
fn a_path_runs_long_only_if_the_list_says_so() {
    let long = [crate::clocks::Long {
        form: "RTS.-".into(),
        path: "normal".into(),
        printed: 15,
        taken: 16,
    }];
    let check = |list: &str| crate::scc68070::check_long(list, long.iter());
    assert!(check("# a comment\n\nRTS.- normal 15 16\n").is_ok());
    for list in [
        "",
        "RTS.- normal 15 17",
        "RTS.- normal 15 16\nNOP.- normal 7 8",
    ] {
        assert!(check(list).is_err(), "{list}");
    }
}
