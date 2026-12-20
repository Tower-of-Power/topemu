# SPDX-License-Identifier: MPL-2.0
"""Regeneration and policy tests for tools/neogeo_catalogue.py (F-NG-CONTENT, #889).

The fixtures in tools/tests/fixtures/neogeo_catalogue are synthetic: invented
set names, invented members, hashes of the member names. No test reads a real
software list, DAT or ROM. `golden/` holds the output the tool must produce for
them. To refresh it after an intended change:

    cd tools/tests/fixtures/neogeo_catalogue && python3 ../../../neogeo_catalogue.py \\
        generate --softlist softlist.xml --softlist-rev 1111111111111111111111111111111111111111 \\
        --arcade arcade.xml --arcade-rev 2222222222222222222222222222222222222222 \\
        --review review.tsv --out-dir golden

The last test regenerates the committed catalogue from the pinned inputs when
they are available: set TOPEMU_NEOGEO_SOFTLIST and TOPEMU_NEOGEO_ARCADE to the
files whose SHA-1 the committed headers record.
"""
import hashlib
import importlib.util
import os
import re
import shutil
import tempfile
import unittest
import xml.etree.ElementTree as ET
from pathlib import Path

TOOLS = Path(__file__).resolve().parents[1]
ROOT = TOOLS.parent
FIXTURES = Path(__file__).resolve().parent / "fixtures" / "neogeo_catalogue"
GOLDEN = FIXTURES / "golden"
DATA = ROOT / "crates" / "top-content" / "data" / "neogeo"
SOFT_REV = "1" * 40
ARCADE_REV = "2" * 40

spec = importlib.util.spec_from_file_location("neogeo_catalogue", TOOLS / "neogeo_catalogue.py")
tool = importlib.util.module_from_spec(spec)
spec.loader.exec_module(tool)

SENTINELS = [
    "SENTINEL-FILE-COMMENT", "SENTINEL-CHIP-COMMENT", "SENTINEL-SERIAL", "SENTINEL-ALT-TITLE",
    "SENTINEL-COMPAT", "SENTINEL-SLOT-CMC42", "SENTINEL-BIOSSET", "SENTINEL-DRIVER",
    "SENTINEL-DIP", "SENTINEL-FBNEO-HEADER",
]


def arguments(softlist=None, arcade=None, review=None, out_dir="unused"):
    return tool.build_parser().parse_args([
        "generate",
        "--softlist", str(softlist or FIXTURES / "softlist.xml"), "--softlist-rev", SOFT_REV,
        "--arcade", str(arcade or FIXTURES / "arcade.xml"), "--arcade-rev", ARCADE_REV,
        "--review", str(review or FIXTURES / "review.tsv"), "--out-dir", str(out_dir),
    ])


def generate(**kwargs):
    return tool.generate(arguments(**kwargs))


class RegenerationTests(unittest.TestCase):
    def test_the_synthetic_inputs_regenerate_the_golden_files_byte_for_byte(self):
        files = generate()
        for name in ("inventory.tsv", "recipes.tsv"):
            self.assertEqual((GOLDEN / name).read_text(encoding="utf-8"), files[name], name)

    def test_the_check_command_reports_stale_output(self):
        with tempfile.TemporaryDirectory() as out:
            args = arguments(out_dir=out)
            args.command = "check"
            self.assertEqual(tool.command_check(args), 1)
            self.assertEqual(tool.command_generate(args), 0)
            self.assertEqual(tool.command_check(args), 0)
            (Path(out) / "recipes.tsv").write_text("stale\n", encoding="utf-8")
            self.assertEqual(tool.command_check(args), 1)

    def test_the_output_does_not_depend_on_the_order_of_the_input(self):
        with tempfile.TemporaryDirectory() as work:
            soft = Path(work) / "soft.xml"
            tree = ET.parse(FIXTURES / "softlist.xml")
            root = tree.getroot()
            items = list(root)
            for item in items:
                root.remove(item)
            for item in reversed(items):
                root.append(item)
            tree.write(soft, encoding="unicode")
            arcade = Path(work) / "arcade.xml"
            tree = ET.parse(FIXTURES / "arcade.xml")
            root = tree.getroot()
            items = list(root)
            for item in items:
                root.remove(item)
            for item in reversed(items):
                root.append(item)
            tree.write(arcade, encoding="unicode")
            shuffled = generate(softlist=soft, arcade=arcade)
        # Input order changes the input hash line only.
        strip = lambda text: "\n".join(
            line for line in text.splitlines() if not line.startswith("# input"))
        base = generate()
        for name in ("inventory.tsv", "recipes.tsv"):
            self.assertEqual(strip(shuffled[name]), strip(base[name]), name)

    def test_two_runs_give_the_same_bytes(self):
        self.assertEqual(generate(), generate())


