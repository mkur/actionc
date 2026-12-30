import json
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from audit import check_claim, match, vm, manifest, KEYS


class Checks(unittest.TestCase):
    def test_partial_or_fabricated_build(self):
        w=dict.fromkeys(KEYS,1)
        w.update(procedure_planned_routines=3, procedure_unique_expansions=2,
                 procedure_unique_blocks=3, code_regions_visited=8,
                 regional_expansions=2, procedure_lowering_hits=1, procedure_tail_replays=1,
                 regional_blocks=3, regional_ops=5, procedure_selected_ops=5)
        ledger=[dict(kind='core',**w)]
        check_claim(w,ledger,[1,2])
        for overrides in [dict(materializations=2),dict(procedure_unique_blocks=8),
                          dict(procedure_planned_routines=2),dict(sizing_walks=1)]:
            with self.assertRaises(ValueError):
                check_claim(dict(w,**overrides),ledger,[1,2])
        with self.assertRaises(ValueError):
            check_claim(w,ledger,[1,1])
        with self.assertRaises(ValueError):
            check_claim(w,ledger*2,[1,2])

    def test_missing_incomplete_failed_and_wrong_input(self):
        with TemporaryDirectory() as name:
            path=Path(name)
            with self.assertRaises(ValueError):
                vm(path,'robot-full')
            (path/'vm.log').write_text('test result: FAILED')
            self.assertEqual(vm(path,'robot-full')[:2],('fail',{}))
            (path/'trace').mkdir()
            (path/'trace/manifest.json').write_text(json.dumps(dict(status='truncated')))
            with self.assertRaises(ValueError):
                manifest(path)
            with self.assertRaises(ValueError):
                match(dict(inputs=1),dict(inputs=2))
