# Standalone VM failures

## C/O2/robot-full/vm.log

```text

running 1 test

thread 'standalone_selected_full_frame' (689946) panicked at tools/vm-runtime-tests/tests/mr_robot.rs:118:9:
did not reach $90BF
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace
test standalone_selected_full_frame ... FAILED

failures:

failures:
    standalone_selected_full_frame

test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 22 filtered out; finished in 1.32s
```

## Reserve/O2/robot-full/vm.log

```text

running 1 test

thread 'standalone_selected_full_frame' (701397) panicked at tools/vm-runtime-tests/tests/mr_robot.rs:118:9:
did not reach $901C
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace
test standalone_selected_full_frame ... FAILED

failures:

failures:
    standalone_selected_full_frame

test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 22 filtered out; finished in 1.38s
```

## Joint/O2/robot-full/vm.log

```text

running 1 test

thread 'standalone_selected_full_frame' (708750) panicked at tools/vm-runtime-tests/tests/mr_robot.rs:112:32:
called `Result::unwrap()` on an `Err` value: UnsupportedOpcode { pc: 32631, opcode: 143 }
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace
test standalone_selected_full_frame ... FAILED

failures:

failures:
    standalone_selected_full_frame

test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 22 filtered out; finished in 1.27s
```

## Goal/O2/robot-standalone/vm.log

```text

running 1 test
actors=false xex=16616 play=185874 draw=120186 peak=6766
mr-robot,false,MACHINE.Paint,312,57304
mr-robot,false,PLAY.TakeItem,246,45312
mr-robot,false,MACHINE.TrackEnemies,305,32576
mr-robot,false,PLAY.PlayTick,516,27429
mr-robot,false,ACTION.RUNTIME.RESIDENT::SetBlock,35,19904
mr-robot,false,PLAY.Walk,292,14432
mr-robot,false,PLAY.Support,74,13376
mr-robot,false,ARTWORK.Player,374,12544
mr-robot,false,ROOM.TileAt,40,8704
mr-robot,false,PLAY.Contact,137,8672
mr-robot,false,AUDIO.Movement,279,6336
mr-robot,false,MACHINE.StatusLine,194,6289
mr-robot,false,MACHINE.Number,127,5060
mr-robot,false,PLAY.MoveEnemy,844,4800
mr-robot,false,MACHINE.Present,155,4509
mr-robot,false,PLAY.MoveAcross,124,4384
mr-robot,false,AUDIO.Footstep,52,3824
mr-robot,false,PLAY.Resolve,344,3469
mr-robot,false,AUDIO.Update,46,3328
mr-robot,false,AUDIO.Shield,121,3072
mr-robot,false,PLAY.Ladder,18,2560
mr-robot,false,MAIN.Main,255,2240
mr-robot,false,PLAY.TryClimb,188,2048
mr-robot,false,AUDIO.Bombs,93,1984
mr-robot,false,AUDIO.Pause,21,1920
mr-robot,false,PLAY.ClearEvents,18,1792
mr-robot,false,ROOM.Clean,17,1216
mr-robot,false,PLAY.Horizontal,37,1056
mr-robot,false,AUDIO.Jump,76,896
mr-robot,false,PLAY.Magnet,73,832
mr-robot,false,PLAY.StartWalking,6,768
mr-robot,false,PLAY.Fuses,102,768
mr-robot,false,ACTION.RUNTIME.RESIDENT::MoveBlock,39,752
mr-robot,false,ROOM.Change,62,744
mr-robot,false,PLAY.Credit,138,616
mr-robot,false,ROOM.Mark,56,352
mr-robot,false,ARTWORK.Animate,3,192
actors=true xex=16616 play=231066 draw=550315 peak=13566
mr-robot,true,MACHINE.Paint,312,93784
mr-robot,true,MACHINE.Compose,492,93086
mr-robot,true,MACHINE.DrawRow,377,68744
mr-robot,true,MACHINE.PublishSlot,71,48704
mr-robot,true,MACHINE.TrackEnemies,305,48208
mr-robot,true,PLAY.MoveEnemy,844,46728
mr-robot,true,PLAY.TakeItem,246,45312
mr-robot,true,ACTION.RUNTIME.RESIDENT::MoveBlock,39,42984
mr-robot,true,MACHINE.DrawEnemy,189,42816
mr-robot,true,MACHINE.Present,155,32928
mr-robot,true,PLAY.PlayTick,516,27429
mr-robot,true,ACTION.RUNTIME.RESIDENT::SetBlock,35,19904
mr-robot,true,MACHINE.Missile,353,15552
mr-robot,true,PLAY.Walk,292,14432
mr-robot,true,PLAY.Support,74,13376
mr-robot,true,ARTWORK.Player,374,12544
mr-robot,true,ROOM.TileAt,40,11968
mr-robot,true,ACTION.RUNTIME.SYSLIB::MultI,53,11312
mr-robot,true,PLAY.Contact,137,8672
mr-robot,true,ARTWORK.Mask,86,8256
mr-robot,true,ROOM.Mark,56,8000
mr-robot,true,AUDIO.Movement,279,6336
mr-robot,true,MACHINE.StatusLine,194,6289
mr-robot,true,MACHINE.Footprint,64,6000
mr-robot,true,MACHINE.Number,127,5060
mr-robot,true,PLAY.MoveAcross,124,4384
mr-robot,true,AUDIO.Footstep,52,3824
mr-robot,true,PLAY.Resolve,344,3469
mr-robot,true,AUDIO.Update,46,3328
mr-robot,true,AUDIO.Shield,121,3072
mr-robot,true,PLAY.Ladder,18,2560
mr-robot,true,ACTION.RUNTIME.SYSLIB::MultB,34,2496
mr-robot,true,MAIN.Main,255,2240
mr-robot,true,PLAY.TryClimb,188,2048
mr-robot,true,AUDIO.Bombs,93,1984
mr-robot,true,ACTION.RUNTIME.SYSLIB::SMOps,36,1984
mr-robot,true,AUDIO.Pause,21,1920
mr-robot,true,PLAY.ClearEvents,18,1792
mr-robot,true,ROOM.Clean,17,1216
mr-robot,true,PLAY.Horizontal,37,1056
mr-robot,true,AUDIO.Jump,76,896
mr-robot,true,PLAY.Magnet,73,832
mr-robot,true,PLAY.Fuses,102,768
mr-robot,true,PLAY.StartWalking,6,768
mr-robot,true,ROOM.Change,62,744
mr-robot,true,PLAY.Credit,138,616
mr-robot,true,ACTION.RUNTIME.SYSLIB::SetSign,4,384
mr-robot,true,ACTION.RUNTIME.SYSLIB::SS1,17,384
mr-robot,true,ARTWORK.Animate,3,192

thread 'standalone_selected_practice_frames' (757260) panicked at tools/vm-runtime-tests/tests/mr_robot.rs:846:5:
practice XEX grew to 16616 bytes, actors=true, draw took 550315 cycles (limit 540000)
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace
test standalone_selected_practice_frames ... FAILED

failures:

failures:
    standalone_selected_practice_frames

test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 22 filtered out; finished in 2.31s
```

