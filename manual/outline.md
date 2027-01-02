# Part IV. Programming the Atari

Chapters 21–26 are planned. [Chapter 27](chapters/27-machine-code.md)
is ready to read. It follows a call from Action! into 6502 code.

## 21. The Atari memory model

Locate code, data, screen memory and system variables. Plan around ROM,
reserved memory and the [selected runtime](../docs/tutorials/MODULES.md).
Read the addresses in a listing.

## 22. Text, ATASCII and screen codes

Distinguish a character sent to the editor from a byte written to the
display. Build strings with [named escapes](../docs/ATASCII_ESCAPES.md)
and lay out a screen buffer.

## 23. Graphics and color

Choose a graphics mode, set a palette and draw points and lines.
Move from a [plotted landscape](../samples/graphics/landscape.act)
to the packed pixels of a bitmap.

## 24. Sound and input

Choose a POKEY voice, change pitch and volume and silence the channels.
Read a stick, trigger or paddle. Compare a buffered keypress with a
[held key](../samples/reaction/lander.act).

## 25. Files, devices and CIO

Open a channel, select an access mode, transfer characters or numbers
and close the file. [Check for end of file](chapters/18-errors.md#reading-a-score-with-cio)
and handle device errors. See the [system interfaces](../embedded/modules/sys.act).

## 26. Registers and interrupts

Access hardware with VOLATILE declarations and
[qualified register names](../samples/modules/rainbow.act).
Work with shadow registers, vertical blank and display list interrupts.

[**27. Machine code and inline assembly**](chapters/27-machine-code.md)\
Read a code block and trace the bytes passed to a 6502 routine.
