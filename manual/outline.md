# Part IV. Programming the Atari

## 20. The Atari memory model

Locate code, data, screen memory and system variables. Plan around ROM,
reserved memory and the [selected runtime](../docs/tutorials/MODULES.md).
Read the addresses in a listing.

## 21. Text, ATASCII and screen codes

Distinguish a character sent to the editor from a byte written to the
display. Build strings with [named escapes](../docs/ATASCII_ESCAPES.md)
and lay out a screen buffer.

## 22. Graphics and color

Choose a graphics mode, set a palette and draw points and lines.
Move from a [plotted landscape](../samples/graphics/landscape.act)
to the packed pixels of a bitmap.

## 23. Sound and input

Choose a POKEY voice, change pitch and volume and silence the channels.
Read a stick, trigger or paddle. Compare a buffered keypress with a
[held key](../samples/reaction/lander.act).

## 24. Files, devices and CIO

Open a channel, select an access mode, transfer characters or numbers
and close the file. [Check for end of file](reference.md#reading-a-score-with-cio)
and handle device errors. See the [system interfaces](../embedded/modules/sys.act).

## 25. Registers and interrupts

Access hardware with VOLATILE declarations and
[qualified register names](../samples/modules/rainbow.act).
Work with shadow registers, vertical blank and display list interrupts.

Continue with [26. Machine code and inline assembly](chapters/26-machine-code.md)
to read a code block and trace the bytes passed to a 6502 routine.
