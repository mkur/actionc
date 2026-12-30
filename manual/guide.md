# A reader’s guide

You have cleared level 3 of a game on your Atari. How many bonus points
did you earn? In **modern Action!** you can write the rule for the
bonus right where you give it a name.

### **First program.** A level bonus

```action
MODULE ARCADE
USE SYS

PROC Main()
  LET level=3
  LET bonus=IF level>=3 THEN 50 ELSE 10 FI
  SYS.Print("BONUS ")
  SYS.PrintBE(bonus)
RETURN

ENDMODULE
```

```output
BONUS 50
```

Save the program as `arcade.act`. With `actionc` installed, compile it
from the directory containing the file.

```sh
actionc --mode optimized arcade.act
```

Run `arcade.xex` on the Atari or in an emulator. Now change `level` to 2
and build again. This time the second `LET` gives `bonus` the value 10.

## Reading the program

`MODULE` names the program. `USE SYS` gives access to the system library.
Execution starts in `Main`. Each `LET` names a value. The `IF` expression
chooses one of two amounts. The first call writes a word and a space.
`PrintBE` writes a byte as a decimal number and ends the line.

## Finding a rule

[Part II](contents.md#part-ii-the-core-language) is the language reference.
Each chapter gives the rule, a program and its output. For example, look up
[selection](chapters/07-control.md#selecting-with-case) to give each level a
different award. [Part III](outline.md) takes the same ideas into larger
types and projects. The remaining chapters and appendices are outlined
with links to examples and reference material.

> **Build setting.** Use `--mode optimized` for the examples throughout
> this book. This selects the modern language on the classic Atari backend.
> Omitting the mode selects compatibility. All Atari modes build standalone
> programs by default. Use `--runtime cart` for the Action! cartridge.
