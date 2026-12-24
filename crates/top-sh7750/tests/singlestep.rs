// SPDX-License-Identifier: MPL-2.0
//! The external single-step vectors. They come from the interpreter of one
//! emulator, so a difference is a question for the documents, not a proof.
//!
//! The vectors run every instruction with random registers and know no
//! exception. Where the documents make the processor raise one, this runner
//! asks for that exception and nothing else (see [`Vector::fault`]). The
//! approximate instructions are compared within the documented error.

use std::collections::{BTreeMap, BTreeSet};
use std::{env, fs, path::PathBuf, process::Command};

use top_sh7750::bus::{Bus, CacheOp, Fault};
use top_sh7750::cpu::{Cpu, Event};
use top_sh7750::decode::{self, Op, flag};
use top_sh7750::exception::Exception;
use top_sh7750::regs::{Registers, fpscr, sr};

const MANIFEST: &str = include_str!("../../../corpus/singlestep/sh4.sha256");
const EXCEPTIONS: &str = include_str!("../../../corpus/singlestep/sh4.exceptions.tsv");

/// Vectors in one file.
const PER_FILE: usize = 500;
/// Instructions one vector runs.
const LENGTH: usize = 4;

/// Prints the SHA-256 of every file named on the command line.
const HASH: &str = r"
import hashlib, pathlib, sys
for name in sys.argv[1:]:
    print(hashlib.sha256(pathlib.Path(name).read_bytes()).hexdigest())
";

fn data_lines(text: &str) -> impl Iterator<Item = &str> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
}

/// Reads little-endian fields from a vector file.
struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn bytes<const N: usize>(&mut self) -> [u8; N] {
        let (head, rest) = self.0.split_first_chunk().expect("a whole field");
        self.0 = rest;
        *head
    }
    fn word(&mut self) -> u32 {
        u32::from_le_bytes(self.bytes())
    }
    fn long(&mut self) -> u64 {
        u64::from_le_bytes(self.bytes())
    }
    fn words<const N: usize>(&mut self) -> [u32; N] {
        [(); N].map(|()| self.word())
    }

    /// The registers of one state. The files list the visible bank of the
    /// general registers first, but the visible FPU bank last.
    fn registers(&mut self) -> Registers {
        let [_size, _tag] = self.words();
        let mut regs = Registers::power_on();
        regs.r = self.words();
        regs.r_bank = self.words();
        regs.xf = self.words();
        regs.fr = self.words();
        [regs.pc, regs.gbr, regs.sr, regs.ssr, regs.spc, regs.vbr] = self.words();
        [regs.sgr, regs.dbr, regs.macl, regs.mach, regs.pr] = self.words();
        [regs.fpscr, regs.fpul] = self.words();
        // The bits that do not exist read zero on the processor.
        regs.fpscr &= fpscr::WRITABLE;
        regs
    }
}

/// One data access.
#[derive(Clone, Copy, Debug)]
struct Access {
    address: u32,
    value: u64,
    size: u32,
}

impl Access {
    /// The bytes by address.
    fn bytes(self) -> impl Iterator<Item = (u32, u8)> {
        let bytes = self.value.to_le_bytes().into_iter();
        (0..self.size)
            .zip(bytes)
            .map(move |(at, byte)| (self.address.wrapping_add(at), byte))
    }
}

struct Vector {
    initial: Registers,
    wanted: Registers,
    /// Where each of the four instructions came from.
    fetches: [u32; LENGTH],
    read: Option<Access>,
    write: Option<Access>,
    code: [u16; 5],
}

impl Vector {
    fn read(reader: &mut Reader<'_>) -> Self {
        let _size = reader.word();
        let (initial, wanted) = (reader.registers(), reader.registers());
        let [_size, _tag, _count] = reader.words();
        let (mut read, mut write) = (None, None);
        let fetches = [(); LENGTH].map(|()| {
            let [actions, fetch, _word, write_address] = reader.words();
            let written = reader.long();
            let [write_size, read_address] = reader.words();
            let (value, size) = (reader.long(), reader.word());
            if actions & 1 != 0 {
                read = Some(Access {
                    address: read_address,
                    value,
                    size,
                });
            }
            if actions & 2 != 0 {
                write = Some(Access {
                    address: write_address,
                    value: written,
                    size: write_size,
                });
            }
            fetch
        });
        let [_size, _tag] = reader.words();
        let code = reader
            .words()
            .map(|word: u32| u16::try_from(word).expect("an opcode"));
        Self {
            initial,
            wanted,
            fetches,
            read,
            write,
            code,
        }
    }

