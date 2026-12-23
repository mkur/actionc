"""Create the Action! timing input from the committed assembly-default demo."""
from pathlib import Path
import sys

KERNEL = """PROC CompositeBobAction()
  BYTE POINTER dest
  BYTE row,col,index,mask,pixel

  ; Use the same page limits as the assembly version.
  IF bobDestination<(BOB_FIRST_PAGE LSH 8) OR
     bobDestination>=(BOB_PAST_LAST_PAGE LSH 8) THEN RETURN FI

  ; The sprite bytes are packed. Only the screen has a gap between rows.
  dest=bobDestination
  index=bobSpriteIndex
  FOR row=1 TO BOB_HEIGHT DO
    FOR col=0 TO BOB_WIDTH_BYTES-1 DO
      mask=shiftedMasks(index)
      pixel=shiftedPixels(index)
      dest(col)=(dest(col) AND mask) OR pixel
      index==+1
    OD
    dest==+SCREEN_BYTES
  OD
RETURN


"""


def instrument(text):
    text = text.replace("\r\n", "\n")
    if "PROC CompositeBobAction()" in text:
        if "CONST BYTE ACTION_COMPOSITOR=0" not in text:
            raise ValueError("expected the assembly default")
        return text.replace("CONST BYTE ACTION_COMPOSITOR=0", "CONST BYTE ACTION_COMPOSITOR=1")
    for marker, replacement in [
        ("CONST BYTE SCREEN_BYTES=", "CONST BYTE ACTION_COMPOSITOR=1\n\nCONST BYTE SCREEN_BYTES="),
        ("PROC StampBob(", KERNEL + "PROC StampBob("),
        ("  CompositeBob()\n", "  IF ACTION_COMPOSITOR THEN\n    CompositeBobAction()\n  ELSE\n    CompositeBob()\n  FI\n"),
    ]:
        if text.count(marker) != 1:
            raise ValueError(f"expected exactly one {marker!r}")
        text = text.replace(marker, replacement)
    return text


if __name__ == "__main__":
    source = Path(__file__).resolve().parents[3] / "samples/demoscene/unlimited-bobs.act"
    Path(sys.argv[1]).write_text(instrument(source.read_bytes().decode()))
