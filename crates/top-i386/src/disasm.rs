// SPDX-License-Identifier: MPL-2.0
//! Disassembler. It runs [`decode`](crate::decode::decode) over a slice and
//! formats the result, so both agree on lengths and on undefined encodings.
//! Names and operand order follow the opcode maps and instruction pages of
//! \[1, appendix A and chapter 17].
//!
//! # Text
//!
//! - Lower case Intel syntax, destination first: `mov eax, dword ptr
//!   fs:[ebx+ecx*4-10h]`. Numbers are hexadecimal, except the scale.
//! - A memory operand has a size word, except for `LEA`, `BOUND`, the
//!   descriptor table instructions and the coprocessor escapes. It names a
//!   segment only under an override. A zero displacement next to a register
//!   is not printed.
//! - Byte immediates that the processor sign-extends print at the operand
//!   size. Shifts by one print the count.
//! - Relative transfers print the target, cut to 16 bits with 16-bit
//!   operands.
//! - Prefixes in front: `lock`; `rep` (`F3h` before `INS OUTS MOVS LODS
//!   STOS`), else `repe` or `repne`; a segment that no operand shows.
//! - `66h` and `67h` print as `o16`, `o32`, `a16` or `a32`, the size they
//!   select, only where that size changes the effect and nothing else shows
//!   it: `o32 ret`, `a16 movsb`. An unused one prints nothing.
//! - `EBP` as an index without a base prints its scale, `[ebp*1]`, because
//!   it uses `DS` and `[ebp]` uses `SS`.
//! - Encodings with the same effect share a text: the short and near forms of
//!   a jump, the forms with and without `ModRM`, and the shift by one.
//! - `LOOP` names its count register, after the target, when `67h` selects the
//!   one that is not the default: `loop 10h, ecx`.
//! - Encodings without a page in \[1] follow rule 12 of the crate header.
//!   An escape prints as `esc`, its six opcode bits and the `r/m` operand.
//! - An undefined encoding, or an instruction over 15 bytes, is one byte of
//!   data: `db` and the first byte.

use core::fmt;

use crate::decode::{Address, Instruction, Place, Repeat, Source, Stop, decode};
use crate::table::Map;

macro_rules! mnemonics {
    ($($name:ident $text:literal,)*) => {
        #[derive(Clone, Copy)]
        enum Mnemonic {
            $($name,)*
        }

        impl Mnemonic {
            #[cfg(test)]
            const ALL: &'static [Self] = &[$(Self::$name,)*];

            const fn text(self) -> &'static str {
                match self {
                    $(Self::$name => $text,)*
                }
            }
        }
    };
}