    /// The instruction under test.
    fn word(&self) -> u16 {
        self.code[1]
    }

    /// The exception the documents ask for and the vectors do not know:
    /// a privileged address or instruction in user mode, the FPU switched
    /// off, a data address that is not a multiple of the access size.
    fn fault(&self) -> Option<Exception> {
        let user = |regs: &Registers| !regs.privileged();
        let outside = |address: u32| address >= 0x8000_0000;
        let fetch = |regs: &Registers, at: u32| at % 2 != 0 || user(regs) && outside(at);
        let entry = decode::lookup(self.word()).expect("a defined instruction");
        let has = |bit: u8| entry.flags & bit != 0;

        if self.fetches[..2].iter().any(|at| fetch(&self.initial, *at)) {
            return Some(Exception::InstructionAddressError);
        }
        if user(&self.initial) && has(flag::PRIVILEGED) {
            return Some(Exception::IllegalInstruction);
        }
        if self.initial.sr & sr::FD != 0 && has(flag::FPU) {
            return Some(Exception::FpuDisable);
        }
        // The store queues are open to user mode.
        let bad = |access: &Access| {
            access.address % access.size != 0
                || user(&self.initial)
                    && outside(access.address)
                    && access.address >> 26 != 0xE000_0000 >> 26
        };
        if self.read.as_ref().is_some_and(bad) {
            return Some(Exception::DataAddressErrorRead);
        }
        // The vectors do not list the address of a cache operation.
        let cache = matches!(entry.op, Op::Ocbi | Op::Ocbp | Op::Ocbwb).then(|| Access {
            address: self.initial.r[decode::n(self.word())],
            value: 0,
            size: 1,
        });
        if self.write.as_ref().or(cache.as_ref()).is_some_and(bad) {
            return Some(Exception::DataAddressErrorWrite);
        }
        // The slot of RTE is still fetched in the old mode.
        let slot = if has(flag::DELAYED) {
            &self.initial
        } else {
            &self.wanted
        };
        if fetch(slot, self.fetches[2]) || fetch(&self.wanted, self.fetches[3]) {
            return Some(Exception::InstructionAddressError);
        }
        None
    }

    /// Why the vector cannot judge the core: its source does not follow the
    /// documents there, or they leave the case open.
    fn unfit(&self) -> bool {
        let word = self.word();
        let entry = decode::lookup(word).expect("a defined instruction");
        let bank = |regs: &Registers| Registers::bank1_visible(regs.sr);
        match entry.op {
            // The slot of RTE works with the restored SR, so with its bank.
            // The source changes the bank after the slot.
            Op::Rte => bank(&self.initial) != bank(&self.wanted),
            // The divisor is read before the dividend is shifted. The source
            // shifts first, which shows when both are the same register.
            Op::Div1 => decode::n(word) == decode::m(word),
            // Rounding mode 3 is reserved.
            _ => {
                entry.flags & (flag::FPU | flag::MEMORY) == flag::FPU
                    && self.initial.fpscr & fpscr::RM == 3
            }
        }
    }

    /// True when an operand of the arithmetic is denormalised, which with
    /// FPSCR.DN clear raises the FPU error.
    fn denormal_operand(&self) -> bool {
        let regs = &self.initial;
        let word = self.word();
        let mut fields = vec![decode::n(word)];
        if word & 0xF != 0xD {
            fields.push(decode::m(word));
        }
        if decode::decode(word) == Op::Fmac {
            fields.push(0);
        }
        regs.fpscr & fpscr::DN == 0
            && fields.into_iter().any(|field| {
                if regs.fpscr & fpscr::PR != 0 {
                    let bits = regs.dr(field / 2);
                    bits & (0x7FF << 52) == 0 && bits << 12 != 0
                } else {
                    let bits = regs.fr[field];
                    bits & 0x7F80_0000 == 0 && bits << 9 != 0
                }
            })
    }

