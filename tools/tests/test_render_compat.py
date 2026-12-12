# SPDX-License-Identifier: MPL-2.0
import json
from pathlib import Path
import runpy
import tempfile
import unittest

RENDER = runpy.run_path(str(Path(__file__).resolve().parents[1] / 'compat-sweep/render-compat.py'))


class RenderCompatTest(unittest.TestCase):
    def test_duplicates_aliases_sets_and_literal_titles(self):
        with tempfile.TemporaryDirectory(prefix='top-render-compat-') as work:
            root = Path(work)
            digest = 'a' * 40
            result = {'sha1': digest, 'class': 'hypotheses', 'strict': {
                'hypotheses': [{'unknowns': ['U-0292', 'U-0109', 'U-0292']}]}}
            skip = {'sha1': digest, 'class': 'skipped'}
            index = root / 'index.jsonl'
            index.write_text('\n'.join(json.dumps({'sha1': digest, 'file_name': name})
                                       for name in ['Z alias.md', 'A | [game] & <x>.md']))
            results = root / 'results.jsonl'
            results.write_text('\n'.join(map(json.dumps, [skip, result, result, skip])))
            inputs = [('USA', results, index), ('Aftermarket', results, index)]
            text = RENDER['render'](inputs, 'fec6b405')
            self.assertEqual(text, RENDER['render'](list(reversed(inputs)), 'fec6b405'))
            self.assertEqual(text.count('`aaaaaaaaaaaa`'), 1)
            self.assertIn('| Runs | 1 | 1 | 1 |', text)
            self.assertIn('A &#124; &#91;game&#93; &amp; &lt;x&gt;', text)
            self.assertIn('HACK-0004; HACK-0006', text)
            self.assertIn('| Aftermarket, USA | Runs |', text)
            results.write_text(json.dumps(result) + '\n' + json.dumps({**result, 'class': 'black'}))
            with self.assertRaisesRegex(ValueError, 'conflicting results'):
                RENDER['render'](inputs, 'fec6b405')

    def test_all_statuses_and_input_sensitive_note(self):
        for classification, status in RENDER['STATUS'].items():
            with self.subTest(classification=classification), tempfile.TemporaryDirectory(
                prefix='top-render-compat-'
            ) as work:
                root = Path(work)
                digest = 'b' * 40
                results, index = root / 'results.jsonl', root / 'index.jsonl'
                results.write_text(json.dumps({'sha1': digest, 'class': classification}))
                index.write_text(json.dumps({'sha1': digest, 'file_name': 'Game.md'}))
                text = RENDER['render']([('USA', results, index)], 'fec6b405')
                self.assertIn(f'| Game | USA | {status} |', text)
        digest = sorted(RENDER['INPUT_SENSITIVE'])[0]
        row = {'sha1': digest, 'class': 'black'}
        self.assertIn('Input-sensitive flag', RENDER['notes'](row, 'fec6b405'))
        self.assertEqual('—', RENDER['notes'](row, 'new-build'))
        with self.assertRaisesRegex(ValueError, 'unmapped replay hypothesis'):
            RENDER['notes']({'strict': {'hypotheses': [{'unknowns': ['U-9999']}]}}, 'fec6b405')


if __name__ == '__main__':
    unittest.main()
