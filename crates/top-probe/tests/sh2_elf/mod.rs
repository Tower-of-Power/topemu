// SPDX-License-Identifier: MPL-2.0
//! SH-2 ELF files written by hand, shared by the reader tests and the MCP
//! session tests. Code runs in SDRAM and in the cartridge.

pub const TEXT: u32 = 0x0600_0000;
pub const ROM: u32 = 0x0200_0200;
pub const PATH: &str = "testroms/mars/mars.c";

/// Name, type, flags, address, data, link and entry size.
type Section<'a> = (&'a str, u32, u32, u32, &'a [u8], u32, u32);

pub struct Fixture {
    pub machine: u16,
    pub class: u8,
    /// 2 is big-endian. With 1 the whole file is little-endian.
    pub data: u8,
    pub kind: u16,
    /// Keep the names in `.dynsym`, as a stripped file does.
    pub dynamic: bool,
    /// Store the symbols in the opposite order.
    pub reverse: bool,
    pub line_version: u16,
    /// Replaces the whole `.debug_line` section.
    pub lines: Option<Vec<u8>>,
    /// More symbols, as (name, address, `st_info`).
    pub extra: Vec<(&'static str, u32, u8)>,
}

impl Default for Fixture {
    fn default() -> Self {
        Self {
            machine: 42,
            class: 1,
            data: 2,
            kind: 2,
            dynamic: false,
            reverse: false,
            line_version: 2,
            lines: None,
            extra: Vec::new(),
        }
    }
}

impl Fixture {
    fn half(&self, value: u16) -> [u8; 2] {
        if self.data == 1 {
            value.to_le_bytes()
        } else {
            value.to_be_bytes()
        }
    }

    fn word(&self, value: u32) -> [u8; 4] {
        if self.data == 1 {
            value.to_le_bytes()
        } else {
            value.to_be_bytes()
        }
    }

    fn size(&self, bytes: &[u8]) -> [u8; 4] {
        self.word(u32::try_from(bytes.len()).unwrap())
    }

    fn line_header(&self) -> Vec<u8> {
        let mut header = vec![2]; // minimum_instruction_length
        if self.line_version >= 4 {
            header.push(1); // maximum_operations_per_instruction
        }
        header.extend([
            1,    // default_is_stmt
            0xfb, // line_base
            14,   // line_range
            10,   // opcode_base
            0, 1, 1, 1, 1, 0, 0, 0, 1,
        ]);
        if self.line_version >= 5 {
            // One directory format (path, string), then the directory.
            header.extend([1, 1, 8, 1]);
            header.extend(b"testroms/mars\0");
            // Two file formats (path string, directory data1), then two files.
            header.extend([2, 1, 8, 2, 0x0b, 2]);
            header.extend(b"mars.c\0\0mars.c\0\0");
        } else {
            header.push(0); // no include directories
            header.extend(b"mars.c\0");
            header.extend([0, 0, 0, 0]);
        }
        header
    }

