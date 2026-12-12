#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
"""Link our headless client with the pinned, unmodified CMake/Ninja build."""
import argparse
import shlex
import subprocess
from pathlib import Path

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("build", type=Path, help="configured and built ares Ninja tree")
parser.add_argument("output", type=Path, help="executable path in the session scratchpad")
parser.add_argument("--count", action="store_true", help="GNU ld SH interpreter attempt census")
args = parser.parse_args()
build, output = args.build.resolve(), args.output.resolve()
commands = subprocess.check_output(
    ["ninja", "-t", "commands", "desktop-ui"], cwd=build, text=True
).splitlines()
# Use MIA's real include paths, mode defines and ABI. Never inspect a core implementation.
compile_line = next(c for c in commands if " -c " in c and c.endswith("/mia/mia.cpp"))
compile_args = shlex.split(compile_line)
obj = output.with_suffix(".o")
source = Path(__file__).with_name("reference.cpp").resolve()
subprocess.run(compile_args[:compile_args.index("-MD")] + (["-DSH_CENSUS"] if args.count else []) + ["-O2", "-c", source, "-o", obj],
               check=True, cwd=build)
link_args = shlex.split(commands[-1])
libraries = link_args[link_args.index("desktop-ui/ares") + 1:]
libraries = libraries[:libraries.index("&&")]
platform_objects = [a for a in link_args if a.startswith("nall/") and a.endswith(".o")
                    and not a.endswith("/main.cpp.o")]
subprocess.run([compile_args[0], obj, *(["-Wl,--wrap=_ZN4ares3SH211instructionEv"] if args.count else []), *platform_objects, "-o", output,
                *(a for a in libraries if a not in ("ruby/libruby.a", "hiro/libhiro.a"))],
               cwd=build, check=True)
