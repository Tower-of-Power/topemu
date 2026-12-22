// SPDX-License-Identifier: MPL-2.0
//! V810 ELF files written by hand, shared by the reader tests and the session
//! debugger tests.
use alloc::{vec, vec::Vec};
use top_probe::symbols::v810::EM_PCFX_V810;

pub const TEXT: u32 = 0xfff0_0000;
pub const RESET: u32 = 0xffff_fff0;

/// Name, type, flags, address, data, link and entry size.
type Section<'a> = (&'a str, u32, u32, u32, &'a [u8], u32, u32);

pub struct Fixture {
    pub machine: u16,
    pub class: u8,
    pub data: u8,
    pub kind: u16,
    pub text: u32,
    pub line_version: u16,
}

impl Default for Fixture {
    fn default() -> Self {
        Self {
            machine: EM_PCFX_V810,
            class: 1,
            data: 1,
            kind: 2,
            text: TEXT,
            line_version: 2,
        }
    }
}

fn debug_line(version: u16, text: u32) -> Vec<u8> {
    let mut header = vec![
        2,    // minimum_instruction_length
        1,    // default_is_stmt
        0xfb, // line_base
        14,   // line_range
        10,   // opcode_base
        0, 1, 1, 1, 1, 0, 0, 0, 1,
    ];
    header.push(0); // no include directories
    header.extend(b"mailbox.s\0");
    header.extend([0, 0, 0, 0]);
    let mut program = Vec::new();
    // One sequence: (line, address) rows of file 1, then the end. Advances are
    // in instructions of two bytes; operands stay single-byte LEB128.
    let mut sequence = |rows: &[(u8, u32)], end: u32| {
        // DW_LNE_set_address.
        program.extend([0, 5, 2]);
        program.extend(rows[0].1.to_le_bytes());
        let mut line = 1;
        let mut address = rows[0].1;
        for &(next_line, next_address) in rows {
            // DW_LNS_advance_pc, DW_LNS_advance_line, DW_LNS_copy.
            program.extend([2, u8::try_from((next_address - address) / 2).unwrap()]);
            program.extend([3, next_line - line, 1]);
            (line, address) = (next_line, next_address);
        }
        program.extend([2, u8::try_from((end - address) / 2).unwrap(), 0, 1, 1]);
    };
    sequence(&[(10, text), (11, text + 4), (14, text + 8)], text + 12);
    sequence(&[(30, RESET), (31, RESET + 4)], RESET + 10);
    let mut unit = version.to_le_bytes().to_vec();
    unit.extend(u32::try_from(header.len()).unwrap().to_le_bytes());
    unit.extend(header);
    unit.extend(program);
    let mut line = u32::try_from(unit.len()).unwrap().to_le_bytes().to_vec();
    line.extend(unit);
    line
}

/// A compile unit that owns the line table and names one label.
fn debug_info(text: u32) -> (Vec<u8>, Vec<u8>) {
    let abbrev = vec![
        1, 0x11, 1, 0x10, 0x06, 0x1b, 0x08, 0, 0, // CU: stmt_list data4, comp_dir string
        2, 0x0a, 0, 0x03, 0x08, 0x11, 0x01, 0, 0, // label: name string, low_pc addr
        0,
    ];
    let mut unit = 2u16.to_le_bytes().to_vec();
    unit.extend(0u32.to_le_bytes());
    unit.extend([4, 1]);
    unit.extend(0u32.to_le_bytes());
    unit.extend(b"testroms/pcfx\0");
    unit.push(2);
    unit.extend(b"dwarf_only\0");
    unit.extend((text + 8).to_le_bytes());
    unit.push(0);
    let mut info = u32::try_from(unit.len()).unwrap().to_le_bytes().to_vec();
    info.extend(unit);
    (abbrev, info)
}

impl Fixture {
    pub fn build(&self) -> Vec<u8> {
        let strings = b"\0_start\0fixture_done\0_reset\0.Ldone\0mailbox\0";
        let symbol = |name: u32, value: u32, info: u8, section: u16| {
            let mut entry = name.to_le_bytes().to_vec();
            entry.extend(value.to_le_bytes());
            entry.extend(0u32.to_le_bytes());
            entry.extend([info, 0]);
            entry.extend(section.to_le_bytes());
            entry
        };
        let mut symbols = vec![0; 16];
        symbols.extend(symbol(1, self.text, 0x12, 1));
        symbols.extend(symbol(8, self.text + 8, 0x10, 1));
        symbols.extend(symbol(21, RESET, 0x12, 2));
        symbols.extend(symbol(28, self.text + 8, 0x00, 1));
        symbols.extend(symbol(35, 0x1000, 0x10, 0xfff1)); // SHN_ABS
        let (abbrev, info) = debug_info(self.text);
        let lines = debug_line(self.line_version, self.text);
        let sections: [Section<'_>; 8] = [
            (".text", 1, 6, self.text, &[0; 12], 0, 0),
            (".reset", 1, 6, RESET, &[0; 10], 0, 0),
            (".symtab", 2, 0, 0, &symbols, 4, 16),
            (".strtab", 3, 0, 0, strings, 0, 0),
            (".debug_abbrev", 1, 0, 0, &abbrev, 0, 0),
            (".debug_info", 1, 0, 0, &info, 0, 0),
            (".debug_line", 1, 0, 0, &lines, 0, 0),
            (".shstrtab", 3, 0, 0, &[], 0, 0),
        ];
        let mut names = vec![0u8];
        let offsets: Vec<u32> = sections
            .iter()
            .map(|section| {
                let offset = u32::try_from(names.len()).unwrap();
                names.extend(section.0.as_bytes());
                names.push(0);
                offset
            })
            .collect();
        let mut file = vec![0; 52];
        file[..7].copy_from_slice(&[0x7f, b'E', b'L', b'F', self.class, self.data, 1]);
        file[16..18].copy_from_slice(&self.kind.to_le_bytes());
        file[18..20].copy_from_slice(&self.machine.to_le_bytes());
        file[20..24].copy_from_slice(&1u32.to_le_bytes());
        file[24..28].copy_from_slice(&RESET.to_le_bytes());
        file[40..42].copy_from_slice(&52u16.to_le_bytes());
        file[46..48].copy_from_slice(&40u16.to_le_bytes());
        file[48..50].copy_from_slice(&9u16.to_le_bytes());
        file[50..52].copy_from_slice(&8u16.to_le_bytes());
        let mut headers = vec![[0u32; 10]];
        for (index, &(name, kind, flags, address, data, link, entry)) in sections.iter().enumerate()
        {
            let data = if name == ".shstrtab" { &names } else { data };
            headers.push([
                offsets[index],
                kind,
                flags,
                address,
                u32::try_from(file.len()).unwrap(),
                u32::try_from(data.len()).unwrap(),
                link,
                0,
                1,
                entry,
            ]);
            file.extend_from_slice(data);
        }
        let section_offset = u32::try_from(file.len()).unwrap();
        file[32..36].copy_from_slice(&section_offset.to_le_bytes());
        for header in headers {
            for value in header {
                file.extend(value.to_le_bytes());
            }
        }
        file
    }
}
