<!-- SPDX-License-Identifier: MPL-2.0 -->
# PC-FX community SDK

[gameblabla/pcfx_toolchain](https://github.com/gameblabla/pcfx_toolchain)
packages development tools, libraries and CD layout examples. The pinned SDK
builds PC-FX programs with Clang and LLD. Its GNU submodule supplies the
newlib/libgcc sysroot. The [mailbox fixture](../../testroms/pcfx/README.md)
uses [binutils directly](V810-GCC.md) and needs neither the SDK libraries
nor the CD packager.

## Pins

| Item | Value |
| --- | --- |
| SDK revision | [`0ba9e9814ece14c29206aa9bcad1c74f9432ed19`](https://github.com/gameblabla/pcfx_toolchain/tree/0ba9e9814ece14c29206aa9bcad1c74f9432ed19) |
| SDK source archive | [Pinned SDK tarball](https://codeload.github.com/gameblabla/pcfx_toolchain/tar.gz/0ba9e9814ece14c29206aa9bcad1c74f9432ed19), SHA-256 `dbed1b061b4d2b336ee7384a2bcc63bc0743fccfe1450efa6964c48fbf8d5451` |
| GNU sysroot revision | [`7d37f0ed46d862c81e309136b441994f18a0af25`](https://github.com/jbrandwood/v810-gcc/tree/7d37f0ed46d862c81e309136b441994f18a0af25), with [eight upstream archives](V810-GCC.md#build-on-linux) |
| LLVM revision | [`b1171198a04bf52d43bf3f49f938b9e0160c3d43`](https://github.com/gameblabla/v810-llvm-pcfx/tree/b1171198a04bf52d43bf3f49f938b9e0160c3d43), from the SDK's `scripts/lib.sh` |
| LLVM source archive | [Pinned LLVM tarball](https://codeload.github.com/gameblabla/v810-llvm-pcfx/tar.gz/b1171198a04bf52d43bf3f49f938b9e0160c3d43), SHA-256 `f820318d53a5a0bff46ce2ad4f9e63b4b7b707a66975156b00037c0e26c77aa5` |
| Licences | SDK scripts and examples are MIT unless a file states otherwise ([`LICENSES.md`](https://github.com/gameblabla/pcfx_toolchain/blob/0ba9e9814ece14c29206aa9bcad1c74f9432ed19/LICENSES.md)). Vendored projects retain their own licences. LLVM is Apache-2.0 with LLVM exceptions ([licence](https://github.com/gameblabla/v810-llvm-pcfx/blob/b1171198a04bf52d43bf3f49f938b9e0160c3d43/llvm/LICENSE.TXT)). |
| ELF format | ELF32 little-endian for `v810-unknown-pcfx`, `EM_V810 = 0x9081` (36993) |
| Debug lines | Clang defaults to DWARF 5 when debug info is enabled for this bare-metal target. Pass `-gdwarf-2` to choose DWARF 2 explicitly. |

The ELF ID comes from the pinned LLVM
[`ELF.def`](https://github.com/gameblabla/v810-llvm-pcfx/blob/b1171198a04bf52d43bf3f49f938b9e0160c3d43/llvm/include/llvm/BinaryFormat/ELF.def)
and byte order from the V810
[assembler backend](https://github.com/gameblabla/v810-llvm-pcfx/blob/b1171198a04bf52d43bf3f49f938b9e0160c3d43/llvm/lib/Target/V810/MCTargetDesc/V810AsmBackend.cpp).
[Clang's toolchain default](https://github.com/gameblabla/v810-llvm-pcfx/blob/b1171198a04bf52d43bf3f49f938b9e0160c3d43/clang/include/clang/Driver/ToolChain.h)
and its [debug option handling](https://github.com/gameblabla/v810-llvm-pcfx/blob/b1171198a04bf52d43bf3f49f938b9e0160c3d43/clang/lib/Driver/ToolChains/CommonArgs.cpp)
determine the line-table version. These values come from source inspection.

## Build the SDK toolchain on Linux

The SDK build needs the GNU prerequisites plus CMake, Ninja and Python 3.
Use a scratch checkout and build the full GNU toolchain from its verified
archives first. Pass that prefix to the SDK's toolchain script.

```sh
git clone https://github.com/gameblabla/pcfx_toolchain.git pcfx-sdk
cd pcfx-sdk
git checkout --detach 0ba9e9814ece14c29206aa9bcad1c74f9432ed19
V810_LLVM_REPO=https://github.com/gameblabla/v810-llvm-pcfx.git \
V810_LLVM_REF=b1171198a04bf52d43bf3f49f938b9e0160c3d43 \
    ./scripts/build-toolchain.sh --build --sysroot-from /path/to/gnu-install
```

The script fetches LLVM by commit, builds Clang and LLD, copies the
GNU sysroot and converts the sysroot's V810 relocations for LLD. The SDK
stages these in `toolchain/v810-llvm` and `toolchain/v810-sysroot`.
Use the LLD-converted sysroot with the LLVM tools. The final pass chooses
any persistent install location. TopEmu's GNU fixture build uses a
single assembler and linker pair and requires no relocation conversion.