class PolicyTests(unittest.TestCase):
    def test_nothing_the_policy_forbids_reaches_the_output(self):
        files = generate()
        for name, text in files.items():
            for sentinel in SENTINELS:
                self.assertNotIn(sentinel, text, f"{name} leaks {sentinel}")
            self.assertNotIn("slot", text.lower().replace("slots", ""), name)
            self.assertNotIn("<", text, name)

    def test_inventory_rows_hold_only_the_allowed_fields(self):
        text = generate()["inventory.tsv"]
        for line in text.splitlines():
            if line.startswith("#"):
                continue
            fields = line.split("\t")
            if fields[0] == "S":
                self.assertEqual(len(fields), 9, line)
                self.assertIn(fields[1], ("mame-softlist", "mame-arcade"))
                self.assertRegex(fields[2], r"^[0-9a-f]{40}$")
            else:
                self.assertEqual(fields[0], "M")
                self.assertEqual(len(fields), 9, line)
                self.assertIn(fields[5], tool.REGION_ORDER)
                self.assertTrue(set(filter(None, fields[8].split(","))) <= {"bad-dump", "no-dump"})

    def test_every_row_names_its_source_and_every_source_names_its_revision(self):
        text = generate()["inventory.tsv"]
        self.assertIn(f"# input\tmame-softlist\t{SOFT_REV}\tsha1:", text)
        self.assertIn(f"# input\tmame-arcade\t{ARCADE_REV}\tsha1:", text)
        for line in text.splitlines():
            if line.startswith("S\t"):
                source, rev = line.split("\t")[1:3]
                self.assertEqual(rev, SOFT_REV if source == "mame-softlist" else ARCADE_REV)

    def test_arcade_machines_are_selected_by_board_and_the_bios_copies_are_not_repeated(self):
        text = generate()["inventory.tsv"]
        sets = [l.split("\t")[3] for l in text.splitlines() if l.startswith("S\tmame-arcade")]
        self.assertEqual(sets, ["neogeo", "noisepcb", "zeta", "zetab"])
        zeta = text.split("S\tmame-arcade\t" + ARCADE_REV + "\tzeta\t")[1].split("\nS\t")[0]
        self.assertNotIn("BIOS-P", zeta)
        zetab = [l for l in text.splitlines() if l.startswith("S\tmame-arcade") and "\tzetab\t" in l][0]
        self.assertEqual(zetab.split("\t")[4:6], ["zeta", "neogeo"])

    def test_member_sizes_account_for_continue_and_skip_chunks(self):
        text = generate()["inventory.tsv"]
        self.assertIn("\t2097152\t", [l for l in text.splitlines() if "\tz-c1.c1\t" in l and "mame-" not in l][-1])
        line = [l for l in text.splitlines() if l.startswith("M\tz-c1.c1") and "Continue" in l][0]
        self.assertTrue(line.endswith("Lane2:0:1048576,Continue:4194304:1048576\t"))
        skip = [l for l in text.splitlines() if l.startswith("M\tz-s1.s1") and "Skip" in l][0]
        self.assertIn("\t262144\t", skip)
        self.assertIn("Copy:0:131072,Skip:131072", skip)


