# SPDX-License-Identifier: MPL-2.0
"""IDA importer for ADR-0085 files. See docs/tools/disassembly-v2.md.

Only `IdaHost`, `_api` and `main` know IDA. The adapter receives its modules,
so tests run it without an IDA installation.
"""

import contextlib
import sys
from pathlib import Path
from types import SimpleNamespace

_HERE = Path(__file__).resolve().parent
if str(_HERE) not in sys.path:
    sys.path.insert(0, str(_HERE))

import topemu_interchange as interchange  # noqa: E402

CODE_REFS = {"branch": "fl_JN", "call": "fl_CN"}
DATA_REFS = {"read": "dr_R", "write": "dr_W", "pointer": "dr_O", "callback": "dr_O"}


class IdaHost:
    def __init__(self, api):
        self.api = api

    def is_mapped(self, at):
        if at.space:
            raise interchange.Refused("IDA maps take a linear address, not a space")
        if not self.api.ida_bytes.is_mapped(at.offset):
            return False
        if self.api.ida_bytes.nbits(at.offset) != 8:
            raise interchange.Refused(f"{at} is not in a segment of 8-bit bytes")
        return True

    @contextlib.contextmanager
    def transaction(self):
        # IDA has no transaction a script can roll back.
        yield

    def instruction(self, at):
        data = self.api.ida_bytes
        flags = data.get_flags(at.offset)
        if data.is_code(flags):
            return interchange.PRESENT
        # create_insn could otherwise replace a data item the user defined.
        if not data.is_unknown(flags):
            return interchange.REJECTED
        made = self.api.ida_ua.create_insn(at.offset) > 0
        return interchange.ADDED if made else interchange.REJECTED

    def label(self, at, name):
        names = self.api.ida_name
        if names.get_name(at.offset) == name:
            return interchange.PRESENT
        # An address has one name here. The note keeps every competing label.
        flags = self.api.ida_bytes.get_flags(at.offset)
        if self.api.ida_bytes.has_user_name(flags):
            return interchange.REJECTED
        made = names.set_name(at.offset, name, names.SN_CHECK | names.SN_NOWARN)
        return interchange.ADDED if made else interchange.REJECTED

    def reference(self, source, target, kind, evidence):
        refs = self.api.ida_xref
        existing = self.api.idautils.XrefsFrom(source.offset, 0)
        if any(xref.to == target.offset for xref in existing):
            return interchange.PRESENT
        # XREF_USER only stops reanalysis from deleting it. The note has the tag.
        if kind in CODE_REFS:
            add, name = refs.add_cref, CODE_REFS[kind]
        else:
            add, name = refs.add_dref, DATA_REFS[kind]
        made = add(source.offset, target.offset, getattr(refs, name) | refs.XREF_USER)
        return interchange.ADDED if made else interchange.REJECTED

    def note(self, at, schema, groups):
        """Replace our lines in the comment and keep everyone else's."""
        data = self.api.ida_bytes
        old = data.get_cmt(at.offset, False) or ""
        lines = old.split("\n") if old else []
        lines = [line for line in lines if not line.startswith(f"{schema} ")]
        for evidence in interchange.TAGS:
            lines += [f"{schema} {line}" for line in groups.get(evidence, ())]
        text = "\n".join(lines)
        if text == old:
            return interchange.PRESENT
        # Read it back: a shortened comment would lose claims silently.
        if (
            data.set_cmt(at.offset, text, False)
            and data.get_cmt(at.offset, False) == text
        ):
            return interchange.ADDED
        data.set_cmt(at.offset, old, False)
        return interchange.REJECTED


def _api():
    import ida_bytes
    import ida_name
    import ida_ua
    import ida_xref
    import idautils

    return SimpleNamespace(
        ida_bytes=ida_bytes,
        ida_name=ida_name,
        ida_ua=ida_ua,
        ida_xref=ida_xref,
        idautils=idautils,
    )


def main():
    import ida_auto
    import ida_kernwin
    import idc

    argv = list(idc.ARGV[1:])
    if not argv:
        file = ida_kernwin.ask_file(False, "*.json", "TopEmu v2 export")
        maps = file and ida_kernwin.ask_str("", 0, "STORE[@GENERATION]=BASE ...")
        if not maps:
            return
        argv = [file, *(f"--map={text}" for text in maps.split())]
    options = interchange.arguments(argv)
    ida_auto.auto_wait()
    for line in interchange.run(
        IdaHost(_api()), options.files, options.maps, options.disassemble
    ):
        print(line)


if __name__ == "__main__":
    main()
