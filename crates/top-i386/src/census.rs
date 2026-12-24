// SPDX-License-Identifier: MPL-2.0
//! What a program uses of the processor. A counted port records activity
//! outside the CPU and its saved state. Use one census throughout a run.
//!
//! The report starts with `media<TAB>hash`. If execution stopped at a missing
//! feature, the second line is
//! `stop<TAB>feature<TAB>selector:offset<TAB>linear<TAB>mode<TAB>level`.
//! These numbers are hexadecimal. Counter lines are
//! `group.name<TAB>count`, in fixed order, with decimal counts and zeroes
//! omitted. Segment bases use hexadecimal 64 KiB block numbers.
//!
//! | Group | Counts |
//! |---|---|
//! | `mode.<mode>.<level>` | completed steps; one element of a repeated string instruction is a step |
//! | `cr0.<bit>` | changes of the bit, in either direction |
//! | `system.<name>` | completed loads of `CR3` and of the table registers |
//! | `prefix.lock` | completed instructions with `LOCK` |
//! | `escape.<opcode>` | attempts, those that `EM` or `TS` trapped included (see `exception.07`) |
//! | `register.<opcode>` | attempts to move a debug or test register, by second opcode byte |
//! | `segment.<kind>` | descriptors loaded into a segment register, `LDTR` or `TR`; `VERR` and the like load none |
//! | `segment.limit_above_1mib`, `segment.big` | those loads with such a limit, or with the D/B bit |
//! | `segment_base.<block>` | those loads by 64 KiB block of the base; `above` is 16 MiB and up |
//! | `far.<kind>.same`, `far.<kind>.changed` | far transfers in protected mode that kept or changed the privilege level; virtual 8086 mode is level 3; a `task_` kind is a task switch past its commit point, and its segment loads count in `segment` |
//! | `page.<name>` | page walks by the privilege of the page or `absent`, bits set in the tables, and faults |
//! | `exception.<vector>` | exceptions raised, not software interrupts or external ones |
//! | `delivery_fault.<vector>` | faults while an event was delivered: the actual one, even when it became a double fault |
//! | `handler.<vector>` | handlers entered, for any cause |
//! | `undefined_read.<flag>` | instructions that depend on a flag which an earlier one left undefined |
//! | `undefined_pushf.<flag>` | the same for `PUSHF`, which only copies the flags |
//! | `missing.<feature>` | attempts at a feature that this crate does not execute |
//!
//! # Limits
//!
//! - `IRET` and `POPF` mark every flag as defined. A flag that was undefined
//!   when it was saved is not followed through memory, so a read after the
//!   return is not counted.
//! - After [`Event::Missing`](crate::Event::Missing) the same step can be tried
//!   again, and each try counts in `missing`, `register` and `exception`. The
//!   first stop stays the same.
//! - `system.cr3` has no loads by a task switch, and `cr0.ts` no changes by one
//!   that an interrupt or an exception caused.
//! - A task switch marks every flag as defined, and a flag that was undefined
//!   when it was saved is not followed.

use core::fmt;

/// A feature that this crate does not execute yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Feature {
    /// `MOV` with a debug register.
    DebugRegisters,
    /// `MOV` with a test register.
    TestRegisters,
    /// An instruction that no part of the executor takes. The decoder refuses
    /// every such encoding, so this is a defect of the crate.
    Instruction,
}

impl Feature {
    /// Name in a report.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::DebugRegisters => "debug registers",
            Self::TestRegisters => "test registers",
            Self::Instruction => "unknown instruction",
        }
    }
}

impl fmt::Display for Feature {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

#[cfg(feature = "census")]
mod flags;
#[cfg(test)]
mod parity;
#[cfg(all(test, feature = "census"))]
mod tests;

#[cfg(feature = "census")]
pub use counted::Census;
#[cfg(feature = "census")]
pub(crate) use counted::{Far, Note};

#[cfg(feature = "census")]
mod counted {
    use super::{Feature, flags, fmt};
    use crate::decode::Instruction;
    use crate::descriptor::{Descriptor, Kind};
    use crate::paging::{ACCESSED, DIRTY};
    use crate::regs::{
        AF, CF, CR0_EM, CR0_ET, CR0_MP, CR0_PE, CR0_PG, CR0_TS, Mode, OF, PF, Registers, SF, Seg,
        ZF,
    };
    use crate::table::Map;