mnemonics! {
    Aaa "aaa", Aad "aad", Aam "aam", Aas "aas", Adc "adc", Add "add", And "and", Arpl "arpl",
    Bound "bound", Bsf "bsf", Bsr "bsr", Bt "bt", Btc "btc", Btr "btr", Bts "bts",
    Call "call", Cbw "cbw", Cdq "cdq", Clc "clc", Cld "cld", Cli "cli", Clts "clts", Cmc "cmc",
    Cmp "cmp", Cmpsb "cmpsb", Cmpsd "cmpsd", Cmpsw "cmpsw", Cwd "cwd", Cwde "cwde",
    Daa "daa", Das "das", Db "db", Dec "dec", Div "div",
    Enter "enter", Esc "esc",
    Hlt "hlt",
    Icebp "icebp", Idiv "idiv", Imul "imul", In "in", Inc "inc", Insb "insb", Insd "insd",
    Insw "insw", Int "int", Int3 "int3", Into "into", Iret "iret", Iretd "iretd",
    Ja "ja", Jae "jae", Jb "jb", Jbe "jbe", Jcxz "jcxz", Je "je", Jecxz "jecxz", Jg "jg",
    Jge "jge", Jl "jl", Jle "jle", Jmp "jmp", Jne "jne", Jno "jno", Jnp "jnp", Jns "jns",
    Jo "jo", Jp "jp", Js "js",
    Lahf "lahf", Lar "lar", Lds "lds", Lea "lea", Leave "leave", Les "les", Lfs "lfs",
    Lgdt "lgdt", Lgs "lgs", Lidt "lidt", Lldt "lldt", Lmsw "lmsw", Loadall "loadall",
    Lodsb "lodsb", Lodsd "lodsd", Lodsw "lodsw", Loop "loop", Loope "loope", Loopne "loopne",
    Lsl "lsl", Lss "lss", Ltr "ltr",
    Mov "mov", Movsb "movsb", Movsd "movsd", Movsw "movsw", Movsx "movsx", Movzx "movzx",
    Mul "mul",
    Neg "neg", Nop "nop", Not "not",
    Or "or", Out "out", Outsb "outsb", Outsd "outsd", Outsw "outsw",
    Pop "pop", Popa "popa", Popad "popad", Popf "popf", Popfd "popfd", Push "push",
    Pusha "pusha", Pushad "pushad", Pushf "pushf", Pushfd "pushfd",
    Rcl "rcl", Rcr "rcr", Ret "ret", Retf "retf", Rol "rol", Ror "ror",
    Sahf "sahf", Salc "salc", Sar "sar", Sbb "sbb", Scasb "scasb", Scasd "scasd",
    Scasw "scasw", Seta "seta", Setae "setae", Setb "setb", Setbe "setbe", Sete "sete",
    Setg "setg", Setge "setge", Setl "setl", Setle "setle", Setne "setne", Setno "setno",
    Setnp "setnp", Setns "setns", Seto "seto", Setp "setp", Sets "sets", Sgdt "sgdt",
    Shl "shl", Shld "shld", Shr "shr", Shrd "shrd", Sidt "sidt", Sldt "sldt", Smsw "smsw",
    Stc "stc", Std "std", Sti "sti", Stosb "stosb", Stosd "stosd", Stosw "stosw", Str "str",
    Sub "sub",
    Test "test",
    Verr "verr", Verw "verw",
    Wait "wait",
    Xchg "xchg", Xlatb "xlatb", Xor "xor",
}

use Mnemonic as M;

/// `ADD`-`CMP`, by bits 5-3 of the opcode or by the register field.
const ARITHMETIC: [M; 8] = [
    M::Add,
    M::Or,
    M::Adc,
    M::Sbb,
    M::And,
    M::Sub,
    M::Xor,
    M::Cmp,
];
const SHIFTS: [M; 8] = [
    M::Rol,
    M::Ror,
    M::Rcl,
    M::Rcr,
    M::Shl,
    M::Shr,
    M::Shl,
    M::Sar,
];
/// `F6h` and `F7h`.
const UNARY: [M; 8] = [
    M::Test,
    M::Test,
    M::Not,
    M::Neg,
    M::Mul,
    M::Imul,
    M::Div,
    M::Idiv,
];
/// `BT`-`BTC`, by register field 4-7 of `0F BAh`.
const BIT_TESTS: [M; 4] = [M::Bt, M::Bts, M::Btr, M::Btc];
/// Conditional jumps, by the low four opcode bits.
const JUMPS: [M; 16] = [
    M::Jo,
    M::Jno,
    M::Jb,
    M::Jae,
    M::Je,
    M::Jne,
    M::Jbe,
    M::Ja,
    M::Js,
    M::Jns,
    M::Jp,
    M::Jnp,
    M::Jl,
    M::Jge,
    M::Jle,
    M::Jg,
];
/// Conditional byte sets, in the same order.
const SETS: [M; 16] = [
    M::Seto,
    M::Setno,
    M::Setb,
    M::Setae,
    M::Sete,
    M::Setne,
    M::Setbe,
    M::Seta,
    M::Sets,
    M::Setns,
    M::Setp,
    M::Setnp,
    M::Setl,
    M::Setge,
    M::Setle,
    M::Setg,
];

const BYTE_REGISTERS: [&str; 8] = ["al", "cl", "dl", "bl", "ah", "ch", "dh", "bh"];
const WORD_REGISTERS: [&str; 8] = ["ax", "cx", "dx", "bx", "sp", "bp", "si", "di"];
const DWORD_REGISTERS: [&str; 8] = ["eax", "ecx", "edx", "ebx", "esp", "ebp", "esi", "edi"];
const SEGMENTS: [&str; 6] = ["es", "cs", "ss", "ds", "fs", "gs"];