    /// Largest difference from the vector in each visible FPU register, for
    /// the instructions the chip approximates. Both sides may be off by the
    /// documented error.
    fn tolerance(&self) -> Option<[f64; 16]> {
        let regs = &self.initial;
        let word = self.word();
        let number = |bits: u32| f64::from(f32::from_bits(bits));
        let error = 2.0 * 2.0_f64.powi(-21);
        let mut limits = [0.0; 16];
        match decode::decode(word) {
            Op::Fsca => limits[decode::n(word)..][..2].fill(error),
            Op::Fsrra => {
                let at = decode::n(word);
                limits[at] = error * number(self.wanted.fr[at]).abs();
            }
            // An error in the largest product stays in the sum.
            Op::Fipr => {
                let (n, m) = (decode::fv_n(word) * 4, decode::fv_m(word) * 4);
                limits[n + 3] = (0..4)
                    .map(|i| (number(regs.fr[n + i]) * number(regs.fr[m + i])).abs())
                    .fold(0.0, f64::max)
                    * error;
            }
            Op::Ftrv => {
                let n = decode::fv_n(word) * 4;
                for row in 0..4 {
                    limits[n + row] = (0..4)
                        .map(|i| (number(regs.xf[row + 4 * i]) * number(regs.fr[n + i])).abs())
                        .fold(0.0, f64::max)
                        * error;
                }
            }
            _ => return None,
        }
        Some(limits)
    }

    /// Gives `got` the bits of the vector in every place where the two are
    /// allowed to differ.
    fn forgive(&self, got: &mut Registers) {
        let word = self.word();
        let entry = decode::lookup(word).expect("a defined instruction");
        // The vectors do not follow the cause and flag fields.
        if self.wanted.fpscr == self.initial.fpscr && entry.flags & flag::FPU != 0 {
            let fields = fpscr::CAUSE_MASK | fpscr::FLAG_MASK;
            got.fpscr = got.fpscr & !fields | self.wanted.fpscr & fields;
        }
        // In user mode the bank bit selects nothing, and the source clears it.
        if got.sr & sr::MD == 0 {
            got.sr = got.sr & !sr::RB | self.wanted.sr & sr::RB;
        }
        // Outside the range of the result the documents ask for its limits.
        // The source has the ones of its host.
        if entry.op == Op::Ftrc {
            let number = f32::from_bits(self.initial.fr[decode::n(word)]);
            let limit = if number >= 2_147_483_648.0 {
                Some(0x7FFF_FFFF)
            } else if number < -2_147_483_648.0 || number.is_nan() {
                Some(0x8000_0000)
            } else {
                None
            };
            if limit == Some(got.fpul) {
                got.fpul = self.wanted.fpul;
            }
        }
        // A NaN result there is the one of the host, not of the chip.
        let double = self.initial.fpscr & fpscr::PR != 0;
        for at in 0..16 {
            let (mine, theirs) = (got.fr[at], self.wanted.fr[at]);
            if mine == 0x7FBF_FFFF && !double && f32::from_bits(theirs).is_nan() {
                got.fr[at] = theirs;
            }
            let pair = at / 2;
            let wide = f64::from_bits(self.wanted.dr(pair));
            if double && got.dr(pair) == 0x7FF7_FFFF_FFFF_FFFF && wide.is_nan() {
                got.set_dr(pair, wide.to_bits());
            }
        }
        if let Some(limits) = self.tolerance() {
            for (at, limit) in limits.into_iter().enumerate() {
                let [mine, theirs] =
                    [got.fr[at], self.wanted.fr[at]].map(|bits| f64::from(f32::from_bits(bits)));
                if (mine - theirs).abs() <= limit {
                    got.fr[at] = self.wanted.fr[at];
                }
            }
        }
    }

