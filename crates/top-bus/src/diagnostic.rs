// SPDX-License-Identifier: MPL-2.0
//! Static, host-owned query observation. The empty specialization does no work.
//! Answers contain only already-computed scheduling values, never host clocks.
pub trait Queries: Copy {
    fn answer(self, name: &'static str, answer: [u64; 4]);
    #[must_use]
    fn optional(self, name: &'static str, value: Option<u64>) -> Option<u64> {
        self.answer(
            name,
            [value.unwrap_or(u64::MAX), u64::from(value.is_some()), 0, 0],
        );
        value
    }
    #[must_use]
    fn scalar(self, name: &'static str, value: u64) -> u64 {
        self.answer(name, [value, 0, 0, 0]);
        value
    }
}
impl Queries for () {
    fn answer(self, _: &'static str, _: [u64; 4]) {}
}