/// Width of a register or of a memory operand.
#[derive(Clone, Copy)]
enum Width {
    Byte,
    Word,
    Dword,
    /// A 48-bit far pointer; it has no register.
    Fword,
}

impl Width {
    const fn pointer(self) -> &'static str {
        match self {
            Self::Byte => "byte ptr ",
            Self::Word => "word ptr ",
            Self::Dword => "dword ptr ",
            Self::Fword => "fword ptr ",
        }
    }

    fn register(self, field: u8) -> &'static str {
        let index = usize::from(field & 7);
        match self {
            Self::Byte => BYTE_REGISTERS[index],
            Self::Word => WORD_REGISTERS[index],
            Self::Dword | Self::Fword => DWORD_REGISTERS[index],
        }
    }
}

#[derive(Clone, Copy)]
enum Operand {
    None,
    Register(Width, u8),
    /// The `r/m` operand: the width of its register form, and the size word
    /// of its memory form.
    Rm(Width, Option<Width>),
    /// The `r/m` operand of a far `CALL` or `JMP`.
    FarRm(Width),
    /// Memory at the offset that follows the opcode.
    Offset(Width),
    Segment(u8),
    Control(u8),
    Debug(u8),
    Test(u8),
    Number(u32),
    /// Target of a relative transfer.
    Target,
    /// Selector and offset.
    Far,
}

use Operand as O;

/// Name and operands of an instruction.
type Parts = (Mnemonic, [Operand; 3]);

const fn none(name: M) -> Parts {
    (name, [O::None; 3])
}

const fn one(name: M, a: Operand) -> Parts {
    (name, [a, O::None, O::None])
}

const fn two(name: M, a: Operand, b: Operand) -> Parts {
    (name, [a, b, O::None])
}

const fn three(name: M, a: Operand, b: Operand, c: Operand) -> Parts {
    (name, [a, b, c])
}

/// An `r/m` operand with the same width in both forms.
const fn rm(width: Width) -> Operand {
    O::Rm(width, Some(width))
}

/// The two operands of an opcode whose bit 1 gives the direction.
const fn directed(name: M, opcode: u8, width: Width, field: u8) -> Parts {
    let register = O::Register(width, field);
    if opcode & 2 == 0 {
        two(name, rm(width), register)
    } else {
        two(name, register, rm(width))
    }
}

/// Operand size.
const fn sized(i: &Instruction) -> Width {
    if i.operand32 {
        Width::Dword
    } else {
        Width::Word
    }
}

/// Width of an opcode whose bit 0 selects between a byte and the operand size.
const fn by_bit(i: &Instruction) -> Width {
    if i.opcode & 1 == 0 {
        Width::Byte
    } else {
        sized(i)
    }
}

/// A name that depends on the operand size.
const fn by_size(i: &Instruction, word: M, dword: M) -> M {
    if i.operand32 { dword } else { word }
}

/// A string instruction: bit 0 selects a byte or the operand size.
const fn string(i: &Instruction, byte: M, word: M, dword: M) -> Parts {
    none(if i.opcode & 1 == 0 {
        byte
    } else {
        by_size(i, word, dword)
    })
}

/// A byte immediate, sign-extended to the operand size.
const fn extended(i: &Instruction) -> Operand {
    let value = i.immediate as u8 as i8 as u32;
    O::Number(if i.operand32 { value } else { value & 0xffff })
}

/// `LES LDS LSS LFS LGS`: a register and a far pointer in memory.
const fn load_far(i: &Instruction, name: M, field: u8) -> Parts {
    let pointer = if i.operand32 {
        Width::Fword
    } else {
        Width::Dword
    };
    two(
        name,
        O::Register(sized(i), field),
        O::Rm(sized(i), Some(pointer)),
    )
}