    fn check(&self) -> Result<Checked, String> {
        if self.unfit() {
            return Ok(Checked::Unfit);
        }
        let mut cpu = Cpu::power_on();
        cpu.regs = self.initial;
        let mut memory = Memory {
            base: self.initial.pc,
            code: self.code,
            data: self.read.into_iter().flat_map(Access::bytes).collect(),
            ..Memory::default()
        };
        let mut count = 0;
        while count < LENGTH {
            match cpu.step(&mut memory) {
                Event::Executed => count += 1,
                Event::ExecutedPair => count += 2,
                Event::Exception(raised) | Event::Blocked(raised) => {
                    if self.fault() == Some(raised) {
                        return Ok(Checked::Fault);
                    }
                    if raised == Exception::FpuException && self.denormal_operand() {
                        return Ok(Checked::Fault);
                    }
                    return Err(format!("{raised:?}, not {:?}", self.fault()));
                }
                event => return Err(format!("{event:?}")),
            }
        }
        if let Some(fault) = self.fault() {
            return Err(format!("no {fault:?}"));
        }
        let mut got = cpu.regs;
        self.forgive(&mut got);
        if memory.fetches != self.fetches {
            return Err(format!(
                "fetched {:x?}, not {:x?}",
                memory.fetches, self.fetches
            ));
        }
        if let Some(at) = memory.stray {
            return Err(format!("read {at:08x}, not {:x?}", self.read));
        }
        if memory.read != memory.data.keys().copied().collect() {
            return Err(format!("read {:x?}, not {:x?}", memory.read, self.read));
        }
        if memory.written != self.write.into_iter().flat_map(Access::bytes).collect() {
            return Err(format!(
                "wrote {:x?}, not {:x?}",
                memory.written, self.write
            ));
        }
        if got != self.wanted {
            return Err(difference(&self.initial, &got, &self.wanted));
        }
        Ok(Checked::Equal)
    }
}

/// How a vector was settled.
enum Checked {
    Equal,
    /// The documents ask for an exception there, and the core raised it.
    Fault,
    /// See [`Vector::unfit`].
    Unfit,
}

/// The registers of two states that are not the same, with the first value.
fn difference(initial: &Registers, got: &Registers, wanted: &Registers) -> String {
    let words = |regs: &Registers| {
        let mut words = Vec::new();
        for (name, bank) in [("r", &regs.r), ("fr", &regs.fr), ("xf", &regs.xf)] {
            words.extend((0..16).map(|at| (format!("{name}{at}"), bank[at])));
        }
        words.extend((0..8).map(|at| (format!("bank{at}"), regs.r_bank[at])));
        let single = [
            ("pc", regs.pc),
            ("pr", regs.pr),
            ("sr", regs.sr),
            ("ssr", regs.ssr),
            ("spc", regs.spc),
            ("sgr", regs.sgr),
            ("gbr", regs.gbr),
            ("vbr", regs.vbr),
            ("dbr", regs.dbr),
            ("mach", regs.mach),
            ("macl", regs.macl),
            ("fpscr", regs.fpscr),
            ("fpul", regs.fpul),
        ];
        words.extend(single.map(|(name, value)| (name.to_owned(), value)));
        words
    };
    let rows: Vec<_> = words(initial)
        .into_iter()
        .zip(words(got).into_iter().zip(words(wanted)))
        .filter(|(_, (mine, theirs))| mine != theirs)
        .map(|((name, old), ((_, mine), (_, theirs)))| {
            format!("{name} {old:08x} got {mine:08x} want {theirs:08x}")
        })
        .collect();
    rows.join(", ")
}

/// Memory by byte, with the four words of code.
#[derive(Default)]
struct Memory {
    base: u32,
    code: [u16; 5],
    fetches: Vec<u32>,
    data: BTreeMap<u32, u8>,
    read: BTreeSet<u32>,
    /// A read the vector does not list.
    stray: Option<u32>,
    written: BTreeMap<u32, u8>,
}

impl Memory {
    fn load<const N: usize>(&mut self, address: u32) -> [u8; N] {
        let mut at = address;
        [(); N].map(|()| {
            self.read.insert(at);
            let byte = self.data.get(&at).copied();
            if byte.is_none() {
                self.stray = Some(at);
            }
            at = at.wrapping_add(1);
            byte.unwrap_or(0)
        })
    }
    fn store(&mut self, address: u32, bytes: &[u8]) {
        for (at, byte) in (0..).zip(bytes) {
            self.written.insert(address.wrapping_add(at), *byte);
        }
    }
}