    /// The `.debug_line` section for both code areas.
    pub fn debug_line(&self) -> Vec<u8> {
        let mut program = Vec::new();
        // One sequence: (line, address) rows of file 1, then the end. Advances
        // count instructions of two bytes. Operands stay single-byte LEB128.
        let mut sequence = |rows: &[(u8, u32)], end: u32| {
            program.extend([0, 5, 2]); // DW_LNE_set_address
            program.extend(self.word(rows[0].1));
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
        sequence(&[(10, TEXT), (11, TEXT + 4), (14, TEXT + 8)], TEXT + 12);
        sequence(&[(30, ROM), (31, ROM + 4)], ROM + 8);
        let header = self.line_header();
        let mut unit = self.half(self.line_version).to_vec();
        if self.line_version >= 5 {
            unit.extend([4, 0]); // address_size, segment_selector_size
        }
        unit.extend(self.size(&header));
        unit.extend(header);
        unit.extend(program);
        let mut section = self.size(&unit).to_vec();
        section.extend(unit);
        section
    }

    /// A compile unit that owns the line table and names one label.
    fn debug_info(&self) -> (Vec<u8>, Vec<u8>) {
        let abbrev = vec![
            1, 0x11, 1, 0x10, 0x06, 0x1b, 0x08, 0, 0, // CU: stmt_list data4, comp_dir string
            2, 0x0a, 0, 0x03, 0x08, 0x11, 0x01, 0, 0, // label: name string, low_pc addr
            0,
        ];
        let mut unit = self.half(2).to_vec();
        unit.extend(self.word(0));
        unit.extend([4, 1]);
        unit.extend(self.word(0));
        unit.extend(b"testroms/mars\0");
        unit.push(2);
        unit.extend(b"dwarf_only\0");
        unit.extend(self.word(TEXT + 4));
        unit.push(0);
        let mut info = self.size(&unit).to_vec();
        info.extend(unit);
        (abbrev, info)
    }

    /// Symbol and string tables. One name has no spelling in the debugger.
    fn names(&self) -> (Vec<u8>, Vec<u8>) {
        let mut strings = vec![0];
        let mut rows = Vec::new();
        let extra = self.extra.iter();
        let extra = extra.map(|&(name, value, info)| (name, value, 0, info, 1));
        let fixed = [
            ("start_alias", TEXT, 0, 0x00, 1),
            ("_start", TEXT, 8, 0x12, 1),
            ("Shared", TEXT + 8, 4, 0x11, 1),
            (".Lskip", TEXT + 2, 0, 0x00, 1),
            ("bad-name", TEXT + 2, 0, 0x10, 1),
            ("RomMain", ROM, 0, 0x12, 2),
            ("absolute", 0x1000, 0, 0x10, 0xfff1), // SHN_ABS
        ];
        for (name, value, size, info, section) in fixed.into_iter().chain(extra) {
            let mut row = self.size(&strings).to_vec();
            row.extend(self.word(value));
            row.extend(self.word(size));
            row.extend([info, 0]);
            row.extend(self.half(section));
            rows.push(row);
            strings.extend(name.as_bytes());
            strings.push(0);
        }
        if self.reverse {
            rows.reverse();
        }
        let mut symbols = vec![0; 16];
        symbols.extend(rows.concat());
        (symbols, strings)
    }

    pub fn build(&self) -> Vec<u8> {
        let (symbols, strings) = self.names();
        let (abbrev, info) = self.debug_info();
        let lines = self.lines.clone().unwrap_or_else(|| self.debug_line());
        let (table, kind, text) = if self.dynamic {
            (".dynsym", 11, ".dynstr")
        } else {
            (".symtab", 2, ".strtab")
        };
        let sections: [Section<'_>; 8] = [
            (".text", 1, 6, TEXT, &[0; 12], 0, 0),
            (".rom", 1, 6, ROM, &[0; 8], 0, 0),
            (table, kind, 0, 0, &symbols, 4, 16),
            (text, 3, 0, 0, &strings, 0, 0),
            (".debug_abbrev", 1, 0, 0, &abbrev, 0, 0),
            (".debug_info", 1, 0, 0, &info, 0, 0),
            (".debug_line", 1, 0, 0, &lines, 0, 0),
            (".shstrtab", 3, 0, 0, &[], 0, 0),
        ];
        let mut names = vec![0u8];
        let mut offsets = Vec::new();
        for section in &sections {
            offsets.push(u32::try_from(names.len()).unwrap());
            names.extend(section.0.as_bytes());
            names.push(0);
        }
        let mut file = vec![0; 52];
        file[..7].copy_from_slice(&[0x7f, b'E', b'L', b'F', self.class, self.data, 1]);
        file[16..18].copy_from_slice(&self.half(self.kind));
        file[18..20].copy_from_slice(&self.half(self.machine));
        file[20..24].copy_from_slice(&self.word(1));
        file[24..28].copy_from_slice(&self.word(TEXT));
        file[40..42].copy_from_slice(&self.half(52));
        file[46..48].copy_from_slice(&self.half(40));
        file[48..50].copy_from_slice(&self.half(9));
        file[50..52].copy_from_slice(&self.half(8));
        // The headers come last, so every shorter prefix is a damaged file.
        let mut headers = vec![0; 40];
        for (offset, &(name, kind, flags, address, data, link, entry)) in
            offsets.into_iter().zip(&sections)
        {
            let data = if name == ".shstrtab" {
                names.as_slice()
            } else {
                data
            };
            for value in [offset, kind, flags, address] {
                headers.extend(self.word(value));
            }
            headers.extend(self.size(&file));
            headers.extend(self.size(data));
            for value in [link, 0, 1, entry] {
                headers.extend(self.word(value));
            }
            file.extend_from_slice(data);
        }
        let start = self.size(&file);
        file[32..36].copy_from_slice(&start);
        file.extend(headers);
        file
    }
}