/// A loop: the target, and the count register when it is not the default one.
const fn count(i: &Instruction, name: M) -> Parts {
    let width = if i.address32 {
        Width::Dword
    } else {
        Width::Word
    };
    if i.prefixes.address {
        two(name, O::Target, O::Register(width, 1))
    } else {
        one(name, O::Target)
    }
}

/// Instructions of the one-byte map. `None` for an opcode that the decoder
/// does not return.
fn first_map(i: &Instruction) -> Option<Parts> {
    let opcode = i.opcode;
    let field = i.modrm.map_or(0, |m| m.field);
    let low = opcode & 7;
    let v = sized(i);
    let b = by_bit(i);
    let immediate = O::Number(i.immediate);
    let accumulator = O::Register(b, 0);
    let dx = O::Register(Width::Word, 2);
    let cl = O::Register(Width::Byte, 1);
    Some(match opcode {
        0x00..=0x3f if low < 4 => directed(ARITHMETIC[usize::from(opcode >> 3)], opcode, b, field),
        0x00..=0x3f if low < 6 => two(ARITHMETIC[usize::from(opcode >> 3)], accumulator, immediate),
        0x06 | 0x0e | 0x16 | 0x1e => one(M::Push, O::Segment(opcode >> 3)),
        0x07 | 0x17 | 0x1f => one(M::Pop, O::Segment(opcode >> 3)),
        0x27 => none(M::Daa),
        0x2f => none(M::Das),
        0x37 => none(M::Aaa),
        0x3f => none(M::Aas),
        0x40..=0x47 => one(M::Inc, O::Register(v, low)),
        0x48..=0x4f => one(M::Dec, O::Register(v, low)),
        0x50..=0x57 => one(M::Push, O::Register(v, low)),
        0x58..=0x5f => one(M::Pop, O::Register(v, low)),
        0x60 => none(by_size(i, M::Pusha, M::Pushad)),
        0x61 => none(by_size(i, M::Popa, M::Popad)),
        0x62 => two(M::Bound, O::Register(v, field), O::Rm(v, None)),
        0x63 => two(M::Arpl, rm(Width::Word), O::Register(Width::Word, field)),
        0x68 => one(M::Push, immediate),
        0x69 => three(M::Imul, O::Register(v, field), rm(v), immediate),
        0x6a => one(M::Push, extended(i)),
        0x6b => three(M::Imul, O::Register(v, field), rm(v), extended(i)),
        0x6c | 0x6d => string(i, M::Insb, M::Insw, M::Insd),
        0x6e | 0x6f => string(i, M::Outsb, M::Outsw, M::Outsd),
        0x70..=0x7f => one(JUMPS[usize::from(opcode & 15)], O::Target),
        0x80..=0x82 => two(ARITHMETIC[usize::from(field)], rm(b), immediate),
        0x83 => two(ARITHMETIC[usize::from(field)], rm(v), extended(i)),
        0x84 | 0x85 => two(M::Test, rm(b), O::Register(b, field)),
        0x86 | 0x87 => two(M::Xchg, rm(b), O::Register(b, field)),
        0x88..=0x8b => directed(M::Mov, opcode, b, field),
        0x8c => two(M::Mov, rm(Width::Word), O::Segment(field)),
        0x8d => two(M::Lea, O::Register(v, field), O::Rm(v, None)),
        0x8e => two(M::Mov, O::Segment(field), rm(Width::Word)),
        0x8f => one(M::Pop, rm(v)),
        0x90 => none(M::Nop),
        0x91..=0x97 => two(M::Xchg, O::Register(v, 0), O::Register(v, low)),
        0x98 => none(by_size(i, M::Cbw, M::Cwde)),
        0x99 => none(by_size(i, M::Cwd, M::Cdq)),
        0x9a => one(M::Call, O::Far),
        0x9b => none(M::Wait),
        0x9c => none(by_size(i, M::Pushf, M::Pushfd)),
        0x9d => none(by_size(i, M::Popf, M::Popfd)),
        0x9e => none(M::Sahf),
        0x9f => none(M::Lahf),
        0xa0 | 0xa1 => two(M::Mov, accumulator, O::Offset(b)),
        0xa2 | 0xa3 => two(M::Mov, O::Offset(b), accumulator),
        0xa4 | 0xa5 => string(i, M::Movsb, M::Movsw, M::Movsd),
        0xa6 | 0xa7 => string(i, M::Cmpsb, M::Cmpsw, M::Cmpsd),
        0xa8 | 0xa9 => two(M::Test, accumulator, immediate),
        0xaa | 0xab => string(i, M::Stosb, M::Stosw, M::Stosd),
        0xac | 0xad => string(i, M::Lodsb, M::Lodsw, M::Lodsd),
        0xae | 0xaf => string(i, M::Scasb, M::Scasw, M::Scasd),
        0xb0..=0xb7 => two(M::Mov, O::Register(Width::Byte, low), immediate),
        0xb8..=0xbf => two(M::Mov, O::Register(v, low), immediate),
        0xc0 | 0xc1 => two(SHIFTS[usize::from(field)], rm(b), immediate),
        0xc2 => one(M::Ret, immediate),
        0xc3 => none(M::Ret),
        0xc4 => load_far(i, M::Les, field),
        0xc5 => load_far(i, M::Lds, field),
        0xc6 | 0xc7 => two(M::Mov, rm(b), immediate),
        0xc8 => two(M::Enter, immediate, O::Number(u32::from(i.second))),
        0xc9 => none(M::Leave),
        0xca => one(M::Retf, immediate),
        0xcb => none(M::Retf),
        0xcc => none(M::Int3),
        0xcd => one(M::Int, immediate),
        0xce => none(M::Into),
        0xcf => none(by_size(i, M::Iret, M::Iretd)),
        0xd0 | 0xd1 => two(SHIFTS[usize::from(field)], rm(b), O::Number(1)),
        0xd2 | 0xd3 => two(SHIFTS[usize::from(field)], rm(b), cl),
        // The base of ten is what the manual's mnemonics stand for.
        0xd4 | 0xd5 => {
            let name = if opcode == 0xd4 { M::Aam } else { M::Aad };
            if i.immediate == 10 {
                none(name)
            } else {
                one(name, immediate)
            }
        }
        0xd6 => none(M::Salc),
        0xd7 => none(M::Xlatb),
        0xd8..=0xdf => two(
            M::Esc,
            O::Number(u32::from((opcode & 7) << 3 | field)),
            O::Rm(v, None),
        ),
        0xe0 => count(i, M::Loopne),
        0xe1 => count(i, M::Loope),
        0xe2 => count(i, M::Loop),
        0xe3 => one(if i.address32 { M::Jecxz } else { M::Jcxz }, O::Target),
        0xe4 | 0xe5 => two(M::In, accumulator, immediate),
        0xe6 | 0xe7 => two(M::Out, immediate, accumulator),
        0xe8 => one(M::Call, O::Target),
        0xe9 | 0xeb => one(M::Jmp, O::Target),
        0xea => one(M::Jmp, O::Far),
        0xec | 0xed => two(M::In, accumulator, dx),
        0xee | 0xef => two(M::Out, dx, accumulator),
        0xf1 => none(M::Icebp),
        0xf4 => none(M::Hlt),
        0xf5 => none(M::Cmc),
        0xf6 | 0xf7 if field < 2 => two(M::Test, rm(b), immediate),
        0xf6 | 0xf7 => one(UNARY[usize::from(field)], rm(b)),
        0xf8 => none(M::Clc),
        0xf9 => none(M::Stc),
        0xfa => none(M::Cli),
        0xfb => none(M::Sti),
        0xfc => none(M::Cld),
        0xfd => none(M::Std),
        0xfe | 0xff => match field {
            0 => one(M::Inc, rm(b)),
            1 => one(M::Dec, rm(b)),
            2 => one(M::Call, rm(v)),
            3 => one(M::Call, O::FarRm(v)),
            4 => one(M::Jmp, rm(v)),
            5 => one(M::Jmp, O::FarRm(v)),
            6 => one(M::Push, rm(v)),
            _ => return None,
        },
        _ => return None,
    })
}

