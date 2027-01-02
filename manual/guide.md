# A reader’s guide

The compiler package includes the program from the cover. Open
[`hello.act`](../samples/hello-world.act) in a plain text editor or type
these three lines and save them under that name.

### **First program.** Hello, world!

```action
PROC Main()
  PrintE("Hello, world!")
RETURN
```

```output
Hello, world!
```

## Run it on your Atari

[Chapter 2](contents.md#2-installing-and-using-the-compiler) shows how
to download the compiler. Open a terminal in the extracted folder and
use the command for your computer.

| Terminal | Compile the program |
| --- | --- |
| Windows PowerShell | `.\actionc.exe --wait-for-key hello.act` |
| macOS or Linux | `./actionc --wait-for-key hello.act` |

Load `hello.xex` on your Atari or in an emulator. You should see
`Hello, world!`. The `--wait-for-key` option keeps the greeting on
screen without printing a prompt. Press SPACE to return to DOS.

## Change the greeting

`PROC Main()` begins the procedure the Atari runs. The line between
`PROC` and `RETURN` does the work. `PrintE` prints the text inside
the quotation marks. The E stands for “end of line.”

Change `world` to your name, keeping the quotation marks. Save
`hello.act`, compile it again and run the new `hello.xex`.

Now replace the middle line with these two lines.

```text
  Print("Hello, ")
  PrintE("Jo!")
```

`Print` leaves the cursor just after the space. `PrintE` picks up
there. The two calls together give you `Hello, Jo!` on one line.
Try leaving out the space after the comma. Then put it back and
change the first `Print` to `PrintE`. Where does the name appear now?

In [Chapter 3](contents.md#3-reading-a-name-from-the-keyboard) you’ll
have the Atari ask for a name each time the program runs.

## Finding a rule

[Part II](contents.md#part-ii-the-core-language) is the language reference.
Each chapter gives the rule, a program and its output.
[Part III](advanced.md) covers advanced types, [error handling](chapters/18-errors.md)
and programs in several files.
[Chapter 27](chapters/27-machine-code.md) follows a call into 6502 code.
[Appendix F](action-36.md) connects the original cartridge manual’s
language chapters to this book.

> **Build settings.** The examples use the standalone runtime.
> Use `--runtime cart` for the Action! cartridge.
