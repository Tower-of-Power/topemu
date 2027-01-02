// SPDX-License-Identifier: MPL-2.0
//! Host code for the SH-2s of a 32X in Fastest (ADR-0095).
//!
//! Every launch of a Fastest 32X asks [`engines`] for one engine per SH-2. The
//! code of a CPU then runs as host code inside its stretches. Accurate has no
//! stretch and gets no engine.
use top_core::Sh2Engines;
use top_jit::sh2::{Sh2Config, Sh2Regions};

/// One engine for the Master and one for the Slave. Without a code generator
/// for this processor, or without executable memory from the system, the SH-2s
/// keep their interpreter and every result is the same.
#[must_use]
pub fn engines() -> Sh2Engines {
    std::array::from_fn(|_| match Sh2Regions::new(Sh2Config::default()) {
        Ok(engine) => Some(Box::new(engine) as _),
        Err(error) => {
            eprintln!("topemu: No host code for the SH-2s, which run slower: {error}");
            None
        }
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_host_with_a_code_generator_has_an_engine_for_each_sh2() {
        let expected = top_jit::backend::NativeCompiler::host().is_some();
        assert_eq!(
            super::engines().map(|engine| engine.is_some()),
            [expected; 2]
        );
    }
}