/// Instructions after `0Fh`.
fn second_map(i: &Instruction) -> Option<Parts> {
    let opcode = i.opcode;
    let field = i.modrm.map_or(0, |m| m.field);
    let v = sized(i);
    let register = O::Register(v, field);
    let immediate = O::Number(i.immediate);
    let cl = O::Register(Width::Byte, 1);
    // The other register of a move to or from a special register.
    let general = match i.modrm.map(|m| m.place) {
        Some(Place::Register(index)) => O::Register(Width::Dword, index),
        _ => O::None,
    };
    let selector = rm(Width::Word);
    let table = O::Rm(v, None);
    Some(match opcode {
        0x00 => {
            let name = match field {
                0 => M::Sldt,
                1 => M::Str,
                2 => M::Lldt,
                3 => M::Ltr,
                4 => M::Verr,
                5 => M::Verw,
                _ => return None,
            };
            one(name, selector)
        }
        0x01 => match field {
            0 => one(M::Sgdt, table),
            1 => one(M::Sidt, table),
            2 => one(M::Lgdt, table),
            3 => one(M::Lidt, table),
            4 => one(M::Smsw, selector),
            6 => one(M::Lmsw, selector),
            _ => return None,
        },
        0x02 => two(M::Lar, register, O::Rm(v, Some(Width::Word))),
        0x03 => two(M::Lsl, register, O::Rm(v, Some(Width::Word))),
        0x06 => none(M::Clts),
        0x07 => none(M::Loadall),
        0x20 => two(M::Mov, general, O::Control(field)),
        0x21 => two(M::Mov, general, O::Debug(field)),
        0x22 => two(M::Mov, O::Control(field), general),
        0x23 => two(M::Mov, O::Debug(field), general),
        0x24 => two(M::Mov, general, O::Test(field)),
        0x26 => two(M::Mov, O::Test(field), general),
        0x80..=0x8f => one(JUMPS[usize::from(opcode & 15)], O::Target),
        0x90..=0x9f => one(SETS[usize::from(opcode & 15)], rm(Width::Byte)),
        0xa0 => one(M::Push, O::Segment(4)),
        0xa1 => one(M::Pop, O::Segment(4)),
        0xa3 => two(M::Bt, rm(v), register),
        0xa4 => three(M::Shld, rm(v), register, immediate),
        0xa5 => three(M::Shld, rm(v), register, cl),
        0xa8 => one(M::Push, O::Segment(5)),
        0xa9 => one(M::Pop, O::Segment(5)),
        0xab => two(M::Bts, rm(v), register),
        0xac => three(M::Shrd, rm(v), register, immediate),
        0xad => three(M::Shrd, rm(v), register, cl),
        0xaf => two(M::Imul, register, rm(v)),
        0xb2 => load_far(i, M::Lss, field),
        0xb3 => two(M::Btr, rm(v), register),
        0xb4 => load_far(i, M::Lfs, field),
        0xb5 => load_far(i, M::Lgs, field),
        0xb6 => two(M::Movzx, register, rm(Width::Byte)),
        0xb7 => two(M::Movzx, register, rm(Width::Word)),
        0xba => {
            let name = BIT_TESTS[usize::from(field.checked_sub(4)?)];
            two(name, rm(v), immediate)
        }
        0xbb => two(M::Btc, rm(v), register),
        0xbc => two(M::Bsf, register, rm(v)),
        0xbd => two(M::Bsr, register, rm(v)),
        0xbe => two(M::Movsx, register, rm(Width::Byte)),
        0xbf => two(M::Movsx, register, rm(Width::Word)),
        _ => return None,
    })
}

