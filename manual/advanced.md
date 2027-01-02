# Part III. Advanced types and modules

How do you move a ship one and a half pixels per frame when the
screen can show it only at whole pixels? Keep the exact position
in the program and work out where to draw it just before each frame.
Chapter 13 shows how much you can do with two bytes.

## Numbers and tables

[**13. Real and fixed-point numbers**](chapters/13-numbers.md)\
Average three scores, round the result and
[move a ship](chapters/13-numbers.md#keeping-a-fraction-of-a-pixel)
without losing a fraction of a pixel.

[**14. Rectangular and embedded arrays**](chapters/14-arrays.md)\
Count the enemies in each row and find the first target.
[Store initials with a high score](chapters/14-arrays.md#putting-the-initials-inside-a-record).

## Choosing a type

[**15. Unions and storage views**](chapters/15-unions.md)\
Read two bytes as one score. [Restore a saved game](chapters/15-unions.md#saving-the-whole-union)
and see [when to choose a union](chapters/15-unions.md#choosing-a-view).

[**16. Variants and pattern matching**](chapters/16-variants.md)\
Move the ship, fire and [read key commands](chapters/16-variants.md#trying-the-most-specific-case-first).
Find a horizontal move in [a replay](chapters/16-variants.md#matching-a-value-inside-another-value).

[**17. Generic types and routines**](chapters/17-generics.md)\
[Find a slot and a score](chapters/17-generics.md#one-definition-for-two-searches)
with one variant definition. Search a [partly loaded table](chapters/17-generics.md#combining-two-questions)
and [use one routine for two stacks](chapters/17-generics.md#choosing-a-capacity).

[**18. Error handling**](chapters/18-errors.md)\
Check both keys before moving the ship. [Follow a missing byte](chapters/18-errors.md#following-the-missing-byte)
from a failed read to the routine that reports it.

## Programs in several files

[**19. Modules and imports**](chapters/19-modules.md)\
Give the score printer its own module. Let two games
[share one copy](chapters/19-modules.md#finding-a-module-on-disk).

[**20. Interfaces and initialization**](chapters/20-interfaces.md)\
Keep the high score and decide [what to reset](chapters/20-interfaces.md#once-per-session-or-once-per-game)
when a new player takes a turn.

> **Building the examples.** Use `actionc --wait-for-key`.
> In the last two chapters, each `; File` comment starts a new file.
> Save the files in the directories shown and compile `main.act`.
> Each numbered listing is a separate program.