## Goal/O3/robot-standalone/vm.log

```text

running 1 test
actors=false xex=16616 play=185874 draw=120186 peak=6766
mr-robot,false,MACHINE.Paint,312,57304
mr-robot,false,PLAY.TakeItem,246,45312
mr-robot,false,MACHINE.TrackEnemies,305,32576
mr-robot,false,PLAY.PlayTick,516,27429
mr-robot,false,ACTION.RUNTIME.RESIDENT::SetBlock,35,19904
mr-robot,false,PLAY.Walk,292,14432
mr-robot,false,PLAY.Support,74,13376
mr-robot,false,ARTWORK.Player,374,12544
mr-robot,false,ROOM.TileAt,40,8704
mr-robot,false,PLAY.Contact,137,8672
mr-robot,false,AUDIO.Movement,279,6336
mr-robot,false,MACHINE.StatusLine,194,6289
mr-robot,false,MACHINE.Number,127,5060
mr-robot,false,PLAY.MoveEnemy,844,4800
mr-robot,false,MACHINE.Present,155,4509
mr-robot,false,PLAY.MoveAcross,124,4384
mr-robot,false,AUDIO.Footstep,52,3824
mr-robot,false,PLAY.Resolve,344,3469
mr-robot,false,AUDIO.Update,46,3328
mr-robot,false,AUDIO.Shield,121,3072
mr-robot,false,PLAY.Ladder,18,2560
mr-robot,false,MAIN.Main,255,2240
mr-robot,false,PLAY.TryClimb,188,2048
mr-robot,false,AUDIO.Bombs,93,1984
mr-robot,false,AUDIO.Pause,21,1920
mr-robot,false,PLAY.ClearEvents,18,1792
mr-robot,false,ROOM.Clean,17,1216
mr-robot,false,PLAY.Horizontal,37,1056
mr-robot,false,AUDIO.Jump,76,896
mr-robot,false,PLAY.Magnet,73,832
mr-robot,false,PLAY.StartWalking,6,768
mr-robot,false,PLAY.Fuses,102,768
mr-robot,false,ACTION.RUNTIME.RESIDENT::MoveBlock,39,752
mr-robot,false,ROOM.Change,62,744
mr-robot,false,PLAY.Credit,138,616
mr-robot,false,ROOM.Mark,56,352
mr-robot,false,ARTWORK.Animate,3,192
actors=true xex=16616 play=231066 draw=550315 peak=13566
mr-robot,true,MACHINE.Paint,312,93784
mr-robot,true,MACHINE.Compose,492,93086
mr-robot,true,MACHINE.DrawRow,377,68744
mr-robot,true,MACHINE.PublishSlot,71,48704
mr-robot,true,MACHINE.TrackEnemies,305,48208
mr-robot,true,PLAY.MoveEnemy,844,46728
mr-robot,true,PLAY.TakeItem,246,45312
mr-robot,true,ACTION.RUNTIME.RESIDENT::MoveBlock,39,42984
mr-robot,true,MACHINE.DrawEnemy,189,42816
mr-robot,true,MACHINE.Present,155,32928
mr-robot,true,PLAY.PlayTick,516,27429
mr-robot,true,ACTION.RUNTIME.RESIDENT::SetBlock,35,19904
mr-robot,true,MACHINE.Missile,353,15552
mr-robot,true,PLAY.Walk,292,14432
mr-robot,true,PLAY.Support,74,13376
mr-robot,true,ARTWORK.Player,374,12544
mr-robot,true,ROOM.TileAt,40,11968
mr-robot,true,ACTION.RUNTIME.SYSLIB::MultI,53,11312
mr-robot,true,PLAY.Contact,137,8672
mr-robot,true,ARTWORK.Mask,86,8256
mr-robot,true,ROOM.Mark,56,8000
mr-robot,true,AUDIO.Movement,279,6336
mr-robot,true,MACHINE.StatusLine,194,6289
mr-robot,true,MACHINE.Footprint,64,6000
mr-robot,true,MACHINE.Number,127,5060
mr-robot,true,PLAY.MoveAcross,124,4384
mr-robot,true,AUDIO.Footstep,52,3824
mr-robot,true,PLAY.Resolve,344,3469
mr-robot,true,AUDIO.Update,46,3328
mr-robot,true,AUDIO.Shield,121,3072
mr-robot,true,PLAY.Ladder,18,2560
mr-robot,true,ACTION.RUNTIME.SYSLIB::MultB,34,2496
mr-robot,true,MAIN.Main,255,2240
mr-robot,true,PLAY.TryClimb,188,2048
mr-robot,true,AUDIO.Bombs,93,1984
mr-robot,true,ACTION.RUNTIME.SYSLIB::SMOps,36,1984
mr-robot,true,AUDIO.Pause,21,1920
mr-robot,true,PLAY.ClearEvents,18,1792
mr-robot,true,ROOM.Clean,17,1216
mr-robot,true,PLAY.Horizontal,37,1056
mr-robot,true,AUDIO.Jump,76,896
mr-robot,true,PLAY.Magnet,73,832
mr-robot,true,PLAY.Fuses,102,768
mr-robot,true,PLAY.StartWalking,6,768
mr-robot,true,ROOM.Change,62,744
mr-robot,true,PLAY.Credit,138,616
mr-robot,true,ACTION.RUNTIME.SYSLIB::SetSign,4,384
mr-robot,true,ACTION.RUNTIME.SYSLIB::SS1,17,384
mr-robot,true,ARTWORK.Animate,3,192

thread 'standalone_selected_practice_frames' (757419) panicked at tools/vm-runtime-tests/tests/mr_robot.rs:846:5:
practice XEX grew to 16616 bytes, actors=true, draw took 550315 cycles (limit 540000)
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace
test standalone_selected_practice_frames ... FAILED

failures:

failures:
    standalone_selected_practice_frames

test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 22 filtered out; finished in 2.31s
```