/// A number: hexadecimal, `h` suffix, a `0` before a leading letter.
fn number(f: &mut fmt::Formatter<'_>, value: u32) -> fmt::Result {
    let mut top = value;
    while top > 0xf {
        top >>= 4;
    }
    if top > 9 {
        f.write_str("0")?;
    }
    write!(f, "{value:x}h")
}

/// A memory operand without its size word.
fn memory(f: &mut fmt::Formatter<'_>, address: &Address, overridden: bool) -> fmt::Result {
    if overridden {
        write!(f, "{}:", SEGMENTS[address.segment as usize])?;
    }
    f.write_str("[")?;
    let names = if address.wide {
        Width::Dword
    } else {
        Width::Word
    };
    // Without an index, the scale applies to the base.
    let (plain, scaled) = match address.index {
        Some(_) => (address.base, address.index),
        None if address.scale != 0 => (None, address.base),
        None => (address.base, None),
    };
    if let Some(base) = plain {
        f.write_str(names.register(base))?;
    }
    if let Some(index) = scaled {
        if plain.is_some() {
            f.write_str("+")?;
        }
        f.write_str(names.register(index))?;
        let bare_ebp = address.wide && address.base.is_none() && index == 5;
        if address.scale != 0 || bare_ebp {
            write!(f, "*{}", 1u8 << address.scale)?;
        }
    }
    if plain.is_none() && scaled.is_none() {
        number(f, address.displacement)?;
    } else {
        let signed = if address.wide {
            address.displacement as i32
        } else {
            i32::from(address.displacement as u16 as i16)
        };
        if signed != 0 {
            f.write_str(if signed < 0 { "-" } else { "+" })?;
            number(f, signed.unsigned_abs())?;
        }
    }
    f.write_str("]")
}

