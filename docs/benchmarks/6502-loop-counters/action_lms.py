"""Generate the Plasma timing input without changing the shipped demo."""
from pathlib import Path
import sys

KERNEL = """PROC ApplyWaveAction()
  BYTE POINTER lms
  BYTE row,pixels

  lms=DISPLAY_LIST_A_BASE+(inactiveDList AND DLIST_SIZE)+TOP_BLANK_ROWS
  FOR row=0 TO WAVE_LAST_INDEX DO
    pixels=wave(row) RSH 2
    IF pixels AND 1 THEN
      lms(2)=RAMP_B_BASE RSH 8
    ELSE
      lms(2)=RAMP_A_BASE RSH 8
    FI
    lms(1)=pixels RSH 1
    lms==+LMS_INSTRUCTION_SIZE
  OD
RETURN


"""


def instrument(text):
    text = text.replace("\r\n", "\n")
    if "PROC ApplyWaveAction()" in text:
        edits = [("CONST BYTE ACTION_LMS=0", "CONST BYTE ACTION_LMS=1")]
    else:
        edits = [
            ("; Effect geometry", "CONST BYTE ACTION_LMS=1\n\n; Effect geometry"),
            ("PROC QueueDList()", KERNEL + "PROC QueueDList()"),
            ("    ApplyWave()\n", "    IF ACTION_LMS THEN\n      ApplyWaveAction()\n"
             "    ELSE\n      ApplyWave()\n    FI\n"),
        ]
    for marker, replacement in edits:
        if text.count(marker) != 1:
            raise ValueError(f"expected exactly one {marker!r}")
        text = text.replace(marker, replacement)
    return text


if __name__ == "__main__":
    source = Path(__file__).resolve().parents[3] / "samples/demoscene/plasma.act"
    Path(sys.argv[1]).write_text(instrument(source.read_bytes().decode()))
