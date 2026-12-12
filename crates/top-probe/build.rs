// SPDX-License-Identifier: MPL-2.0
//! Generate debugger tables from the two tablegen inputs. Only the resulting
//! static arrays are linked into the `no_std` reader.
use serde_json::{Map, Value};
use std::{env, fmt::Write, fs, path::PathBuf};

fn forms(cpu: &str) -> Map<String, Value> {
    let path = format!("../../docs/specs/md/{cpu}.extract.json");
    println!("cargo:rerun-if-changed={path}");
    let mut extract: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    extract["forms"].take().as_object().unwrap().clone()
}

fn field<'a>(form: &'a Value, key: &str) -> &'a str {
    form[key].as_str().unwrap_or("")
}

// Expand only the variable bits. The nonzero restriction distinguishes the
// eight-bit branch displacement from a following extension word.
fn expand(pattern: &str, nonzero: &str, mut emit: impl FnMut(u16)) {
    assert_eq!(pattern.len(), 16);
    let mut fixed = 0;
    let mut variable = 0u16;
    let mut required = 0;
    for (bit, c) in pattern.bytes().rev().enumerate() {
        match c {
            b'0' => (),
            b'1' => fixed |= 1 << bit,
            b'a'..=b'z' => {
                variable |= 1 << bit;
                if nonzero.as_bytes() == [c] {
                    required |= 1 << bit;
                }
            }
            _ => panic!("bad pattern {pattern}"),
        }
    }
    let mut bits = variable;
    loop {
        if required == 0 || bits & required != 0 {
            emit(fixed | bits);
        }
        if bits == 0 {
            break;
        }
        bits = bits.wrapping_sub(1) & variable;
    }
}

// The 68000 has fixed extension lengths per decoded form. Bound the observed
// latch prefix without formatting or decoding a listing in the CPU hot path.
fn encoded_len(family: &str, form: &Value) -> u8 {
    let size = field(form, "size");
    let imm = if size == "L" { 4 } else { 2 };
    let ea = |mode: &str| match mode {
        "disp" | "idx" | "pcDisp" | "pcIdx" | "absW" => 2,
        "absL" => 4,
        "imm" => imm,
        _ => 0,
    };
    let extra = match family.split_once('-').unwrap_or((family, "")) {
        ("ORI" | "ANDI" | "SUBI" | "ADDI" | "EORI" | "CMPI", _) => imm,
        ("BCHG" | "BTST" | "BCLR" | "BSET", "imm") | ("DBcc" | "MOVEM" | "LINK" | "STOP", _) => 2,
        ("MOVEP", _) if field(form, "ea") != "disp" => 2,
        (op, _) if (op.starts_with("Bcc") || matches!(op, "BRA" | "BSR")) && size != "B" => 2,
        _ => 0,
    };
    2 + extra + ea(field(form, "ea")) + ea(field(form, "dst"))
}

fn main() {
    let dir = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let mut source = String::from("static M68K: &[M68kForm] = &[\n");
    let mut decode = vec![u16::MAX; 65536];
    let mut patterns = String::from("#[cfg(test)] static PATTERNS: &[(&str,&str,&str)] = &[\n");
    for (i, (name, form)) in forms("m68000").into_iter().enumerate() {
        let family = name.split('.').next().unwrap();
        writeln!(
            source,
            "M68kForm {{ name:{name:?}, family:{family:?}, size:{:?}, ea:{:?}, dst:{:?}, bytes:{} }},",
            field(&form, "size"),
            field(&form, "ea"),
            field(&form, "dst"), encoded_len(family,&form)
        )
        .unwrap();
        let nonzero = field(&form, "nonzero");
        let mut add = |value: &Value| {
            let pattern = value.as_str().unwrap();
            writeln!(patterns, "({name:?},{pattern:?},{nonzero:?}),").unwrap();
            expand(pattern, nonzero, |op| {
                let slot = &mut decode[usize::from(op)];
                assert_eq!(*slot, u16::MAX);
                *slot = u16::try_from(i).unwrap();
            });
        };
        match &form["pattern"] {
            Value::Array(values) => values.iter().for_each(add),
            value => add(value),
        }
    }
    assert!(!decode.contains(&u16::MAX));
    fs::write(
        dir.join("decode.bin"),
        decode
            .into_iter()
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<_>>(),
    )
    .unwrap();
    source.push_str("];\n");
    source.push_str(&patterns);
    source.push_str("];\nstatic Z80: &[[ZForm;256]] = &[\n");
    let forms = forms("z80");
    for space in ["base", "CB", "ED", "DD", "FD", "DDCB", "FDCB"] {
        source.push_str("[\n");
        for opcode in 0..=255 {
            let name = format!("{space}.{opcode:02x}");
            let form = &forms[&name];
            assert_eq!(field(form, "space"), space);
            assert_eq!(field(form, "pattern"), format!("{opcode:08b}"));
            let next = form["next"]
                .as_str()
                .map_or_else(|| "None".into(), |s| format!("Some(Space::{s})"));
            let raw = field(form, "instruction");
            let text = if let Some(vector) = raw.strip_prefix("RST ") {
                format!("RST ${vector}")
            } else if let Some((mnemonic, operands)) = raw
                .split_once(' ')
                .filter(|(op, _)| matches!(*op, "BIT" | "SET" | "RES"))
            {
                format!("{mnemonic} {}", operands.replace(' ', ","))
            } else {
                raw.to_owned()
            };
            writeln!(
                source,
                "ZForm {{ name:{name:?}, text:{text:?}, next:{next} }},"
            )
            .unwrap();
        }
        source.push_str("],\n");
    }
    source.push_str("];\n");
    fs::write(dir.join("listing.rs"), source).unwrap();
}