class RecipeTests(unittest.TestCase):
    def test_a_recipe_without_a_review_line_stays_listed_only(self):
        text = generate()["recipes.tsv"]
        rows = {l.split("\t")[2]: l.split("\t") for l in text.splitlines() if l.startswith("R\t")}
        self.assertEqual(rows["alpha"][5], "runnable")
        self.assertTrue(rows["alpha"][13].startswith("reviewed:tester:2026-12-01;"))
        self.assertEqual(rows["alpha"][14:], ["identified-by-catalogue", "-"])
        for name in ("alphab", "crypt", "zeta"):
            self.assertEqual(rows[name][5], "listed-only", name)
            self.assertTrue(rows[name][13].startswith("draft;"), name)
            self.assertEqual(rows[name][14:], ["identified-by-catalogue", "-"], name)

    def test_review_decisions_land_in_the_recipe(self):
        rows = {l.split("\t")[2]: l.split("\t") for l in generate()["recipes.tsv"].splitlines()
                if l.startswith("R\t")}
        alpha, crypt = rows["alpha"], rows["crypt"]
        self.assertEqual((alpha[6], alpha[7], alpha[8]), ("standard", "2048", "578"))
        self.assertEqual((crypt[4], crypt[10], crypt[11]), ("neogeo", "cmc42", "sma-id"))
        self.assertIn("A\talpha-aes\talpha", generate()["recipes.tsv"])

    def test_recipe_transforms_preserve_review_order_without_duplicates(self):
        with tempfile.TemporaryDirectory() as work:
            review = Path(work) / "review.tsv"
            review.write_text(
                "transform crypt cmc42-c-bd\n"
                "transform crypt cmc-s\n"
                "transform crypt cmc42-c-bd\n",
                encoding="utf-8",
            )
            text = generate(review=review)["recipes.tsv"]
        rows = {l.split("\t")[2]: l.split("\t") for l in text.splitlines() if l.startswith("R\t")}
        self.assertEqual(rows["crypt"][10], "cmc42-c-bd,cmc-s")

    def test_notes_name_what_the_layer_one_rows_show(self):
        rows = {l.split("\t")[2]: l.split("\t") for l in generate()["recipes.tsv"].splitlines()
                if l.startswith("R\t")}
        self.assertEqual(rows["crypt"][12], "bad-dump,no-dump,audiocrypt-member")
        self.assertEqual(rows["zeta"][12], "")

    def test_the_declared_size_is_the_data_area_size_not_the_loaded_size(self):
        text = generate()["recipes.tsv"]
        block = text.split("R\tneogeo.alpha.r1")[1].split("\nR\t")[0]
        self.assertIn("G\tP\t1048576\t", block)

    def test_two_unlinked_identical_recipes_fail_the_review_but_not_a_draft(self):
        with tempfile.TemporaryDirectory() as work:
            soft = Path(work) / "soft.xml"
            text = (FIXTURES / "softlist.xml").read_text(encoding="utf-8")
            block = text.split('<software name="alpha">')[1].split("</software>")[0]
            twin = '<software name="alphatwin">' + block + "</software>\n"
            soft.write_text(text.replace("</softwarelist>", twin + "</softwarelist>"), encoding="utf-8")
            review = Path(work) / "review.tsv"
            review.write_text("support alpha runnable tester 2026-12-01\n", encoding="utf-8")
            with self.assertRaisesRegex(tool.CatalogueError, "unlinked identical recipes"):
                generate(softlist=soft, review=review)
            review.write_text(
                "support alpha runnable tester 2026-12-01\nalias_of alphatwin alpha\n", encoding="utf-8")
            self.assertIn("neogeo.alphatwin.r1", generate(softlist=soft, review=review)["recipes.tsv"])
            review.write_text("# nothing reviewed\n", encoding="utf-8")
            self.assertIn("neogeo.alphatwin.r1", generate(softlist=soft, review=review)["recipes.tsv"])

    def test_recipe_ops_are_consistent_with_their_declared_regions(self):
        # The same arithmetic recipe.rs checks: sums and extents.
        for line in generate()["recipes.tsv"].splitlines():
            if line.startswith("G\t"):
                declared = int(line.split("\t")[2])
            elif line.startswith("L\t"):
                _, _sha, size, _crc, _name, _flags, op = line.split("\t")
                consumed = 0
                for chunk in op.split(","):
                    parts = chunk.split(":")
                    if parts[0] in ("Skip",):
                        consumed += int(parts[1])
                    elif parts[0] == "Fill":
                        self.assertLessEqual(int(parts[1]) + int(parts[2]), declared)
                    elif parts[0] != "Reload":
                        consumed += int(parts[2])
                if not op.startswith("Fill"):
                    self.assertEqual(consumed, int(size), line)


