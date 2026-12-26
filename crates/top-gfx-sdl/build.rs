// SPDX-License-Identifier: MPL-2.0
//! Compile one source for SDL GPU's Vulkan and Metal backends. Both translations
//! run on the build host so Linux CI also exercises Metal source generation.
use glslang::{CompilerOptions, ShaderInput, ShaderSource, ShaderStage};
use spirv_cross2::{Compiler, Module, spirv::ExecutionModel, targets::Msl};
use std::{env, fs, path::PathBuf};

fn main() {
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let compiler = glslang::Compiler::acquire().expect("initialize glslang");
    for (name, stage, model) in [
        ("vert", ShaderStage::Vertex, ExecutionModel::Vertex),
        ("frag", ShaderStage::Fragment, ExecutionModel::Fragment),
    ] {
        let path = format!("src/device/hdr.{name}");
        println!("cargo:rerun-if-changed={path}");
        let source = ShaderSource::from(fs::read_to_string(path).unwrap());
        let input = ShaderInput::new::<(&str, Option<&str>)>(
            &source,
            stage,
            &CompilerOptions::default(),
            None,
            None,
        )
        .unwrap();
        let words = compiler.create_shader(input).unwrap().compile().unwrap();
        let bytes: Vec<_> = words.iter().flat_map(|word| word.to_le_bytes()).collect();
        fs::write(out.join(format!("{name}.spv")), bytes).unwrap();

        let mut metal = Compiler::<Msl>::new(Module::from_words(&words)).unwrap();
        metal.rename_entry_point("main", "hdr_main", model).unwrap();
        let shader = metal
            .compile(&spirv_cross2::compile::msl::CompilerOptions::default())
            .unwrap();
        fs::write(out.join(format!("{name}.metal")), shader.to_string()).unwrap();
    }
}
