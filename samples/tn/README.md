# TOMS Navigator

TOMS Navigator (TN) is a two-panel file manager for Atari XL/XE computers
running **MyDOS**. Open a directory on each side, select files in one panel
and copy them to the other.

**[Download ATR](https://github.com/mkur/actionc/releases/download/nightly/toms-navigator.atr)** · [Source code](modern/TN.ACT) · [Build and run](#build-from-source)

![TN showing the boot disk on D1 and a RAM disk with 499 free sectors on D8](../../docs/images/toms-navigator.png)

## Start TN

1. Mount the disk image `toms-navigator.atr` as drive `D1:`.
2. Boot your XL/XE with BASIC disabled. If the emulator is already running,
   use **Cold Start** after mounting the disk.
3. MyDOS starts TN automatically. When the two panels appear, you’re ready.

Choose **130XE (128 KB)** in your emulator to try the RAM disk. MyDOS 4.53/3
runs [RAMDISK.AR0](ramdisk.act) first, then [TN.AR1](modern/TN.ACT).
The left panel shows the boot disk on `D1:`. The right panel shows `D8:`
with 499 free sectors on a fresh RAM disk. On a **64 KB XL**, both
panels open on `D1:`.

The RAM disk uses 64 KB of extended memory. Setup keeps an existing
MyDOS volume of this size and formats the banks otherwise. **Copy anything
you want to keep to a real disk or disk image before powering off.**

**Already running MyDOS?** [Download the XEX](https://github.com/mkur/actionc/releases/download/nightly/toms-navigator.xex)
and save it as `TN.XEX` on your own disk. At the MyDOS menu, press **L**
(Load Memory), type `TN.XEX` and press **Return**. The XEX uses your
existing drive setup. It skips RAM disk initialization.

## Try the two panels

Press `=` to move down one file. Press **Tab** to switch panels, then
**Tab** again. Your selection is still there. Press `-` to move back up.
The top left of the screen shows the active drive.

| Atari key | Action |
|---|---|
| `-` / `=` or up / down | Move to the previous or next entry |
| `Tab` | Switch panels |
| `1` to `9` | Choose a drive for the active panel |
| `Return` | Enter a directory or run the selected program |
| `Esc` | Go up one directory or cancel a menu |
| `V` | View a text file. Press any key at the end to return |
| `Space` | Mark or unmark a file and advance to the next one |
| `C` | Copy marked files to the other panel, or the highlighted file if none are marked |
| `Q` | Open the quit prompt. Press `Y` to confirm or `Esc` to stay |

### Copy your first file

On a 130XE, use the empty `D8:` in the right panel. If both panels show
`D1:`, mount a spare, writable disk in `D2:`. Press **Tab**, **2**, then
**Tab** again to set the right panel to `D2:` and return to the left.

1. In the left panel, press `=` until `TN.AR1` is highlighted.
2. Check that the right panel shows a different drive with free space
   and no file named `TN.AR1`. **Copy starts immediately.**
3. Press **C**. You should see `TN.AR1` on both sides and fewer free
   sectors on the right.

## Build from source

Download the [source tree](https://github.com/mkur/actionc) with **Code → Download ZIP**
and extract it. With [actionc](../../README.md#download) on your path,
run this command from the folder containing `samples` to build TN for
your own MyDOS disk.

```sh
actionc -o TN.XEX samples/tn/modern/TN.ACT
```

To build the bootable disk with RAM disk setup, you also need Cargo
from the Rust toolchain. Run these commands from the same directory.

```sh
mkdir -p build/tn
actionc -Os -o build/tn/RAMDISK.AR0 samples/tn/ramdisk.act
actionc -o build/tn/TN.AR1 samples/tn/modern/TN.ACT
cargo run --locked --manifest-path crates/atrcopy-rs/Cargo.toml --bin atrcopy-rs -- \
  atr/mydos.atr add -o build/tn/toms-navigator.atr build/tn/RAMDISK.AR0 build/tn/TN.AR1
```

Mount `build/tn/toms-navigator.atr` as `D1:` and [boot it](#start-tn).

The [MyDOS notice](../../atr/MYDOS-NOTICE.md) describes the disk and its
[source archive](../../atr/source/README.md). Both are in the
[demo ZIP](https://github.com/mkur/actionc/releases/download/nightly/actionc-demos.zip).

## Read the code

Follow a **Tab** press in [TN.ACT](modern/TN.ACT). The keyboard loop in
`Handle` calls `SwapWin`. Then `SetWin` saves one `PanelState`
[record](../../manual/chapters/11-records.md) and restores the other.
That’s how each panel remembers its drive, directory and selection.

[LIB.ACT](modern/LIB.ACT) handles keyboard input, windows and menus.
[TNDBG.ACT](modern/TNDBG.ACT) adds a debug screen on **G**.
The [development notes](DEVELOPMENT.md) cover the original sources,
memory layout, compiler measurements and tests.
