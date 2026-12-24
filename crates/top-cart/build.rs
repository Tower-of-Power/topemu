// SPDX-License-Identifier: MPL-2.0

fn main() {
    #[cfg(feature = "board-exceptions")]
    profiles::generate();
}

#[cfg(feature = "board-exceptions")]
mod profiles {
    use std::{
        collections::BTreeMap,
        env, fs,
        io::Write,
        path::{Path, PathBuf},
    };

    const CSV: &str = "../../docs/specs/md/board-profiles.csv";

    struct Row<'a> {
        columns: &'a [&'a str],
        values: &'a [&'a str],
    }

    impl Row<'_> {
        fn field(&self, name: &str) -> &str {
            let index = self
                .columns
                .iter()
                .position(|&column| column == name)
                .unwrap();
            self.values[index]
        }

        fn read<T: core::str::FromStr>(&self, name: &str) -> T {
            self.field(name)
                .parse()
                .unwrap_or_else(|_| panic!("invalid {name} in {}", self.field("sha1")))
        }

        fn address(&self, name: &str) -> u32 {
            u32::from_str_radix(self.field(name).strip_prefix("0x").unwrap(), 16).unwrap()
        }

        fn sha1(&self) -> [u8; 20] {
            let hash = self.field("sha1");
            assert_eq!(hash.len(), 40);
            core::array::from_fn(|i| u8::from_str_radix(&hash[2 * i..2 * i + 2], 16).unwrap())
        }

        fn board(&self) -> String {
            let mapper = match self.field("mapper") {
                value @ ("Linear" | "Svp" | "Flatmap64" | "Ssf" | "MegaSdSsf2"
                | "MegaSdWritable" | "MegaNet" | "Xband") => {
                    format!("Mapper::{value}")
                }
                "PierSolar" => "Mapper::PierSolar { boot_offset: 0 }".into(),
                value => panic!("unsupported exception mapper {value}"),
            };
            let save = match self.field("save_kind") {
                "none" => "ProfileSave::None".into(),
                // The mapper contains this EEPROM, so the board has no separate save.
                "spi_eeprom" => {
                    assert_eq!(self.field("mapper"), "PierSolar");
                    assert_eq!(self.read::<u32>("save_size_bytes"), 0x1_0000);
                    assert!(self.read::<bool>("retained"));
                    "ProfileSave::None".into()
                }
                "i2c_eeprom" => self.serial(),
                "sram" | "fram" | "parallel_eeprom" => self.parallel(),
                value => panic!("unsupported exception save {value}"),
            };
            let jcart: bool = self.read("jcart");
            format!("Some(Profile {{ mapper: {mapper}, save: {save}, jcart: {jcart} }})")
        }

        fn serial(&self) -> String {
            let part = self.field("save_chip");
            let expected_bytes = match part {
                "X24c01" | "At24c01" => 128,
                "X24c02" | "At24c02" => 256,
                "At24c04" => 512,
                "At24c08" => 1024,
                "At24c16" => 2048,
                "C24c65" => 8192,
                _ => panic!("unsupported EEPROM part {part}"),
            };
            assert_eq!(self.read::<u16>("save_size_bytes"), expected_bytes);
            let wiring = self.field("wiring");
            let pins = match wiring {
                "Sega" => (0, 0, 1),
                "Ea" => (7, 7, 6),
                "Acclaim16" => (0, 1, 1),
                "Acclaim32" => (0, 0, 0),
                "Codemasters" => (0, 7, 1),
                _ => panic!("unsupported EEPROM wiring {wiring}"),
            };
            assert_eq!(
                (
                    self.read::<u8>("sda_in_bit"),
                    self.read::<u8>("sda_out_bit"),
                    self.read::<u8>("scl_bit")
                ),
                pins
            );
            assert!(self.read::<bool>("retained"));
            format!("ProfileSave::Serial(Part::{part}, Wiring::{wiring})")
        }

        fn parallel(&self) -> String {
            let kind = match self.field("save_kind") {
                "fram" => "Fram",
                "parallel_eeprom" => "ParallelEeprom",
                _ => "Sram",
            };
            let lane = self.field("lane");
            let start = self.address("save_start");
            let end = self.address("save_end");
            let bytes: u32 = self.read("save_size_bytes");
            let retained: bool = self.read("retained");
            assert!(start <= end && end < 0x80_0000 && (1..=0x80_0000).contains(&bytes));
            assert!(match lane {
                "Odd" => start & end & 1 == 1,
                "Even" => (start | end) & 1 == 0,
                "Both" => true,
                _ => false,
            });
            // The parallel EEPROM boards have no latch for the `$A130F1` bits.
            let gate = if self.field("mapper") == "Xband" || kind == "ParallelEeprom" {
                "SaveGate::Always"
            } else {
                "SaveGate::Standard { protect_wired: true }"
            };
            format!(
                "ProfileSave::Parallel(ParallelSave {{ start: {start}, end: {end},                 lane: Lane::{lane}, bytes: {bytes}, kind: ParallelKind::{kind},                 gate: {gate}, retained: {retained},                 other_lane_rom: true }})"
            )
        }
    }

    /// Reads the catalog's CSV records, including quoted commas and newlines.
    /// The typed columns do not contain escaped quotes. Free-text fields are
    /// skipped, so doubled quotes do not need to be decoded.
    fn records(mut input: &str) -> impl Iterator<Item = Vec<&str>> {
        std::iter::from_fn(move || {
            if input.is_empty() {
                return None;
            }
            let mut fields = Vec::new();
            let mut quoted = false;
            let mut start = 0;
            for (index, byte) in input.bytes().enumerate() {
                match byte {
                    b'"' => quoted = !quoted,
                    b',' | b'\n' if !quoted => {
                        fields.push(input[start..index].trim_end_matches('\r').trim_matches('"'));
                        if byte == b'\n' {
                            input = &input[index + 1..];
                            return Some(fields);
                        }
                        start = index + 1;
                    }
                    _ => {}
                }
            }
            assert!(!quoted, "unterminated quote in board profile CSV");
            fields.push(input[start..].trim_end_matches('\r').trim_matches('"'));
            input = "";
            Some(fields)
        })
    }

    /// The board has one row for each of its two chips, told apart by size.
    fn write_lock_on(dir: &Path, mut chips: Vec<(u32, [u8; 20])>) {
        chips.sort_unstable();
        let [(0x4_0000, patch), (0x20_0000, base)] = chips[..] else {
            panic!("the lock-on board needs one 2 MiB and one 256 KiB row");
        };
        let table = format!(
            "Chips {{ base: Chip {{ sha1: {base:?}, bytes: 0x20_0000 }}, \
             patch: Chip {{ sha1: {patch:?}, bytes: 0x4_0000 }} }}"
        );
        fs::write(dir.join("lock_on.rs"), table).unwrap();
    }

    pub(super) fn generate() {
        println!("cargo:rerun-if-changed={CSV}");
        let input = fs::read_to_string(CSV).unwrap();
        let mut records = records(&input);
        let columns = records.next().unwrap();
        let mut entries = BTreeMap::new();
        let mut lock_on = Vec::new();
        for values in records {
            assert_eq!(values.len(), columns.len(), "malformed board profile row");
            let row = Row {
                columns: &columns,
                values: &values,
            };
            if row.field("mapper") == "LockOn" {
                lock_on.push((row.read::<u32>("rom_size_bytes"), row.sha1()));
            }
            // Paired boards require both images and a supplied profile.
            if matches!(row.field("mapper"), "LockOn" | "Codemasters2In1") {
                continue;
            }
            let profile = match row.field("role") {
                "reference" => continue,
                "exception" => Some(row.board()),
                "unresolved" => None,
                role => panic!("unexpected board profile role {role}"),
            };
            let sha1 = row.sha1();
            let bytes = row.read::<u32>("rom_size_bytes");
            match entries.entry(sha1) {
                std::collections::btree_map::Entry::Vacant(entry) => {
                    entry.insert((bytes, profile));
                }
                std::collections::btree_map::Entry::Occupied(entry) => {
                    let (original_bytes, original_profile) = entry.get();
                    assert!(
                        profile.is_none() && original_profile.is_none() && bytes == *original_bytes,
                        "conflicting exception rows for {}",
                        row.field("sha1")
                    );
                }
            }
        }
        let dir = PathBuf::from(env::var_os("OUT_DIR").unwrap());
        write_lock_on(&dir, lock_on);
        let mut out = fs::File::create(dir.join("board_profiles.rs")).unwrap();
        writeln!(out, "&[").unwrap();
        for (sha1, (bytes, profile)) in entries {
            let profile = profile.as_deref().unwrap_or("None");
            writeln!(
                out,
                "BoardProfileRow {{ sha1: {sha1:?}, bytes: {bytes}, profile: {profile} }},"
            )
            .unwrap();
        }
        writeln!(out, "]").unwrap();
    }
}
