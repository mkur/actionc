# TOMS Navigator

TOMS Navigator (TN) is a two-panel file manager for Atari XL/XE computers
running **MyDOS**. Open a directory on each side, select files in one panel
and copy them to the other.

**[Download ATR](https://github.com/mkur/actionc/releases/download/nightly/toms-navigator.atr)** · [Source code](modern/TN.ACT) · [Build and run](#build-from-source)

![TN 1.25 showing the files on drive D1 on the left and an empty D8 on the right](../../docs/images/toms-navigator.png)

## Start TN

1. Mount the disk image `toms-navigator.atr` as drive `D1:`.
2. Boot your XL/XE with BASIC disabled. If the emulator is already running,
   use **Cold Start** after mounting the disk.
3. MyDOS starts TN automatically. When the two panels appear, you’re ready.

The disk includes MyDOS 4.53/3 and TN. The file named `PROGRAM.AR0`
in the left panel is TN itself. MyDOS runs it each time you boot the disk.

**Already running MyDOS?** [Download the XEX](https://github.com/mkur/actionc/releases/download/nightly/toms-navigator.xex)
and save it as `TN.XEX` on your own disk. At the MyDOS menu, press **L**
(Load Memory), type `TN.XEX` and press **Return**.

## Try the two panels

Press `=` to move down one file. Press **Tab** to switch panels, then
**Tab** again. Your selection is still there. Press `-` to move back up.
The top left of the screen shows the active drive.

In the screenshot, `D8:` is a RAM disk with zero free sectors. **Avoid
copying to that drive.** On a 64 KB XL this can crash TN.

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

Use a spare, writable disk in `D2:` with enough free space and no file
of the same name. Start with no files marked. **Copy starts immediately**
and can overwrite files.

1. From the left panel, press **Tab**, then **2**. Check that the right
   panel now shows `D2:`.
2. Press **Tab** to return to `D1:`. Use `=` to highlight `PROGRAM.AR0`
   (or `TN.XEX` if you used your own disk).
3. Press **C**. When the copy finishes, the file appears on both sides.

## Build from source

Get the [actionc sources](https://github.com/mkur/actionc) with **Code → Download ZIP**
and extract them. Install [actionc-run](../../docs/ACTIONC_RUN.md) and
Atari800 or Altirra. With `actionc-run` on your path, run this command
in the folder that contains `samples`.

```sh
actionc-run samples/tn/modern/TN.ACT
```

The runner builds TN and boots a temporary MyDOS disk. To save the
same kind of bootable disk as the nightly download, run

```sh
actionc-run --no-run --out-atr toms-navigator.atr samples/tn/modern/TN.ACT
```

To build just the executable, use `actionc -o TN.XEX samples/tn/modern/TN.ACT`.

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
