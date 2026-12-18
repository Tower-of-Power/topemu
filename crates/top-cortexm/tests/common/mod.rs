// SPDX-License-Identifier: MPL-2.0
//! Shared harness of the `top-cortexm` tests: a flat test bus, a program runner and the reader
//! of the hand-derived expectations that sit in the `.s` sources.
#![allow(dead_code, reason = "each test binary uses a part of the harness")]
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    clippy::missing_panics_doc,
    clippy::must_use_candidate,
    clippy::too_many_lines,
    reason = "test code"
)]

use top_cortexm::{Access, Bus, Cpu, HostContext, Profile, Stop};

/// Where the harness loads a program image.
pub const CODE: u32 = 0x1000;
/// Start and length of the read-write memory.
pub const RAM: u32 = 0x2000_0000;
pub const RAM_LEN: usize = 0x1_0000;
/// The window the programs write their results to (R7 points here at the start).
pub const RESULTS: u32 = RAM + 0x100;
/// Initial stack pointer.
pub const SP0: u32 = RAM + 0xF000;

/// One bus access, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ev {
    Fetch(u32),
    Read(u32, u32),
    Write(u32, u32, u32),
}

/// A flat bus: the image (read-only, fetch and read), RAM (read, write, fetch) and nothing else.
#[derive(Clone)]
pub struct Mem {
    pub code: Vec<u8>,
    pub ram: Vec<u8>,
    pub log: Vec<Ev>,
    /// Bus calls since the last reset of the counter (fetches and data accesses).
    pub calls: usize,
    /// Blocks the call with this index once.
    pub block_at: Option<usize>,
}

impl Mem {
    pub fn new(image: &[u8]) -> Self {
        let mut code = image.to_vec();
        if code.len() % 2 != 0 {
            code.push(0);
        }
        Self {
            code,
            ram: vec![0; RAM_LEN],
            log: Vec::new(),
            calls: 0,
            block_at: None,
        }
    }

    fn gate(&mut self) -> Result<(), Stop> {
        let n = self.calls;
        self.calls += 1;
        if self.block_at == Some(n) {
            self.block_at = None;
            return Err(Stop::Blocked);
        }
        Ok(())
    }

    fn locate(&self, a: u32, n: u32, access: Access) -> Result<(bool, usize), Stop> {
        assert_eq!(
            a % n,
            0,
            "the core passed the unaligned address {a:#x} (size {n})"
        );
        if a >= CODE && (a - CODE) as usize + n as usize <= self.code.len() {
            Ok((false, (a - CODE) as usize))
        } else if a >= RAM && (a - RAM) as usize + n as usize <= RAM_LEN {
            Ok((true, (a - RAM) as usize))
        } else {
            Err(Stop::Fault { address: a, access })
        }
    }

    fn raw(&self, ram: bool, off: usize, n: u32) -> u32 {
        let src = if ram { &self.ram } else { &self.code };
        let mut v = 0;
        for i in (0..n as usize).rev() {
            v = v << 8 | u32::from(src[off + i]);
        }
        v
    }

    fn read(&mut self, a: u32, n: u32) -> Result<u32, Stop> {
        self.gate()?;
        let (ram, off) = self.locate(a, n, Access::Read)?;
        let v = self.raw(ram, off, n);
        self.log.push(Ev::Read(a, n));
        Ok(v)
    }

    fn write(&mut self, a: u32, n: u32, value: u32) -> Result<(), Stop> {
        self.gate()?;
        let (ram, off) = self.locate(a, n, Access::Write)?;
        if !ram {
            return Err(Stop::Fault {
                address: a,
                access: Access::Write,
            });
        }
        for i in 0..n as usize {
            self.ram[off + i] = (value >> (8 * i)) as u8;
        }
        self.log.push(Ev::Write(a, n, value));
        Ok(())
    }

    pub fn word(&self, a: u32) -> u32 {
        let (ram, off) = self.locate(a, 4, Access::Read).expect("address in range");
        self.raw(ram, off, 4)
    }

