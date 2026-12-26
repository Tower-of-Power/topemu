// SPDX-License-Identifier: MPL-2.0
// Minimal RAR4 stored blocks. Construct headers separately so tests can
// declare large sizes or unsupported flags without creating huge payloads.
fn block(bytes: &mut Vec<u8>, kind: u8, flags: u16, body: &[u8]) {
    let len = u16::try_from(7 + body.len()).unwrap();
    let start = bytes.len();
    bytes.extend([0, 0, kind]);
    bytes.extend(flags.to_le_bytes());
    bytes.extend(len.to_le_bytes());
    bytes.extend(body);
    let crc = crc32fast::hash(&bytes[start + 2..]).to_le_bytes();
    bytes[start..start + 2].copy_from_slice(&crc[..2]);
}

pub fn stored(members: &[(&str, &[u8])]) -> Vec<u8> {
    archive(members, 0, 0, None)
}

pub fn archive(
    members: &[(&str, &[u8])],
    main_flags: u16,
    flags: u16,
    size: Option<u32>,
) -> Vec<u8> {
    let mut bytes = b"Rar!\x1a\x07\0".to_vec();
    block(&mut bytes, 0x73, main_flags, &[0; 6]);
    for &(name, data) in members {
        let packed = u32::try_from(data.len()).unwrap();
        let mut body = packed.to_le_bytes().to_vec();
        body.extend(size.unwrap_or(packed).to_le_bytes());
        body.push(2); // Windows
        body.extend(crc32fast::hash(data).to_le_bytes());
        body.extend([0; 4]); // timestamp
        body.extend([29, 0x30]); // unpack version, store
        body.extend(u16::try_from(name.len()).unwrap().to_le_bytes());
        body.extend(0x20_u32.to_le_bytes());
        body.extend(name.as_bytes());
        block(&mut bytes, 0x74, 0x8000 | flags, &body);
        bytes.extend(data);
    }
    block(&mut bytes, 0x7b, 0, &[]);
    bytes
}
