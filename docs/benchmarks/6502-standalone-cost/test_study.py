"""Small checks for the standalone study, independent of application artifacts."""
from pathlib import Path
import tempfile
import unittest

from cost_build import patch
from study import MIR, accounting, classify, vm_result


class TestStudy(unittest.TestCase):
    def test_isolated_patch(self):
        for newline in ('\n', '\r\n'):
            with self.subTest(newline=newline), tempfile.TemporaryDirectory() as tmp:
                root = Path(tmp)
                (root / 'src').mkdir()
                path = root / 'src/file.rs'
                path.write_bytes(newline.join(['one', 'two', 'three']).encode())
                patch(root, 'file', 'one\ntwo', 'changed')
                self.assertEqual(path.read_text(), 'changed\nthree')
                with self.assertRaises(ValueError):
                    patch(root, 'file', 'one\ntwo', 'changed')

    def test_fixed_work(self):
        work = dict(materializations=1, plan_form_passes=1, form_selection_passes=1,
                    plan_layout_solves=1, byte_encodings=1, rewrite_scans=10)
        accounting('local', work)
        accounting('basic', dict(work, cost_conservative_tail=1))
        for key in ('materializations', 'core_callee_scope_fallbacks', 'regional_relinks',
                    'procedure_binding_trials', 'rewrite_validation_checks', 'cost_conservative_tail'):
            with self.subTest(counter=key), self.assertRaises(ValueError):
                accounting('local', dict(work, **{key: work.get(key, 0) + 1}))

    def test_placement_owns_nested_late_work_once(self):
        names = dict(run='actionc::cli::run_compiler', late=MIR + 'finish_materialization',
                     place=MIR + 'parameter_homes::select_output',
                     resume=MIR + 'preparation::finish_resume')
        graph = """Thread_1: actionc
      10 run  (in actionc)
      ! 6 place  (in actionc)
      !   5 resume  (in actionc)
      !     3 late  (in actionc)
      !       1 0x0
      ! 3 late  (in actionc)
      1 ???  (in <unknown binary>)
"""
        result = classify(graph, names)
        self.assertEqual(result['samples'], 10)
        self.assertEqual(result['placement_resume'], 5)
        self.assertEqual(result['placement_other'], 1)
        self.assertEqual(result['late'], 3)
        self.assertEqual(result['other'], 1)
        with self.assertRaises(ValueError):
            classify(graph, {})

    def test_unrelated_vm_failures_are_not_expected(self):
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp)
            (out / 'xex').write_bytes(bytes.fromhex('ffff0030ea99'))
            log = out / 'vm.log'
            log.write_text('did not reach $9084\ntest result: FAILED. 0 passed; 1 failed')
            self.assertEqual(vm_result(out, 'robot-full', 'local', False)['status'], 'fail')
            with self.assertRaises(ValueError):
                vm_result(out, 'robot-full', 'basic', False)
            with self.assertRaises(ValueError):
                vm_result(out, 'robot-full', 'estimated', False)