class InputErrorTests(unittest.TestCase):
    def run_with(self, soft_text=None, review_text=None, arcade_text=None):
        with tempfile.TemporaryDirectory() as work:
            soft = Path(work) / "soft.xml"
            soft.write_text(soft_text or (FIXTURES / "softlist.xml").read_text(encoding="utf-8"),
                            encoding="utf-8")
            review = Path(work) / "review.tsv"
            review.write_text(review_text or "", encoding="utf-8")
            arcade = Path(work) / "arcade.xml"
            arcade.write_text(arcade_text or (FIXTURES / "arcade.xml").read_text(encoding="utf-8"),
                              encoding="utf-8")
            return generate(softlist=soft, review=review, arcade=arcade)

    def assert_refused(self, pattern, **kwargs):
        with self.assertRaisesRegex(tool.CatalogueError, pattern):
            self.run_with(**kwargs)

    def soft(self):
        return (FIXTURES / "softlist.xml").read_text(encoding="utf-8")

    def test_an_unknown_data_area_stops_the_tool_instead_of_dropping_data(self):
        self.assert_refused("unknown data area", soft_text=self.soft().replace(
            'dataarea name="mcu"', 'dataarea name="mcu"').replace(
            '<dataarea name="fixed" size="0x20000">', '<dataarea name="unheard" size="0x20000">', 1))

    def test_an_unknown_load_flag_stops_the_tool(self):
        self.assert_refused("unknown load flag", soft_text=self.soft().replace(
            'load16_byte', 'load64_odd', 1))

    def test_a_member_without_hashes_stops_the_tool(self):
        self.assert_refused("missing hash", soft_text=re.sub(
            r' sha1="[0-9a-f]{40}"', "", self.soft(), count=1))

    def test_a_malformed_hash_stops_the_tool(self):
        self.assert_refused("malformed hash", soft_text=re.sub(
            r'sha1="[0-9a-f]{40}"', 'sha1="XYZ"', self.soft(), count=1))

    def test_a_set_listed_twice_stops_the_tool(self):
        text = self.soft()
        block = text.split('<software name="alpha">')[1].split("</software>")[0]
        self.assert_refused("appears twice", soft_text=text.replace(
            "</softwarelist>", '<software name="alpha">' + block + "</software></softwarelist>"))

    def test_a_clone_of_an_unlisted_parent_stops_the_tool(self):
        self.assert_refused("is not in the list", soft_text=self.soft().replace(
            'cloneof="alpha"', 'cloneof="nowhere"'))

    def test_an_unknown_arcade_region_stops_the_tool(self):
        text = (FIXTURES / "arcade.xml").read_text(encoding="utf-8")
        self.assert_refused("unknown region", arcade_text=text.replace(
            "cslot1:fixed", "cslot1:unheard", 1))

    def test_a_revision_must_be_a_commit(self):
        args = arguments()
        args.softlist_rev = "main"
        with self.assertRaisesRegex(tool.CatalogueError, "40-hex"):
            tool.generate(args)

    def test_review_lines_are_checked(self):
        self.assert_refused("unknown support level", review_text="support alpha maybe a 2026-12-01\n")
        self.assert_refused("cannot read this line", review_text="wish alpha\n")
        self.assert_refused("unknown set", review_text="support nowhere runnable x 2026-12-01\n")
        self.assert_refused("defined twice", review_text="alias a alpha\nalias a zeta\n")
        self.assert_refused("names unknown set", review_text="alias a nowhere\n")
        self.assert_refused("norm needs", review_text="norm alpha Q abc\n")
        self.assert_refused("unknown qual status", review_text="qual alpha maybe -\n")
        self.assert_refused("supported row requires", review_text="qual alpha supported -\n")
        self.assert_refused(
            "cannot be supported while support is",
            review_text=f"qual alpha supported {'ab' * 32}\n",
        )
        self.assert_refused("unknown set", review_text="qual nowhere identified-by-catalogue -\n")