    const MODES: [&str; 4] = ["real", "protected16", "protected32", "virtual8086"];
    const CR0: [(u32, &str); 6] = [
        (CR0_PE, "pe"),
        (CR0_MP, "mp"),
        (CR0_EM, "em"),
        (CR0_TS, "ts"),
        (CR0_ET, "et"),
        (CR0_PG, "pg"),
    ];
    const FLAGS: [(u32, &str); 6] = [
        (CF, "cf"),
        (PF, "pf"),
        (AF, "af"),
        (ZF, "zf"),
        (SF, "sf"),
        (OF, "of"),
    ];
    const SYSTEM: [&str; 5] = ["cr3", "lgdt", "lidt", "lldt", "ltr"];
    const REGISTERS: [&str; 4] = ["21", "23", "24", "26"];
    const SEGMENTS: [&str; 6] = [
        "code",
        "conforming_code",
        "data",
        "expand_down",
        "ldt",
        "tss",
    ];
    const FAR: [&str; 11] = [
        "jump",
        "call",
        "call_gate",
        "interrupt_gate",
        "trap_gate",
        "ret",
        "iret",
        "task_jump",
        "task_call",
        "task_interrupt",
        "task_return",
    ];
    const PAGING: [&str; 6] = ["supervisor", "user", "absent", "accessed", "dirty", "fault"];
    const FEATURES: [Feature; 3] = [
        Feature::DebugRegisters,
        Feature::TestRegisters,
        Feature::Instruction,
    ];

    #[derive(Debug)]
    struct Stop {
        feature: Feature,
        selector: u16,
        offset: u32,
        linear: u32,
        mode: usize,
        level: u8,
    }

    pub(crate) enum Far {
        Jump,
        Call,
        CallGate,
        InterruptGate,
        TrapGate,
        Ret,
        Iret,
        TaskJump,
        TaskCall,
        TaskInterrupt,
        TaskReturn,
    }