impl Bus for Memory {
    fn fetch(&mut self, address: u32) -> Result<u16, Fault> {
        self.fetches.push(address);
        // Any address but the four words from PC up gives the fifth word.
        let at = address.wrapping_sub(self.base) as usize / 2;
        Ok(self.code[at.min(LENGTH)])
    }
    fn read8(&mut self, address: u32) -> Result<u8, Fault> {
        Ok(u8::from_le_bytes(self.load(address)))
    }
    fn read16(&mut self, address: u32) -> Result<u16, Fault> {
        Ok(u16::from_le_bytes(self.load(address)))
    }
    fn read32(&mut self, address: u32) -> Result<u32, Fault> {
        Ok(u32::from_le_bytes(self.load(address)))
    }
    fn write8(&mut self, address: u32, value: u8) -> Result<(), Fault> {
        self.store(address, &[value]);
        Ok(())
    }
    fn write16(&mut self, address: u32, value: u16) -> Result<(), Fault> {
        self.store(address, &value.to_le_bytes());
        Ok(())
    }
    fn write32(&mut self, address: u32, value: u32) -> Result<(), Fault> {
        self.store(address, &value.to_le_bytes());
        Ok(())
    }
    fn prefetch(&mut self, _: u32) -> Result<(), Fault> {
        Ok(())
    }
    fn cache_block(&mut self, _: CacheOp, _: u32) -> Result<(), Fault> {
        Ok(())
    }
    fn load_tlb(&mut self) {}
}

#[test]
#[ignore = "requires Python 3 and the pinned TOP_CORPUS_DIR SH-4 corpus"]
fn sst_sh4() {
    let root = PathBuf::from(env::var_os("TOP_CORPUS_DIR").expect("set TOP_CORPUS_DIR"))
        .join("singlestep/sh4");
    let pinned: Vec<_> = data_lines(MANIFEST)
        .map(|line| line.split_once("  ").expect("SHA-256 manifest row"))
        .collect();
    let paths: Vec<_> = pinned.iter().map(|(_, file)| root.join(file)).collect();
    let output = Command::new("python3")
        .args(["-c", HASH])
        .args(&paths)
        .output()
        .expect("launch Python 3");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let digests = String::from_utf8(output.stdout).expect("hexadecimal digests");
    assert!(digests.lines().eq(pinned.iter().map(|(digest, _)| *digest)));

    // Selectors are a manifest file or file#index of the vector.
    let exceptions: BTreeMap<_, _> = data_lines(EXCEPTIONS)
        .map(|line| line.split_once('\t').expect("TSV exception row"))
        .collect();
    let mut used = BTreeSet::new();
    let mut failures = Vec::new();
    let (mut equal, mut faults, mut unfit) = (0, 0, 0);
    for ((_, file), path) in pinned.iter().zip(&paths) {
        let data = fs::read(path).expect("a vector file");
        let mut reader = Reader(&data);
        let mut failed = 0;
        let before = equal;
        for index in 0..PER_FILE {
            let vector = Vector::read(&mut reader);
            let context = format!("{file}#{index}");
            let excepted = [*file, context.as_str()]
                .into_iter()
                .find_map(|selector| exceptions.get_key_value(selector));
            if let Some((selector, _)) = excepted {
                used.insert(*selector);
                continue;
            }
            match vector.check() {
                Ok(Checked::Equal) => equal += 1,
                Ok(Checked::Fault) => faults += 1,
                Ok(Checked::Unfit) => unfit += 1,
                Err(message) => {
                    failed += 1;
                    if failed <= 3 {
                        failures.push(format!(
                            "{context}: {:04x} sr {:08x} fpscr {:08x}: {message}",
                            vector.word(),
                            vector.initial.sr,
                            vector.initial.fpscr
                        ));
                    }
                }
            }
        }
        assert!(reader.0.is_empty(), "{file}: bytes left");
        if failed > 0 {
            failures.push(format!("{file}: {failed} of {PER_FILE} differ"));
        } else if equal == before && !exceptions.contains_key(file) {
            failures.push(format!("{file}: no vector ran to its end"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    assert!(exceptions.keys().all(|selector| used.contains(selector)));
    eprintln!("Compared {equal} SH-4 vectors; {faults} raise an exception, {unfit} do not fit");
}
