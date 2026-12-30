import json
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory

from audit import KEYS, check_claim, manifest, match, vm


class Checks(unittest.TestCase):
    def test_partial_or_fabricated_build(self):
        w = dict.fromkeys(KEYS, 1)
        w.update(
            procedure_planned_routines=3,
            procedure_unique_expansions=2,
            procedure_unique_blocks=3,
            code_regions_visited=8,
            regional_expansions=2,
            procedure_lowering_hits=1,
            procedure_tail_replays=1,
            regional_blocks=3,
            regional_ops=5,
            procedure_selected_ops=5,
        )
        ledger = [dict(kind='core', **w)]
        check_claim(w, ledger, [1, 2])
        for overrides in [
            {'materializations': 2},
            {'procedure_unique_blocks': 8},
            {'procedure_planned_routines': 2},
            {'sizing_walks': 1},
        ]:
            with self.assertRaises(ValueError):
                check_claim(dict(w, **overrides), ledger, [1, 2])
        with self.assertRaises(ValueError):
            check_claim(w, ledger, [1, 1])
        with self.assertRaises(ValueError):
            check_claim(w, ledger * 2, [1, 2])

    def test_missing_incomplete_failed_and_wrong_input(self):
        with TemporaryDirectory() as name:
            path = Path(name)
            with self.assertRaises(ValueError):
                vm(path, 'robot-full')
            (path / 'vm.log').write_text('test result: FAILED')
            self.assertEqual(vm(path, 'robot-full')[:2], ('fail', {}))
            (path / 'trace').mkdir()
            (path / 'trace/manifest.json').write_text(json.dumps({'status': 'truncated'}))
            with self.assertRaises(ValueError):
                manifest(path)
            with self.assertRaises(ValueError):
                match({'inputs': 1}, {'inputs': 2})

    def test_pair_requires_both_compilers_and_whole_rounds(self):
        from publish import batches
        from timing import time_cases

        pair = ('Control', 'Strict')
        items = [
            {'build': label, 'reverse': '0', 'round': str(n), 'wall_s': n, 'rss_kib': 100}
            for label in pair
            for n in range(1, 4)
        ]
        self.assertEqual([x['median_s'] for x in batches(items, pair)], [2, 2])
        for bad in (items[:-1], items + items[:1]):
            with self.assertRaises(ValueError):
                batches(bad, pair)
        with self.assertRaises(ValueError):
            time_cases(Path('.'), ('Strict', 'Strict'))

    def test_exact_vm_request_inherits_only_this_images_switches(self):
        from replay import command

        with TemporaryDirectory() as name:
            path = Path(name) / 'tn-standalone'
            path.mkdir()
            (path / 'disabled').write_text('captured,homes')
            args, env = command(path, {'tn_dispatch': 'vm'})
            self.assertEqual(args[3], 'standalone_selected_directory_panels_and_copy')
            self.assertEqual(env['ACTIONC_PROCEDURE_DISABLE'], 'captured,homes')
            args, env = command(Path(name) / 'robot-full', {'mr_robot': 'full'})
            self.assertEqual(env['ACTIONC_PROCEDURE_DISABLE'], '')
