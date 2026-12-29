# SPDX-License-Identifier: MPL-2.0
# Import a topemu.cdl/2 or topemu.disassembly/2 file into the open program.
# @category TopEmu
# @runtime PyGhidra
"""Ghidra importer for ADR-0085 files. See docs/tools/disassembly-v2.md.

Only `GhidraHost`, `_api` and `main` know Ghidra. The adapter receives its
program and classes, so tests run it without a Ghidra installation.
"""

import contextlib
import sys
from pathlib import Path
from types import SimpleNamespace

try:
    _HERE = Path(__file__).resolve().parent
except NameError:  # a script runner that does not set __file__
    _HERE = Path(str(getSourceFile().getAbsolutePath())).parent  # noqa: F821
if str(_HERE) not in sys.path:
    sys.path.insert(0, str(_HERE))

import topemu_interchange as interchange  # noqa: E402

# `branch` does not say whether it is conditional, so use the generic flow.
REF_TYPES = {
    "branch": "FLOW",
    "call": "UNCONDITIONAL_CALL",
    "read": "READ",
    "write": "WRITE",
    "pointer": "DATA",
    "callback": "DATA",
}
SOURCES = {"observed": "IMPORTED", "user": "USER_DEFINED"}
MNEMONIC = -1  # CodeUnit.MNEMONIC: the reference belongs to no operand
BOOKMARK = "Analysis"


class GhidraHost:
    def __init__(self, program, api):
        self.program = program
        self.api = api

    def _address(self, at):
        factory = self.program.getAddressFactory()
        if at.space:
            space = factory.getAddressSpace(at.space)
        else:
            space = factory.getDefaultAddressSpace()
        if space is None:
            raise interchange.Refused(f"no address space {at.space!r}")
        # The Java parameter is a signed long holding an unsigned byte offset.
        offset = at.offset - (1 << 64) if at.offset >= 1 << 63 else at.offset
        return space.getAddress(offset)

    def is_mapped(self, at):
        try:
            address = self._address(at)
        except self.api.AddressOutOfBoundsException:
            return False
        return bool(self.program.getMemory().contains(address))

    @contextlib.contextmanager
    def transaction(self):
        number = self.program.startTransaction("Import TopEmu evidence")
        done = False
        try:
            yield
            done = True
        finally:
            self.program.endTransaction(number, done)

    def instruction(self, at):
        address = self._address(at)
        if self.program.getListing().getInstructionAt(address) is not None:
            return interchange.PRESENT
        # One instruction only: following flow would add unobserved code.
        only = self.api.AddressSet(address, address)
        command = self.api.DisassembleCommand(address, only, False)
        command.enableCodeAnalysis(False)
        command.applyTo(self.program)
        made = self.program.getListing().getInstructionAt(address) is not None
        return interchange.ADDED if made else interchange.REJECTED

    def label(self, at, name):
        address = self._address(at)
        table = self.program.getSymbolTable()
        if any(str(s.getName()) == name for s in table.getSymbols(address)):
            return interchange.PRESENT
        try:
            table.createLabel(address, name, self.api.SourceType.IMPORTED)
        except (self.api.InvalidInputException, self.api.DuplicateNameException):
            return interchange.REJECTED
        return interchange.ADDED

    def reference(self, source, target, kind, evidence):
        start, stop = self._address(source), self._address(target)
        manager = self.program.getReferenceManager()
        if any(r.getToAddress() == stop for r in manager.getReferencesFrom(start)):
            return interchange.PRESENT
        manager.addMemoryReference(
            start,
            stop,
            getattr(self.api.RefType, REF_TYPES[kind]),
            getattr(self.api.SourceType, SOURCES[evidence]),
            MNEMONIC,
        )
        return interchange.ADDED

    def note(self, at, schema, groups):
        """Keep one bookmark per evidence value and replace our earlier ones."""
        address = self._address(at)
        manager = self.program.getBookmarkManager()
        changed = False
        for evidence, tag in interchange.TAGS.items():
            category = f"{schema} {tag}"
            old = manager.getBookmark(address, BOOKMARK, category)
            if evidence not in groups:
                if old is not None:
                    manager.removeBookmark(old)
                    changed = True
                continue
            text = "\n".join(groups[evidence])
            if old is None or str(old.getComment()) != text:
                manager.setBookmark(address, BOOKMARK, category, text)
                changed = True
        return interchange.ADDED if changed else interchange.PRESENT


def _api():
    from ghidra.app.cmd.disassemble import DisassembleCommand
    from ghidra.program.model.address import AddressOutOfBoundsException, AddressSet
    from ghidra.program.model.symbol import RefType, SourceType
    from ghidra.util.exception import DuplicateNameException, InvalidInputException

    return SimpleNamespace(
        AddressOutOfBoundsException=AddressOutOfBoundsException,
        AddressSet=AddressSet,
        DisassembleCommand=DisassembleCommand,
        DuplicateNameException=DuplicateNameException,
        InvalidInputException=InvalidInputException,
        RefType=RefType,
        SourceType=SourceType,
    )


def main():
    # The names below are supplied by Ghidra's script environment.
    argv = [str(arg) for arg in getScriptArgs()]  # noqa: F821
    if not argv:
        file = askFile("TopEmu v2 export", "Import")  # noqa: F821
        maps = askString("Maps", "STORE[@GENERATION]=[SPACE:]BASE ...")  # noqa: F821
        argv = [str(file.getAbsolutePath())]
        argv += [f"--map={text}" for text in str(maps).split()]
    options = interchange.arguments(argv)
    host = GhidraHost(currentProgram, _api())  # noqa: F821
    for line in interchange.run(
        host, options.files, options.maps, options.disassemble
    ):
        print(line)


if __name__ == "__main__":
    main()
