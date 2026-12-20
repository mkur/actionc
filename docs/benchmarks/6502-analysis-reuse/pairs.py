"""Time prebuilt reference and reuse drivers against the same saved images."""
import json
import os
import re
import statistics
import subprocess
import sys


def run(binary, images, case):
    # Include the complete process in peak RSS. The compiler interval printed
    # by the driver excludes reading and checking the expected image.
    darwin = sys.platform == "darwin"
    result = subprocess.run(
        ["/usr/bin/time", "-l" if darwin else "-v",
         binary, images, "D", case, "cart", "time"],
        capture_output=True, text=True, check=True, env={**os.environ, "LC_ALL": "C"},
    )
    pattern = (r"(\d+)\s+maximum resident set size" if darwin else
               r"Maximum resident set size \(kbytes\):\s*(\d+)")
    rss = int(re.search(pattern, result.stderr).group(1))
    return dict(seconds=float(result.stdout), peak_bytes=rss if darwin else rss * 1024)


def pairs(before, after, images, case):
    compilers = dict(reference=before, reuse=after)
    for binary in compilers.values():
        run(binary, images, case)
    samples = []
    for order in ["reference reuse", "reuse reference"] * 2:
        sample = {name: run(compilers[name], images, case) for name in order.split()}
        sample["saved_seconds"] = round(sample["reference"]["seconds"] - sample["reuse"]["seconds"], 6)
        print(case, sample, file=sys.stderr, flush=True)
        samples.append(sample)
    medians = {
        name: round(statistics.median(row[name]["seconds"] for row in samples), 6)
        for name in compilers
    }
    return dict(samples=samples, median_seconds=medians)


if __name__ == "__main__":
    reference, reuse, images, *cases = sys.argv[1:]
    print(json.dumps({case: pairs(reference, reuse, images, case) for case in cases}, indent=2))
