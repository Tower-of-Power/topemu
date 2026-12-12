// SPDX-License-Identifier: MPL-2.0
use crate::model::Map;

use super::model::{Description, Exit, Extract, Space};
use super::validate::{Program, validate};

const DESCRIPTION: &str = include_str!("../../../../crates/top-z80/microprogram.json");
const EXTRACT: &str = include_str!("../../../../docs/specs/md/z80.extract.json");
const ACTIONS: &str = include_str!("../../../../crates/top-z80/actions.txt");

fn description() -> Description {
    serde_json::from_str(DESCRIPTION).unwrap()
}

fn validate_description(desc: &Description) -> Result<Program, String> {
    validate(
        desc,
        &serde_json::from_str::<Extract>(EXTRACT).unwrap(),
        &Map::new(),
        1,
    )
}

fn reject(desc: &Description, diagnostic: &str) {
    let error = validate_description(desc)
        .err()
        .expect("accepted invalid description");
    assert!(error.contains(diagnostic), "{error}");
}

fn change(desc: &mut Description, profile: &str, from: &str, to: &str) {
    let cycles = &mut desc.sequences.get_mut(profile).unwrap().cycles;
    assert!(cycles.contains(from), "{cycles}");
    *cycles = cycles.replace(from, to);
}

#[test]
fn rejects_reversed_read_and_write_with_same_totals() {
    let mut desc = description();
    let form = desc
        .forms
        .iter_mut()
        .find(|form| form.name == "base.34")
        .unwrap();
    let profile = &mut form.paths.get_mut("normal").unwrap().sequence;
    let mut swapped = desc.sequences[profile].clone();
    swapped.cycles = "m4/4/2/3-4 w3/3/2/- r4/4/2/-".into();
    *profile = "inc_swapped".into();
    desc.sequences.insert(profile.clone(), swapped);
    reject(&desc, "check 2: base.34/normal M-cycle 2");
}

#[test]
fn rejects_busreq_moved_within_same_cycle() {
    let mut desc = description();
    change(&mut desc, "m4_f3_f3", "f3/3/2/-", "f3/2/2/-");
    reject(&desc, "check 2: base.01/normal M-cycle 2");
}

#[test]
fn rejects_wait_moved_within_same_cycle() {
    let mut desc = description();
    change(&mut desc, "m4_f3_f3", "f3/3/2/-", "f3/3/w1/-");
    reject(&desc, "check 2: base.01/normal M-cycle 2");
}

#[test]
fn rejects_missing_refresh_phase_with_same_totals() {
    let mut desc = description();
    change(&mut desc, "m6", "m6/6/2/3-4", "m6/6/2/3-3");
    reject(&desc, "check 2: base.03/normal M-cycle 1");
}

#[test]
fn rejects_shortened_m1_even_with_updated_totals() {
    let mut desc = description();
    change(&mut desc, "m6", "m6/6/2/3-4", "m5/5/2/3-4");
    desc.sequences.get_mut("m6").unwrap().totals[0] -= 1;
    reject(&desc, "check 2: base.03/normal M-cycle 1");
}

#[test]
fn rejects_opcode_missing_from_one_prefix_space() {
    let mut desc = description();
    desc.forms.retain(|form| form.name != "FDCB.7f");
    reject(&desc, "check 1: missing Fdcb opcode 7f");
}

#[test]
fn rejects_undefined_and_unused_action() {
    let program = validate_description(&description()).unwrap();
    let actions = crate::locks::parse_actions(ACTIONS).unwrap().arms;
    let mut declarations: Map<_> = actions
        .into_iter()
        .map(|(name, act)| (name, (act.revision.rev, act.conds)))
        .collect();
    let action = program.actions.keys().next().unwrap();
    let declaration = declarations.remove(action).unwrap();
    let verify = crate::validate::verify_actions;
    let error = verify(&program.actions, &declarations).unwrap_err();
    assert!(error.contains("undefined action"), "{error}");
    declarations.insert(action.clone(), declaration.clone());
    declarations.insert("UnusedAction".into(), declaration);
    let error = verify(&program.actions, &declarations).unwrap_err();
    assert!(error.contains("unused action"), "{error}");
}

#[test]
fn rejects_interrupt_sample_on_prefix() {
    let mut desc = description();
    let form = desc
        .forms
        .iter_mut()
        .find(|form| form.name == "DD.fd")
        .unwrap();
    form.paths.get_mut("normal").unwrap().exit = Exit::Boundary;
    reject(&desc, "check 4: DD.fd/normal exits");
}

#[test]
fn rejects_im0_acknowledge_with_wrong_wait_phase() {
    let mut desc = description();
    desc.im0.cycle = "a6/6/w1/3-4".into();
    reject(&desc, "check 2: base.00/IM0/normal M-cycle 1");
}

#[test]
fn register_only_index_forms_share_the_base_program() {
    let program = validate_description(&description()).unwrap();
    let entry = |space: Space, opcode: usize| {
        &program.entries[usize::from(program.decode[space as usize][opcode])]
    };
    for opcode in [0x09, 0x21, 0x24, 0x44, 0x60, 0x84, 0xe3, 0xe9, 0xeb, 0xf9] {
        let base = &entry(Space::Base, opcode).graph;
        assert_eq!(&entry(Space::Dd, opcode).graph, base);
        assert_eq!(&entry(Space::Fd, opcode).graph, base);
    }
}

#[test]
fn rejects_smaller_repeat_bound() {
    let mut desc = description();
    desc.repeat_bounds.insert("block16".into(), 65535);
    reject(&desc, "check 5: invalid block repeat bound");
}

#[test]
fn rejects_byte_dependent_indexed_opcode_length() {
    let mut desc = description();
    change(&mut desc, "f5_r4_w3", "f5/5/2/-", "f4/4/2/-");
    desc.sequences.get_mut("f5_r4_w3").unwrap().totals[0] -= 1;
    reject(&desc, "check 8:");
}

#[test]
fn z80_decode_is_covered_by_the_behaviour_digest() {
    let mut program = validate_description(&description()).unwrap();
    let (_, before) = super::source(&program).unwrap().0.finish();
    program.decode[Space::Base as usize].swap(0, 1);
    let (_, after) = super::source(&program).unwrap().0.finish();
    assert_ne!(before.finish(), after.finish());
}