    pub(crate) enum Note<'a> {
        Attempt(&'a Instruction),
        Instruction(&'a Registers, &'a Registers, &'a Instruction),
        Segment(Descriptor),
        Far(Far, bool),
        Walk(Option<bool>),
        PageWrite(u32),
        PageFault,
        Exception(u8),
        DeliveryFault(u8),
        Handler(u8),
        Missing(Feature, &'a Registers),
    }

    /// Counters for a program run, kept by the caller.
    #[derive(Debug)]
    pub struct Census {
        mode: [[u64; 4]; MODES.len()],
        cr0: [u64; CR0.len()],
        system: [u64; SYSTEM.len()],
        lock: u64,
        escape: [u64; 8],
        registers: [u64; REGISTERS.len()],
        segments: [u64; SEGMENTS.len()],
        segment_limit: u64,
        segment_big: u64,
        segment_base: [u64; 257],
        far: [[u64; 2]; FAR.len()],
        paging: [u64; PAGING.len()],
        exceptions: [u64; 32],
        delivery_faults: [u64; 32],
        handlers: [u64; 256],
        undefined: u32,
        /// The same flags of the task that the last switch left, until the next
        /// instruction is counted.
        outgoing: Option<u32>,
        flag_reads: [u64; FLAGS.len()],
        flag_saves: [u64; FLAGS.len()],
        missing: [u64; FEATURES.len()],
        stop: Option<Stop>,
    }

    impl Default for Census {
        fn default() -> Self {
            Self::new()
        }
    }

    fn count(counter: &mut u64) {
        *counter = counter.saturating_add(1);
    }

    fn mode(r: &Registers) -> usize {
        match r.mode() {
            Mode::Real => 0,
            Mode::Protected => 1 + usize::from(r.seg[Seg::Cs as usize].big),
            Mode::Virtual8086 => 3,
        }
    }

    fn count_bits<const N: usize>(counters: &mut [u64; N], fields: &[(u32, &str); N], bits: u32) {
        for (counter, (bit, _)) in counters.iter_mut().zip(fields) {
            if bits & bit != 0 {
                count(counter);
            }
        }
    }

    impl Census {
        /// Start with empty counters and all flags defined.
        #[must_use]
        pub const fn new() -> Self {
            Self {
                mode: [[0; 4]; MODES.len()],
                cr0: [0; CR0.len()],
                system: [0; SYSTEM.len()],
                lock: 0,
                escape: [0; 8],
                registers: [0; REGISTERS.len()],
                segments: [0; SEGMENTS.len()],
                segment_limit: 0,
                segment_big: 0,
                segment_base: [0; 257],
                far: [[0; 2]; FAR.len()],
                paging: [0; PAGING.len()],
                exceptions: [0; 32],
                delivery_faults: [0; 32],
                handlers: [0; 256],
                undefined: 0,
                outgoing: None,
                flag_reads: [0; FLAGS.len()],
                flag_saves: [0; FLAGS.len()],
                missing: [0; FEATURES.len()],
                stop: None,
            }
        }

        /// Format the counts using the supplied media hash.
        #[must_use]
        pub fn report<'a>(&'a self, media: &'a str) -> impl fmt::Display + 'a {
            Report {
                census: self,
                media,
            }
        }

        pub(crate) fn record(&mut self, note: Note<'_>) {
            match note {
                Note::Attempt(i) if i.map == Map::Two => {
                    let index = match i.opcode {
                        0x21 => 0,
                        0x23 => 1,
                        0x24 => 2,
                        0x26 => 3,
                        _ => return,
                    };
                    count(&mut self.registers[index]);
                }
                Note::Attempt(i) => {
                    if i.map == Map::One && matches!(i.opcode, 0xd8..=0xdf) {
                        count(&mut self.escape[usize::from(i.opcode - 0xd8)]);
                    }
                }
                Note::Instruction(before, after, i) => self.instruction(before, after, i),
                Note::Segment(descriptor) => self.segment(descriptor),
                Note::Far(kind, changed) => {
                    let kind = kind as usize;
                    if kind >= Far::TaskJump as usize {
                        // The new task has its own flags.
                        self.outgoing = Some(self.undefined);
                        self.undefined = 0;
                    }
                    count(&mut self.far[kind][usize::from(changed)]);
                }
                Note::Walk(user) => count(&mut self.paging[user.map_or(2, usize::from)]),
                Note::PageWrite(bits) => {
                    if bits & ACCESSED != 0 {
                        count(&mut self.paging[3]);
                    }
                    if bits & DIRTY != 0 {
                        count(&mut self.paging[4]);
                    }
                }
                Note::PageFault => count(&mut self.paging[5]),
                Note::Exception(vector) => count(&mut self.exceptions[usize::from(vector)]),
                Note::DeliveryFault(vector) => {
                    count(&mut self.delivery_faults[usize::from(vector)]);
                }
                Note::Handler(vector) => count(&mut self.handlers[usize::from(vector)]),
                Note::Missing(feature, r) => self.missing(feature, r),
            }
        }

        fn instruction(&mut self, before: &Registers, after: &Registers, i: &Instruction) {
            count(&mut self.mode[mode(before)][usize::from(before.cpl() & 3)]);
            count_bits(&mut self.cr0, &CR0, before.cr0 ^ after.cr0);
            let field = i.modrm.map_or(0, |m| m.field);
            match (i.map, i.opcode, field) {
                (Map::Two, 0x22, 3) => count(&mut self.system[0]),
                (Map::Two, 0x01, 2 | 3) => count(&mut self.system[usize::from(field - 1)]),
                (Map::Two, 0x00, 2 | 3) => count(&mut self.system[usize::from(field + 1)]),
                _ => {}
            }
            if i.prefixes.lock {
                count(&mut self.lock);
            }

            let effects = flags::effects(i, before, field);
            // An instruction that switched tasks read the flags of the old one.
            let outgoing = self.outgoing.take();
            let outgoing = outgoing.filter(|_| before.tr.selector != after.tr.selector);
            let undefined = outgoing.unwrap_or(self.undefined);
            let reads = if i.map == Map::One && i.opcode == 0x9c {
                &mut self.flag_saves
            } else {
                &mut self.flag_reads
            };
            count_bits(reads, &FLAGS, effects.read & undefined);
            if outgoing.is_none() {
                self.undefined = (undefined & !effects.defined) | effects.undefined;
            }
        }

        fn segment(&mut self, descriptor: Descriptor) {
            let kind = match descriptor.kind() {
                Kind::Code {
                    conforming: false, ..
                } => 0,
                Kind::Code {
                    conforming: true, ..
                } => 1,
                Kind::Data {
                    expand_down: false, ..
                } => 2,
                Kind::Data {
                    expand_down: true, ..
                } => 3,
                Kind::Ldt => 4,
                Kind::Tss { .. } => 5,
                _ => return,
            };
            count(&mut self.segments[kind]);
            if descriptor.limit() > 0x10_0000 {
                count(&mut self.segment_limit);
            }
            if descriptor.big() {
                count(&mut self.segment_big);
            }
            count(&mut self.segment_base[((descriptor.base() >> 16) as usize).min(256)]);
        }

        fn missing(&mut self, feature: Feature, r: &Registers) {
            let index = feature as usize;
            count(&mut self.missing[index]);
            if self.stop.is_none() {
                let cs = r.seg[Seg::Cs as usize];
                self.stop = Some(Stop {
                    feature,
                    selector: cs.selector,
                    offset: r.eip,
                    linear: cs.base.wrapping_add(r.eip),
                    mode: mode(r),
                    level: r.cpl(),
                });
            }
        }
    }

    struct Report<'a> {
        census: &'a Census,
        media: &'a str,
    }

    fn row(
        f: &mut fmt::Formatter<'_>,
        group: &str,
        name: impl fmt::Display,
        value: u64,
    ) -> fmt::Result {
        if value != 0 {
            writeln!(f, "{group}.{name}\t{value}")?;
        }
        Ok(())
    }

    fn rows<N: fmt::Display>(
        f: &mut fmt::Formatter<'_>,
        group: &str,
        names: impl IntoIterator<Item = N>,
        counts: &[u64],
    ) -> fmt::Result {
        for (name, &value) in names.into_iter().zip(counts) {
            row(f, group, name, value)?;
        }
        Ok(())
    }

    impl fmt::Display for Report<'_> {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            let c = self.census;
            writeln!(f, "media\t{}", self.media)?;
            if let Some(stop) = &c.stop {
                let Stop {
                    feature,
                    selector,
                    offset,
                    linear,
                    mode,
                    level,
                } = *stop;
                writeln!(
                    f,
                    "stop\t{feature}\t{selector:04x}:{offset:08x}\t{linear:08x}\t{}\t{level:x}",
                    MODES[mode]
                )?;
            }
            for (name, levels) in MODES.into_iter().zip(&c.mode) {
                for (level, &value) in levels.iter().enumerate() {
                    row(f, "mode", format_args!("{name}.{level}"), value)?;
                }
            }
            rows(f, "cr0", CR0.map(|(_, name)| name), &c.cr0)?;
            rows(f, "system", SYSTEM, &c.system)?;
            row(f, "prefix", "lock", c.lock)?;
            for (i, &value) in (0xd8..=0xdf).zip(&c.escape) {
                row(f, "escape", format_args!("{i:02x}"), value)?;
            }
            rows(f, "register", REGISTERS, &c.registers)?;
            rows(f, "segment", SEGMENTS, &c.segments)?;
            row(f, "segment", "limit_above_1mib", c.segment_limit)?;
            row(f, "segment", "big", c.segment_big)?;
            for (block, &value) in c.segment_base[..256].iter().enumerate() {
                row(f, "segment_base", format_args!("{block:02x}"), value)?;
            }
            row(f, "segment_base", "above", c.segment_base[256])?;
            for (name, &[same, changed]) in FAR.into_iter().zip(&c.far) {
                row(f, "far", format_args!("{name}.same"), same)?;
                row(f, "far", format_args!("{name}.changed"), changed)?;
            }
            rows(f, "page", PAGING, &c.paging)?;
            for (group, vectors) in [
                ("exception", c.exceptions.as_slice()),
                ("delivery_fault", c.delivery_faults.as_slice()),
                ("handler", c.handlers.as_slice()),
            ] {
                for (vector, &value) in vectors.iter().enumerate() {
                    row(f, group, format_args!("{vector:02x}"), value)?;
                }
            }
            rows(
                f,
                "undefined_read",
                FLAGS.map(|(_, name)| name),
                &c.flag_reads,
            )?;
            rows(
                f,
                "undefined_pushf",
                FLAGS.map(|(_, name)| name),
                &c.flag_saves,
            )?;
            rows(f, "missing", FEATURES, &c.missing)
        }
    }
}