class FbneoTests(unittest.TestCase):
    def test_fbneo_rows_are_generated_locally_and_marked_fbneo_only(self):
        with tempfile.TemporaryDirectory() as work:
            out = Path(work) / "fbneo.tsv"
            code = tool.main(["fbneo", "--dat", str(FIXTURES / "fbneo.dat"),
                              "--inventory", str(GOLDEN / "inventory.tsv"), "--out", str(out)])
            self.assertEqual(code, 0)
            self.assertEqual((GOLDEN / "fbneo.tsv").read_text(encoding="utf-8"),
                             out.read_text(encoding="utf-8"))
            self.assertNotIn("SENTINEL-FBNEO-HEADER", out.read_text(encoding="utf-8"))
            rows = {l.split("\t")[2]: l.split("\t")[8] for l in out.read_text(encoding="utf-8").splitlines()
                    if l.startswith("S\t")}
            self.assertEqual(rows["hackset"], "fbneo-only")
            self.assertEqual(rows["zeta"], "")

    def test_fbneo_output_inside_the_repository_is_refused(self):
        inside = ROOT / "tools" / "tests" / "fbneo-should-not-exist.tsv"
        code = tool.main(["fbneo", "--dat", str(FIXTURES / "fbneo.dat"),
                          "--inventory", str(GOLDEN / "inventory.tsv"), "--out", str(inside)])
        self.assertEqual(code, 1)
        self.assertFalse(inside.exists())

    def test_no_fbneo_row_is_in_the_committed_data(self):
        for name in ("inventory.tsv", "recipes.tsv"):
            text = (DATA / name).read_text(encoding="utf-8")
            self.assertNotIn("fbneo", text.lower().replace("fbneo-only", ""), name)
        for line in (DATA / "inventory.tsv").read_text(encoding="utf-8").splitlines():
            if line.startswith("S\t"):
                self.assertIn(line.split("\t")[1], ("mame-softlist", "mame-arcade"))