/// Whether an operand names memory, and so shows a segment override.
const fn shows_segment(i: &Instruction, operand: Operand) -> bool {
    match operand {
        O::Offset(_) => true,
        O::Rm(..) | O::FarRm(_) => match i.modrm {
            Some(modrm) => matches!(modrm.place, Place::Memory(_)),
            None => false,
        },
        _ => false,
    }
}

/// Whether the operand size changes the effect, but not the text.
const fn hides_operand_size(i: &Instruction) -> bool {
    let field = match i.modrm {
        Some(modrm) => modrm.field,
        None => 0,
    };
    match i.map {
        // Segment registers and immediates on the stack, relative and far
        // transfers, returns, ENTER and LEAVE.
        Map::One => matches!(
            i.opcode,
            0x06 | 0x07
                | 0x0e
                | 0x16
                | 0x17
                | 0x1e
                | 0x1f
                | 0x68
                | 0x6a
                | 0x70..=0x7f
                | 0x9a
                | 0xc2
                | 0xc3
                | 0xc8..=0xcb
                | 0xe0..=0xe3
                | 0xe8..=0xeb
        ),
        // LGDT and LIDT load 24 or 32 bits of base.
        Map::Two => {
            matches!(i.opcode, 0x80..=0x8f | 0xa0 | 0xa1 | 0xa8 | 0xa9)
                || (i.opcode == 0x01 && matches!(field, 2 | 3))
        }
    }
}

/// Whether the instruction uses memory at an offset that no operand shows:
/// the string instructions and `XLAT`.
const fn hides_address_size(i: &Instruction) -> bool {
    matches!(i.map, Map::One) && matches!(i.opcode, 0x6c..=0x6f | 0xa4..=0xa7 | 0xaa..=0xaf | 0xd7)
}

/// One line of a listing.
#[derive(Clone, Copy, Debug)]
pub struct Line<'a> {
    /// The bytes of the instruction; one byte when it is data.
    bytes: &'a [u8],
    offset: u32,
    big: bool,
}

