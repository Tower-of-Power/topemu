# TopEmu agent skills

Instructions that let a coding agent run, debug and map a game or a ROM hack
with TopEmu, without reading TopEmu's source.

| Skill | Use it to |
| --- | --- |
| [topemu-run](topemu-run/SKILL.md) | Run a game without a window, step frames, press buttons, read registers and memory, take pictures, write a repeatable test script |
| [topemu-compare](topemu-compare/SKILL.md) | Hold two games open side by side across consoles, step in sync, diff frames/filmstrips and compare audio/WAVs |
| [topemu-debug](topemu-debug/SKILL.md) | Find what wrote an address, stop on code or data, read the instructions that led to a bug |
| [topemu-disassembly](topemu-disassembly/SKILL.md) | Separate code from data by running the game, and export the result |

## Install

1. Get TopEmu from the
   [releases page](https://github.com/Tower-of-Power/topemu/releases), or build
   it with `cargo build --locked --release -p top-app`. Put `topemu` on the
   `PATH`, or use its full path below. `topemu --help` must list `--mcp`.
2. Copy the three skill folders to where your agent looks for skills. For
   Claude Code that is `.claude/skills/` inside your project:

   ```sh
   mkdir -p /path/to/project/.claude/skills
   cp -r skills/topemu-* /path/to/project/.claude/skills/
   ```

3. Register the MCP server with your agent. For Claude Code, run this inside
   that project:

   ```sh
   claude mcp add topemu -- topemu --mcp --bios-dir /path/to/firmware
   ```

   Other clients take the JSON shown in the
   [MCP server page](../docs/tools/mcp.md#running). `--bios-dir` is optional.

An agent without an MCP client can use the same tools through
`topemu --mcp-script`, which topemu-run explains.

## Maintain

The [MCP server page](../docs/tools/mcp.md) and the server's own `tools/list`
are the reference. The skills send the agent to the
[support table](../docs/tools/mcp.md#support-by-system) and do not repeat its
rows, so a system that gains a debugger tool needs no change here. Change a
skill when a tool, an argument or a result field changes.
