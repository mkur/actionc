# A reader’s guide

Here’s the program from the cover. Type these three lines into a text
editor and save them as `hello.act`. You can also save a copy of
[the sample](../samples/hello-world.act) under that name.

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

If you still need to install `actionc`, start with
[Chapter 2](contents.md#2-installing-and-using-the-compiler).
Otherwise, open a terminal in the directory containing `hello.act`
and compile it.

```sh
actionc --mode optimized --runtime standalone --wait-for-key hello.act
```

Load `hello.xex` on your Atari or in an emulator. The Atari prints
`Hello, world!` and waits. Press SPACE to return to DOS.

DOS may clear the screen as soon as a program finishes. Use
`--wait-for-key` with the examples in this book so you have time
to read the answer. The pause adds no text to the screen.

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
[Part III](advanced.md) covers advanced types and programs in several files.
[Chapter 26](chapters/26-machine-code.md) follows a call into 6502 code.
[Appendix F](action-36.md) connects the original cartridge manual’s
language chapters to this book.

> **Build setting.** Use `--mode optimized` for the examples throughout
> this book. This selects the modern language on the classic Atari backend.
> The default command without a mode selects compatibility. The choice of
> cartridge or standalone runtime is separate.