    pub fn put_word(&mut self, a: u32, value: u32) {
        let off = (a - RAM) as usize;
        self.ram[off..off + 4].copy_from_slice(&value.to_le_bytes());
    }
}

impl Bus for Mem {
    fn fetch16(&mut self, _ctx: &mut HostContext<'_>, a: u32) -> Result<u16, Stop> {
        self.gate()?;
        let (ram, off) = self.locate(a, 2, Access::Fetch)?;
        self.log.push(Ev::Fetch(a));
        Ok(self.raw(ram, off, 2) as u16)
    }
    fn read8(&mut self, a: u32) -> Result<u8, Stop> {
        self.read(a, 1).map(|v| v as u8)
    }
    fn read16(&mut self, a: u32) -> Result<u16, Stop> {
        self.read(a, 2).map(|v| v as u16)
    }
    fn read32(&mut self, a: u32) -> Result<u32, Stop> {
        self.read(a, 4)
    }
    fn write8(&mut self, a: u32, v: u8) -> Result<(), Stop> {
        self.write(a, 1, u32::from(v))
    }
    fn write16(&mut self, a: u32, v: u16) -> Result<(), Stop> {
        self.write(a, 2, u32::from(v))
    }
    fn write32(&mut self, a: u32, v: u32) -> Result<(), Stop> {
        self.write(a, 4, v)
    }
}

/// A core at the start of `image` with SP and the result pointer set.
pub fn boot(image: &[u8], profile: Profile) -> (Cpu, Mem) {
    let mut cpu = Cpu::new(profile);
    cpu.set_register(15, CODE);
    cpu.set_register(13, SP0);
    cpu.set_register(7, RESULTS);
    (cpu, Mem::new(image))
}

/// Steps until a stop that is not `Blocked` and returns it.
pub fn run_to_stop(cpu: &mut Cpu, mem: &mut Mem) -> Stop {
    for _ in 0..5_000_000 {
        match cpu.step(mem) {
            Ok(_) | Err(Stop::Blocked) => {}
            Err(stop) => return stop,
        }
    }
    panic!("no stop within the step budget");
}

/// The hand-derived expectations of a program source, in line order: every line that starts with
/// `out`, `flags`, `chk` or `ichk` must end in `@ =<hex>`. Returns (source line, value).
pub fn expectations(src: &str) -> Vec<(usize, u32)> {
    let mut want = Vec::new();
    for (i, raw) in src.lines().enumerate() {
        let line = raw.trim();
        let is_output = ["out ", "flags", "chk ", "ichk "]
            .iter()
            .any(|p| line.starts_with(p));
        if !is_output {
            continue;
        }
        let Some((_, tail)) = line.split_once("@ =") else {
            panic!("line {}: no expectation: {line}", i + 1);
        };
        let token = tail.split_whitespace().next().unwrap();
        let token = token.trim_start_matches("0x");
        want.push((i + 1, u32::from_str_radix(token, 16).unwrap()));
    }
    want
}

/// Runs a self-describing program and compares every output word with its expectation.
pub fn check_program(image: &[u8], src: &str, profile: Profile) {
    let (mut cpu, mut mem) = boot(image, profile);
    let stop = run_to_stop(&mut cpu, &mut mem);
    let pc = cpu.registers()[15] - CODE;
    assert_eq!(
        stop,
        Stop::Bkpt(0),
        "the program stopped at offset {pc:#x} ({profile:?})"
    );
    let want = expectations(src);
    let mut bad = Vec::new();
    for (i, (line, value)) in want.iter().enumerate() {
        let got = mem.word(RESULTS + 4 * i as u32);
        if got != *value {
            bad.push(format!(
                "word {i} (source line {line}): got {got:#010x}, expected {value:#010x}"
            ));
        }
    }
    assert!(
        bad.is_empty(),
        "{} ({profile:?}):\n{}",
        bad.len(),
        bad.join("\n")
    );
    assert_eq!(
        cpu.registers()[7],
        RESULTS + 4 * want.len() as u32,
        "the program wrote a different number of words than the source lists"
    );
}
