// SPDX-License-Identifier: MPL-2.0
//! Single-source functional evidence. Set `SH4_VECTORS` to the binary-vector
//! directory at SingleStepTests/sh4 revision 48975cb. See S-SH2 test plan.
use std::{env, fs};
use top_sh7604::{
    decode::{Instruction, decode},
    isa::{Action, IsaHypotheses, Registers},
};
const H: IsaHypotheses = IsaHypotheses {
    reverse_mac_bus: false,
    macw_overflow_flag: false,
    untaken_slot: false,
};
fn field(bytes: &[u8], i: usize) -> u32 {
    u32::from_le_bytes(bytes[i..i + 4].try_into().unwrap())
}
fn regs(bytes: &[u8]) -> Registers {
    let word = |i| field(bytes, 8 + 4 * i);
    Registers {
        r: std::array::from_fn(word),
        pc: word(56),
        gbr: word(57),
        sr: word(58) & 0x3f3,
        vbr: word(61),
        macl: word(64),
        mach: word(65),
        pr: word(66),
    }
}
fn parts(test: &[u8]) -> [&[u8]; 4] {
    let mut rest = &test[4..];
    std::array::from_fn(|_| {
        let (part, tail) = rest.split_at(field(rest, 0) as usize);
        rest = tail;
        part
    })
}
#[allow(clippy::cast_possible_truncation)]
fn check(test: &[u8]) -> Result<bool, String> {
    let [initial, end, cycles, ops] = parts(test);
    let mut r = regs(initial);
    let base = r.pc;
    let op = |i: usize| field(ops, 8 + 4 * i) as u16;
    if matches!(
        decode(op(1)),
        Instruction::Illegal
            | Instruction::Sleep
            | Instruction::LdcSr
            | Instruction::PopSr
            | Instruction::Rte
            | Instruction::Trapa
    ) {
        return Ok(false);
    }
    // Reicast logs the operand alongside a later fetch. Decode and compare
    // the independent ordered operand stream, keeping the fetch PC per step.
    let mut traffic = cycles[12..].chunks_exact(44).flat_map(|c| {
        [false, true].into_iter().filter_map(move |write| {
            let flag = if write { 2 } else { 1 };
            let offset = if write { 12 } else { 28 };
            (field(c, 0) & flag != 0).then(|| {
                (
                    write,
                    field(c, offset),
                    field(c, offset + 4),
                    field(c, offset + 12),
                )
            })
        })
    });
    let mut slot = None;
    for cycle in cycles[12..].chunks_exact(44) {
        let pc = field(cycle, 4);
        if pc & 1 != 0 {
            return Ok(false);
        }
        if r.pc != pc {
            return Err(format!("fetch {:08x} expected {pc:08x}", r.pc));
        }
        let word = op(((pc.wrapping_sub(base) / 2) as usize).min(4));
        let mut values = [0; 2];

        let mut beat = 0;
        loop {
            match r.execute(word, slot, beat, values, H) {
                Action::Retire { slot_target, .. } => {
                    slot = slot_target;
                    break;
                }
                Action::Access(a) => {
                    let writing = a.kind.is_write();
                    let Some((want_write, addr, value, size)) = traffic.next() else {
                        return Err("extra operand".into());
                    };
                    if size == 0 {
                        return Err("missing operand width".into());
                    }
                    if addr & (size - 1) != 0
                        || addr.wrapping_sub(base) < 8
                        || base.wrapping_sub(addr) < size
                    {
                        return Ok(false);
                    }
                    if writing != want_write || a.address != addr || a.size as u32 != size {
                        return Err(format!(
                            "unexpected access {a:?} expected {addr:08x}/{size}"
                        ));
                    }
                    let expected = if matches!(decode(word), Instruction::PushSr) {
                        value & 0x3f3
                    } else {
                        value
                    };
                    if writing && a.data != expected {
                        return Err(format!("write {:08x} expected {expected:08x}", a.data));
                    }
                    values[usize::from(beat)] = value;
                    beat += 1;
                }
                _ => return Err("unexpected trap or sleep".into()),
            }
        }
        if matches!(decode(word), Instruction::StcSr) {
            // Check every SH-2 bit before carrying the SH-4-only bits into the
            // corpus trailer (which can double this register).
            assert_eq!(r.r[usize::from(word >> 8 & 15)], r.sr);
            r.r[usize::from(word >> 8 & 15)] |= field(initial, 8 + 58 * 4) & !0x3f3;
        }
    }
    // A terminal delayed branch leaves the slot outside this four-fetch trace.
    if slot.is_some() {
        return Ok(false);
    }
    if traffic.next().is_some() {
        return Err("missing operand".into());
    }
    let end = regs(end);
    if r != end {
        return Err(format!("expected {end:?}, got {r:?}"));
    }
    Ok(true)
}
#[test]
#[ignore = "requires external SingleStepTests/sh4 corpus"]
fn single_source_filtered_sh4() {
    let dir = env::var_os("SH4_VECTORS").expect("SH4_VECTORS directory");
    let mut passing = 0;
    let mut skipped = 0;
    let mut failures = 0;
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if !path.to_string_lossy().ends_with(".json.bin") {
            continue;
        }
        let bytes = fs::read(&path).unwrap();
        let mut rest = bytes.as_slice();
        let mut failed = 0;
        while !rest.is_empty() {
            let (test, next) = rest.split_at(field(rest, 0) as usize);
            rest = next;
            match check(test) {
                Ok(true) => passing += 1,
                Ok(false) => skipped += 1,
                Err(err) => {
                    if failed == 0 {
                        eprintln!("{} {err}", path.display());
                    }
                    failed += 1;
                }
            }
        }
        failures += failed;
    }
    eprintln!("{passing} passed, {skipped} excluded, {failures} diverged");
    assert!(passing > 0);
    assert_eq!(failures, 0);
}
