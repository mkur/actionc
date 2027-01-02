"""Generate the six sampled paths for unlimited-bobs-vbxe.act."""

import argparse
from bisect import bisect_left
from math import asin, cos, pi, sin, sqrt
from pathlib import Path

LANES = 16
KEYS = 64
SAMPLES = 1024
OUTPUT = Path(__file__).with_name("unlimited-bobs-vbxe-tracks.inc")


def heartbeat(lane, t):
    # Nest the outlines, shifting the cleft slightly on the inner rings.
    r = 0.265 + 0.735 * lane / 15
    x = sin(t) ** 3
    y = (-13 * cos(t) + 5 * cos(2*t) + 2 * cos(3*t) + cos(4*t)) / 16
    return r * x, r * y - 0.07 * (r - 1)


def square_spiral(lane, t):
    # Rotate the smaller squares farther inward.
    size = lane / 15
    turn = 1.3 * (1 - size)
    angle = (t - turn + pi/4) % (pi/2) - pi/4
    radius = cos(pi/4) / cos(angle)
    scale = 0.18 + size * (1 - 0.18)
    return radius * cos(t) * scale, radius * sin(t) * scale


def trefoil(lane, t):
    r = 1 + 0.78 * (lane / 15 - 0.5)
    return r * (sin(t) + 2 * sin(2*t)), r * (cos(t) - 2 * cos(2*t))


def saturn(lane, t):
    tilt, radius, aspect = 0.36, 0.585, 0.365
    if lane < 12:
        latitude = (lane - 5.5) / 6 * pi/2
        x = radius * cos(latitude) * cos(t)
        y = radius * (sin(latitude) + aspect * cos(latitude) * sin(t))
    else:
        # Reverse at the limb so the far half of the ring stays behind the planet.
        r = 0.76 + (lane - 12) * 0.08
        limit = asin(min(1, sqrt(1 - radius*radius/(r*r)) / sqrt(1 - aspect*aspect)))
        arc = t / pi if t < pi else 2 - t / pi
        angle = -limit + (pi + 2 * limit) * arc
        x, y = r * cos(angle), r * aspect * sin(angle)
    return x * cos(tilt) + y * sin(tilt), -x * sin(tilt) + y * cos(tilt)


def circuit_cube(lane, t):
    # Six rings on top and five on each side. Each follows a square on
    # a face of the cube. Inset squares turn slightly toward the center.
    level, face = divmod(lane, 3)
    r = 0.2 + 0.8 * level / (5 if face == 0 else 4)
    turn = 0.23 * (1 - r)
    scale = r / (max(abs(cos(t)), abs(sin(t))) * (cos(turn) + sin(turn)))
    u, v = scale * cos(t + turn), scale * sin(t + turn)
    x, y, z = ((u, -1, v), (-1, u, v), (u, v, 1))[face]

    # Project all three faces with one camera to keep the shared edges aligned.
    yaw, tilt, roll = 0.69, 0.66, 0.23
    horizontal = x * cos(yaw) + z * sin(yaw)
    depth = z * cos(yaw) - x * sin(yaw)
    vertical = y * cos(tilt) + depth * sin(tilt)
    perspective = 1 - 0.14 * (depth * cos(tilt) - y * sin(tilt))
    return ((horizontal * cos(roll) - vertical * sin(roll)) / perspective,
            (horizontal * sin(roll) + vertical * cos(roll)) / perspective)


def mobius(lane, t):
    # A half twist swaps edges after one turn. Two turns close the track.
    width = 0.56 * (lane + 0.5) / LANES
    twist = t + pi/3
    radius = 1 + width * cos(twist)
    height = width * sin(twist)
    tilt = 0.49
    return (radius * cos(2*t),
            radius * sin(2*t) * sin(tilt) + height * cos(tilt))


# The second field offsets adjacent lanes by this many keyframes.
SCENES = [
    (heartbeat, 3), (square_spiral, 2), (trefoil, 3),
    (saturn, 2), (circuit_cube, 5), (mobius, 3),
]


def segment_length(dx, dy):
    # Keep the original scaled calculation. Different versions of math.hypot
    # can put the halfway point of a symmetric path on adjacent samples.
    short, long = sorted((abs(dx), abs(dy)))
    if long == 0:
        return 0.0
    ratio = short / long
    return long * sqrt(1 + ratio * ratio)


def sample(shape, lane, stagger):
    # Space the points by distance so the bobs keep moving around tight bends.
    # Weight x by the approximate aspect ratio of the wide playfield.
    points = [shape(lane, 2*pi*j/SAMPLES) for j in range(SAMPLES+1)]
    distance = [0.0]
    for (x0, y0), (x1, y1) in zip(points, points[1:]):
        distance.append(distance[-1] + segment_length(1.44 * (x0 - x1), y0 - y1))
    keys = [points[bisect_left(distance, distance[-1]*k/KEYS)] for k in range(KEYS)]
    start = (stagger * lane) % KEYS
    return keys[start:] + keys[:start]


def pack_scene(shape, stagger):
    lanes = [sample(shape, lane, stagger) for lane in range(LANES)]
    # Share the scale across every lane. The Atari expands it for PAL or NTSC.
    low = [min(p[axis] for track in lanes for p in track) for axis in (0, 1)]
    high = [max(p[axis] for track in lanes for p in track) for axis in (0, 1)]
    keys = []
    for k in range(KEYS):
        row = []
        for axis in (0, 1):
            for track in lanes:
                row.append(round(255 * (track[k][axis] - low[axis]) / (high[axis] - low[axis])))
        keys.append(row)

    steps = []
    for start, end in zip(keys, keys[1:] + keys[:1]):
        step = [b - a for a, b in zip(start, end)]
        if not all(-128 <= d < 128 for d in step):
            raise ValueError(f"{shape.__name__} has a step outside the signed byte range")
        steps.extend(step)
    return keys[0], steps


def array(name, values):
    width = 2 * LANES
    rows = ["  " + " ".join(f"${v & 255:02X}" for v in values[i:i+width])
            for i in range(0, len(values), width)]
    return f"BYTE ARRAY {name}({len(values)})=[\n" + "\n".join(rows) + "]\n"


def generate():
    origins, steps = [], []
    for shape, stagger in SCENES:
        start, moves = pack_scene(shape, stagger)
        origins.extend(start)
        steps.extend(moves)
    return ("; Generated by make_bobs_tracks.py. Each row holds 16 x and 16 y values.\n"
            + array("origins", origins) + "\n" + array("steps", steps))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true", help=f"compare tables with {OUTPUT.name}")
    args = parser.parse_args()
    source = generate()
    if args.check:
        if OUTPUT.read_text(encoding="ascii") != source:
            raise SystemExit(f"{OUTPUT.name} differs from the generated tables")
    else:
        OUTPUT.write_bytes(source.encode("ascii"))
    print(f"{len(SCENES)} scenes, {2 * LANES * (KEYS+1)} bytes per scene")