class CommittedDataTests(unittest.TestCase):
    """The files crates/top-content embeds."""

    def setUp(self):
        self.inventory = (DATA / "inventory.tsv").read_text(encoding="utf-8")
        self.recipes = (DATA / "recipes.tsv").read_text(encoding="utf-8")

    def test_the_headers_record_pinned_commits_and_input_hashes(self):
        for text in (self.inventory, self.recipes):
            for line in text.splitlines():
                if line.startswith("# input"):
                    fields = line.split("\t")
                    self.assertRegex(fields[2], r"^[0-9a-f]{40}$")
                    self.assertRegex(fields[3], r"^sha1:[0-9a-f]{40}$")

    def test_sets_and_members_are_sorted_as_the_tool_sorts_them(self):
        keys = []
        for line in self.inventory.splitlines():
            if line.startswith("S\t"):
                fields = line.split("\t")
                keys.append((fields[1], fields[3]))
        self.assertEqual(keys, sorted(keys))
        ids = [l.split("\t")[1] for l in self.recipes.splitlines() if l.startswith("R\t")]
        self.assertEqual(ids, sorted(ids))

    def test_every_recipe_has_a_softlist_row_and_the_counts_agree(self):
        soft = {l.split("\t")[3] for l in self.inventory.splitlines() if l.startswith("S\tmame-softlist")}
        recipes = {l.split("\t")[2] for l in self.recipes.splitlines() if l.startswith("R\t")}
        self.assertEqual(soft, recipes)

    def test_support_follows_the_review_file(self):
        review = tool.Review.parse(DATA / "review.tsv")
        for line in self.recipes.splitlines():
            if line.startswith("R\t"):
                fields = line.split("\t")
                level = review.support.get(fields[2], ("listed-only", "", ""))[0]
                self.assertEqual(fields[5], level, fields[2])
                qual_status, qual_ev = review.qual.get(fields[2], ("identified-by-catalogue", "-"))
                self.assertEqual(fields[14], qual_status, fields[2])
                self.assertEqual(fields[15], qual_ev, fields[2])

    def test_every_line_matches_the_grammar_the_crate_parses(self):
        token = re.compile(r"^[a-z0-9._-]{1,48}$")
        chunk = re.compile(
            r"^(?:(?:Copy|WordSwap|Lane2|Lane4|WordLane4|Continue|Reload):\d+:\d+|Skip:\d+|Fill:\d+:\d+:\d+)$")
        for number, line in enumerate(self.recipes.splitlines(), 1):
            if not line or line.startswith("#"):
                continue
            fields = line.split("\t")
            where = f"recipes.tsv:{number}"
            if fields[0] == "R":
                self.assertEqual(len(fields), 16, where)
                self.assertRegex(fields[1], r"^[a-z0-9._-]{1,64}$", where)
                self.assertRegex(fields[2], token, where)
                self.assertIn(fields[14], ("identified-by-catalogue", "supported"), where)
                self.assertTrue(fields[15] == "-" or re.match(r"^[0-9a-f]{64}$", fields[15]), where)
            elif fields[0] == "G":
                self.assertEqual(len(fields), 4, where)
            elif fields[0] == "L":
                self.assertEqual(len(fields), 7, where)
                self.assertTrue(fields[1] == "" or re.match(r"^[0-9a-f]{40}$", fields[1]), where)
                for op in fields[6].split(","):
                    self.assertRegex(op, chunk, where)
            else:
                self.assertEqual(fields[0], "A", where)

    def test_regeneration_from_the_pinned_inputs_reproduces_the_committed_files(self):
        soft = os.environ.get("TOPEMU_NEOGEO_SOFTLIST")
        arcade = os.environ.get("TOPEMU_NEOGEO_ARCADE")
        if not soft or not arcade:
            self.skipTest("set TOPEMU_NEOGEO_SOFTLIST and TOPEMU_NEOGEO_ARCADE to the pinned inputs")
        headers = {}
        for line in self.inventory.splitlines():
            if line.startswith("# input"):
                fields = line.split("\t")
                headers[fields[1]] = (fields[2], fields[3])
        for path, source in ((soft, "mame-softlist"), (arcade, "mame-arcade")):
            digest = hashlib.sha1(Path(path).read_bytes()).hexdigest()
            self.assertEqual(f"sha1:{digest}", headers[source][1],
                             f"{source} input is not the pinned file")
        with tempfile.TemporaryDirectory() as out:
            args = tool.build_parser().parse_args([
                "check", "--softlist", soft, "--softlist-rev", headers["mame-softlist"][0],
                "--arcade", arcade, "--arcade-rev", headers["mame-arcade"][0],
                "--review", str(DATA / "review.tsv"), "--out-dir", str(DATA)])
            self.assertEqual(tool.command_check(args), 0)
            del out


if __name__ == "__main__":
    unittest.main()
