"""Use the previous study's exact admission overrides on the new allocator."""
from qualify_callees import HERE, REV, old
import admission

if __name__ == "__main__":
    probe = admission.probe
    admission.HERE = HERE
    # The historical driver calls its control "order". Use the real candidate
    # as that reference and require identical bytes without overrides.
    admission.ROOT = old.ROOT / "estimates"
    admission.ROOT.mkdir(parents=True, exist_ok=True)
    reference = admission.ROOT / "order"
    if not reference.exists():
        reference.symlink_to(old.ROOT / "candidate", target_is_directory=True)
    assert reference.samefile(old.ROOT / "candidate")
    admission.DEST = probe.DEST = admission.ROOT / "probe"
    probe.REV = REV
    probe.instrument = admission.instrument
    probe.audit.ENV = dict(old.ENV, ACTIONC_MIR6502_SELECTION="callee-first")
    probe.compile_probe()
    probe.build_vm()
    admission.run()
    admission.tn_compares()
