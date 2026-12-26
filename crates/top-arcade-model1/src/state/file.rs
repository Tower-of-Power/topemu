// SPDX-License-Identifier: MPL-2.0
//! File and hash paths from docs/research/model1/plan.md:164-194.
//! Each socket has a path even where the immutable program is shared.
//! The optional comm flag and reset latch accompany the link RAM.

use super::{Board, Eeprom93c46, M68000, Mb86233, MultiPcm, Opn2, Scalars, V60, Z80};
use top_state::{
    Stateful,
    file::{Error, Schema, Visitor},
    scalar_hash,
};

// Keep the hash tree and portable state in the same path order. Only the
// portable CPU representation translates continuation table indices.
macro_rules! instances {
    ($s:ident, $each:ident) => {
        $each!([1, 0, 0, 0], Board::CHUNK, Board::VERSION, $s.regs);
        $each!([1, 1, 0, 0], *b"AM1T", 1, $s.ports);
        $each!([1, 2, 0, 0], *b"AM1V", 1, $s.video);
        $each!([1, 3, 0, 0], *b"AM1A", 1, $s.mixer);
        $each!([1, 4, 0, 0], *b"AM1I", 1, $s.pins);
        if $s.has_link() {
            $each!([1, 5, 0, 0], *b"AM1L", 1, $s.comm);
        }
        $each!([2, 0, 0, 0], V60::CHUNK, V60::VERSION, $s.main);
        for i in 0_u8..5 {
            $each!(
                [3 + i, 0, 0, 0],
                Mb86233::CHUNK,
                Mb86233::VERSION,
                $s.dsp[usize::from(i)]
            );
        }
        $each!(
            [8, 0, 0, 0],
            M68000::CHUNK,
            M68000::VERSION,
            $s.sound_cpu,
            cpu
        );
        for i in 0_u8..2 {
            $each!(
                [9 + i, 0, 0, 0],
                MultiPcm::CHUNK,
                MultiPcm::VERSION,
                $s.pcm[usize::from(i)]
            );
        }
        $each!([11, 0, 0, 0], Opn2::CHUNK, Opn2::VERSION, $s.fm);
        for i in 0_u8..2 {
            $each!([12 + i, 0, 0, 0], *b"I825", 1, $s.uart[usize::from(i)]);
        }
        $each!([14, 0, 0, 0], Z80::CHUNK, Z80::VERSION, $s.io_cpu, cpu);
        $each!(
            [15, 0, 0, 0],
            Eeprom93c46::CHUNK,
            Eeprom93c46::VERSION,
            $s.eeprom
        );
    };
}

impl Scalars {
    /// Visit the board and each fitted device in a portable state file.
    ///
    /// # Errors
    /// Propagates layout, payload and CPU continuation errors.
    pub fn visit_file<V: Visitor>(&mut self, visitor: &mut V) -> Result<(), Error> {
        macro_rules! visit {
            ($path:expr, $tag:expr, $version:expr, $field:expr, cpu) => {
                $field.visit_file($path, visitor)?
            };
            ($path:expr, $tag:expr, $version:expr, $field:expr) => {
                visitor.instance(
                    $path,
                    &Schema {
                        tag: $tag,
                        version: $version,
                        previous: None,
                    },
                    &mut $field,
                )?
            };
        }
        instances!(self, visit);
        Ok(())
    }

    pub fn hashes(&self, mut emit: impl FnMut([u8; 4], [u8; 4], u64)) {
        macro_rules! hash {
            ($path:expr, $tag:expr, $version:expr, $field:expr $(, cpu)?) => {
                emit($path, $tag, scalar_hash($path, $tag, &$field))
            };
        }
        instances!(self, hash);
    }
}

#[test]
fn model1_layouts_are_locked() {
    use super::{I8251, Mixer, Pins, Ports, RegistersState};
    use top_state::file::{assert_locked_layout, layout};

    assert_locked_layout(Board::CHUNK, Board::VERSION, layout::<RegistersState>());
    assert_locked_layout(*b"AM1T", 1, layout::<Ports>());
    assert_locked_layout(*b"AM1V", 1, layout::<[u16; 2]>());
    assert_locked_layout(*b"AM1A", 1, layout::<Mixer>());
    assert_locked_layout(*b"AM1I", 1, layout::<Pins>());
    assert_locked_layout(*b"AM1L", 1, layout::<[u8; 2]>());
    assert_locked_layout(*b"I825", 1, layout::<I8251>());
}
