"""Generate two independent source controls in a fresh directory."""

import argparse
from pathlib import Path
import shutil


def generate(source, output, shared):
    shutil.copytree(source, output)
    for name, signature, end in [
        ("room.act", "BYTE FUNC Known(BYTE code)", "; position is the offset"),
        ("play.act", "BYTE FUNC Ladder(Cell tile)", "PROC Climb()"),
    ]:
        path = output / name
        text = path.read_text().replace("\r\n", "\n")
        start = text.index(signature)
        stop = text.index(end, start)
        body = text[start:stop]
        expr = body[body.index("RETURN(") + len("RETURN("):body.rindex(")")]
        if shared:
            control = f"  IF {expr} THEN RETURN(1) FI\nRETURN(0)"
        else:
            # Both expressions have OR only at the outermost level.
            terms = [term.strip() for term in expr.split(" OR")]
            last = "0" if name == "room.act" else terms.pop()
            control = "".join(f"  IF {term} THEN RETURN(1) FI\n" for term in terms)
            control += f"RETURN({last})"
        path.write_text(text[:start] + signature + "\n" + control + "\n\n" + text[stop:])


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    parser.add_argument("--source", type=Path, default=Path("samples/mr-robot"))
    args = parser.parse_args()
    generate(args.source, args.output / "early", False)
    generate(args.source, args.output / "shared", True)
