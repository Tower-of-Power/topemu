// SPDX-License-Identifier: MPL-2.0
// Construct a linked ELF32 in memory, with `.text` at $200. Its symbol table
// names one routine, and its DWARF v4 CU names a second, absent from the ELF
// symbol table.
pub fn executable(big: bool) -> Vec<u8> {
    linked(big, 0x200, 0x204)
}

pub fn linked(big: bool, entry: u32, inner: u32) -> Vec<u8> {
    let u16b = |v: u16| {
        if big {
            v.to_be_bytes()
        } else {
            v.to_le_bytes()
        }
    };
    let u32b = |v: u32| {
        if big {
            v.to_be_bytes()
        } else {
            v.to_le_bytes()
        }
    };
    let mut file = vec![0; 52];
    file[..7].copy_from_slice(&[0x7f, b'E', b'L', b'F', 1, if big { 2 } else { 1 }, 1]);
    file[16..18].copy_from_slice(&u16b(2));
    file[18..20].copy_from_slice(&u16b(if big { 4 } else { 220 }));
    file[20..24].copy_from_slice(&u32b(1));
    file[40..42].copy_from_slice(&u16b(52));
    file[46..48].copy_from_slice(&u16b(40));
    file[48..50].copy_from_slice(&u16b(7));
    file[50..52].copy_from_slice(&u16b(1));
    let mut headers = vec![[0u32; 10]];
    let mut names = vec![0u8];
    let section_names = [
        ".shstrtab",
        ".text",
        ".strtab",
        ".symtab",
        ".debug_abbrev",
        ".debug_info",
    ];
    let mut offsets = vec![];
    for name in section_names {
        offsets.push(u32::try_from(names.len()).unwrap());
        names.extend(name.as_bytes());
        names.push(0);
    }
    let mut section = |ty, flags, address, link, entry_size, data: &[u8]| {
        headers.push([
            offsets[headers.len() - 1],
            ty,
            flags,
            address,
            u32::try_from(file.len()).unwrap(),
            u32::try_from(data.len()).unwrap(),
            link,
            0,
            1,
            entry_size,
        ]);
        file.extend(data);
    };
    section(3, 0, 0, 0, 0, &names);
    section(1, 6, 0x200, 0, 0, &[0; 8]);
    section(3, 0, 0, 0, 0, b"\0entry\0");
    let mut symbols = vec![0; 16];
    symbols.extend(u32b(1));
    symbols.extend(u32b(entry));
    symbols.extend(u32b(2));
    symbols.extend([0x12, 0]);
    symbols.extend(u16b(2));
    section(2, 0, 0, 3, 16, &symbols);
    // CU with children; subprogram has an inline name and a target address.
    section(
        1,
        0,
        0,
        0,
        0,
        &[1, 0x11, 1, 0, 0, 2, 0x2e, 0, 3, 8, 0x11, 1, 0, 0, 0],
    );
    let mut info = Vec::from(u16b(4));
    info.extend(u32b(0));
    info.extend([4, 1, 2]);
    info.extend(b"inner\0");
    info.extend(u32b(inner));
    info.push(0);
    let mut unit = Vec::from(u32b(u32::try_from(info.len()).unwrap()));
    unit.extend(info);
    section(1, 0, 0, 0, 0, &unit);
    let shoff = u32::try_from(file.len()).unwrap();
    file[32..36].copy_from_slice(&u32b(shoff));
    for header in headers {
        for value in header {
            file.extend(u32b(value));
        }
    }
    file
}
