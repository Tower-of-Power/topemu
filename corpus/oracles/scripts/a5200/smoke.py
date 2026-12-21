"""Exercise the MAME-for-ai MCP handlers with an isolated, bounded process."""

import json
import sys
import tempfile
from pathlib import Path

from mame_for_ai.mcp_server import McpServer


def main():
    scratch = Path.cwd()
    bios = Path(sys.argv[1]).resolve()
    cart = Path(sys.argv[2]).resolve()
    launcher = Path(__file__).with_name("bounded-mame.sh").resolve()
    with tempfile.TemporaryDirectory(prefix="mcp-", dir=scratch) as work:
        tempfile.tempdir = work
        server = McpServer()

        def call(name, **arguments):
            reply = server.handle({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "tools/call",
                "params": {"name": name, "arguments": arguments},
            })["result"]
            content = reply["content"][0]["text"]
            if reply.get("isError"):
                raise RuntimeError(f"{name}: {content}")
            return json.loads(content)

        session = call(
            "session.load", driver="a5200", cart=str(cart), rompath=[str(bios)],
            mame_path=str(launcher), timeout_seconds=25,
        )["session"]
        try:
            step = call("run.step_frames", session=session, frames=3)
            registers = call("cpu.registers", session=session, cpu=":maincpu")["registers"]
            ready = call("cpu.read_memory", session=session, address=0x80, length=1)["data"]
            vcount = call("cpu.read_memory", session=session, address=0xd40b, length=1)["data"]
            if ready != "a5" or not 0x8000 <= registers["PC"] < 0x8100:
                raise RuntimeError("Cartridge test loop did not run")
            print(json.dumps({
                "step": step, "registers": registers, "ready": ready, "vcount": vcount,
            }, sort_keys=True))
        finally:
            call("session.shutdown", session=session)


if __name__ == "__main__":
    main()
