# MIR6502 argument capture measurements

[Implementation plan](../../MIR6502_SARGS_SPECIALIZATION_IMPLEMENTATION_PLAN.md)
· [Historical listing trials](listing-trials.csv)

## Generic control

Clean revision `7179fa55`, release MIR6502 with the modern profile.
The [image matrix](../6502-codegen-refresh/images.py) produced 28
MIR6502 images. At $3000 the practice image measures 12,238 bytes on
cartridge and 12,584 standalone. The 64-tick standalone VM run took
299,641 cycles without enemies and 754,376 with four. The latter entered
Compose 264 times and DrawRow 136 times. Generic SArgs used 65,560 cycles.
The stage counts below include speculative compilations and exclude
dynamic VM visits.

Use [measure.py](measure.py) with the matching actionc-emit executable and
the fresh matrix directory to compare traced bytes, compiler work and
elapsed seconds. The input hash covers the root source. The revision
pins the included files. Timing uses one sequential run per input.