impl Line<'_> {
    /// Bytes that the line covers.
    #[must_use]
    pub const fn length(&self) -> u8 {
        self.bytes.len() as u8
    }

    fn operand(
        &self,
        f: &mut fmt::Formatter<'_>,
        i: &Instruction,
        operand: Operand,
    ) -> fmt::Result {
        let overridden = i.prefixes.segment.is_some();
        match operand {
            O::None => Ok(()),
            O::Register(width, field) => f.write_str(width.register(field)),
            O::Rm(width, pointer) => match i.modrm.map(|m| m.place) {
                Some(Place::Register(field)) => f.write_str(width.register(field)),
                Some(Place::Memory(address)) => {
                    if let Some(pointer) = pointer {
                        f.write_str(pointer.pointer())?;
                    }
                    memory(f, &address, overridden)
                }
                None => Ok(()),
            },
            O::FarRm(width) => {
                let pointer = match width {
                    Width::Dword => Width::Fword,
                    _ => Width::Dword,
                };
                f.write_str("far ")?;
                self.operand(f, i, O::Rm(width, Some(pointer)))
            }
            O::Offset(width) => {
                f.write_str(width.pointer())?;
                let address = Address {
                    base: None,
                    index: None,
                    scale: 0,
                    displacement: i.immediate,
                    segment: i.prefixes.segment.unwrap_or(crate::regs::Seg::Ds),
                    wide: i.address32,
                };
                memory(f, &address, overridden)
            }
            O::Segment(field) => f.write_str(SEGMENTS[usize::from(field)]),
            O::Control(field) => write!(f, "cr{field}"),
            O::Debug(field) => write!(f, "dr{field}"),
            O::Test(field) => write!(f, "tr{field}"),
            O::Number(value) => number(f, value),
            O::Target => {
                let target = self
                    .offset
                    .wrapping_add(u32::from(i.length))
                    .wrapping_add(i.immediate);
                number(f, if i.operand32 { target } else { target & 0xffff })
            }
            O::Far => {
                number(f, u32::from(i.second))?;
                f.write_str(":")?;
                number(f, i.immediate)
            }
        }
    }

    fn instruction(
        &self,
        f: &mut fmt::Formatter<'_>,
        i: &Instruction,
        (name, operands): Parts,
    ) -> fmt::Result {
        if i.prefixes.lock {
            f.write_str("lock ")?;
        }
        if let Some(repeat) = i.prefixes.repeat {
            let plain = matches!(
                (i.map, i.opcode),
                (Map::One, 0x6c..=0x6f | 0xa4 | 0xa5 | 0xaa..=0xad)
            );
            f.write_str(match repeat {
                Repeat::NotEqual => "repne ",
                Repeat::Equal if plain => "rep ",
                Repeat::Equal => "repe ",
            })?;
        }
        if let Some(segment) = i.prefixes.segment
            && !operands.iter().any(|&o| shows_segment(i, o))
        {
            write!(f, "{} ", SEGMENTS[segment as usize])?;
        }
        if i.prefixes.operand && hides_operand_size(i) {
            f.write_str(if i.operand32 { "o32 " } else { "o16 " })?;
        }
        if i.prefixes.address && hides_address_size(i) {
            f.write_str(if i.address32 { "a32 " } else { "a16 " })?;
        }
        f.write_str(name.text())?;
        let mut separator = " ";
        for operand in operands {
            if !matches!(operand, O::None) {
                f.write_str(separator)?;
                separator = ", ";
                self.operand(f, i, operand)?;
            }
        }
        Ok(())
    }
}

impl fmt::Display for Line<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Ok(i) = decode(&mut Slice(self.bytes), self.big) {
            let parts = match i.map {
                Map::One => first_map(&i),
                Map::Two => second_map(&i),
            };
            if let Some(parts) = parts {
                return self.instruction(f, &i, parts);
            }
        }
        write!(f, "{} ", M::Db.text())?;
        number(f, self.bytes.first().copied().map_or(0, u32::from))
    }
}

/// The bytes of a slice; it faults at the end.
struct Slice<'a>(&'a [u8]);

impl Source for Slice<'_> {
    type Fault = ();

    fn next(&mut self) -> Result<u8, ()> {
        let (first, rest) = self.0.split_first().ok_or(())?;
        self.0 = rest;
        Ok(*first)
    }
}

/// Disassemble the instruction at the start of `bytes`. `offset` is its
/// `EIP` and `big` the D bit of the code segment. Fifteen bytes are always
/// enough; `None` only when the slice ends before the instruction does.
#[must_use]
pub fn disassemble(bytes: &[u8], offset: u32, big: bool) -> Option<Line<'_>> {
    let length = match decode(&mut Slice(bytes), big) {
        Ok(instruction) => instruction.length,
        Err(Stop::Undefined | Stop::TooLong) => 1,
        Err(Stop::Fetch(())) => return None,
    };
    Some(Line {
        bytes: bytes.get(..usize::from(length))?,
        offset,
        big,
    })
}

#[cfg(test)]
mod tests;
