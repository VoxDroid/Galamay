"""Draw the Galamay UI glyphs as Blender Bezier curves, one collection per glyph.

Build or rebuild galamay-icons.blend from this file:

    blender -b --factory-startup --python design/icons/author_icons.py -- design/icons/galamay-icons.blend

Coordinates are the 24-unit glyph grid with y pointing down, as in SVG. Each
curve object carries how it is inked, which export_icons.py reads:
  w0, w1   open stroke, width at its root and at its tip (the arm's taper)
  w        closed curve inked as a line of constant width
  fill     closed curve filled solid; hole=1 cuts it out of the fill beneath
A collection "<name>" is the 24 px drawing and "<name>-16" the 16 px drawing.

The 16 px drawings are the same pictures redrawn for the pixel grid: every
corner and line centre snaps to whole pixels (1.5 units), lines are 2 px, and
small parts are left out.

Shared hand, used with restraint:
- open strokes taper from a heavier root to a finer round tip, like the arm;
- containers have one tight corner, top left, where things are held (the
  same "root corner" as the cards in the UI); the other corners are soft;
- dots are suckers (list bullets, slider knobs, link ends);
- only the glyphs about coming back (undo, undone) and the page corner
  (file) use the arm's curl.
"""
import math
import os
import sys

import bpy

S = {}  # drawing context: grid, line, root, tip, small


def size(px):
    if px == 24:
        S.update(grid=1.0, line=2.0, root=2.7, tip=1.6, small=False)
    else:
        S.update(grid=1.5, line=3.0, root=3.3, tip=2.2, small=True)


def sn(v):
    g = S["grid"]
    return round(v / g) * g


def snp(p):
    return (sn(p[0]), sn(p[1]))


# ---------------------------------------------------------------- path builder
def lerp(a, b, t):
    return (a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t)


class Path:
    """Cubic segments [(p0, c1, c2, p1)] in glyph units. Line ends snap to the grid."""

    def __init__(self, x, y, snap=True):
        self.segs, self.cur = [], (snp((x, y)) if snap else (x, y))

    def L(self, x, y, snap=True):
        a, b = self.cur, (snp((x, y)) if snap else (x, y))
        self.segs.append((a, lerp(a, b, 1 / 3), lerp(a, b, 2 / 3), b))
        self.cur = b
        return self

    def C(self, x1, y1, x2, y2, x, y):
        self.segs.append((self.cur, (x1, y1), (x2, y2), (x, y)))
        self.cur = (x, y)
        return self

    def Q(self, x1, y1, x, y):
        a = self.cur
        c1 = (a[0] + 2 / 3 * (x1 - a[0]), a[1] + 2 / 3 * (y1 - a[1]))
        c2 = (x + 2 / 3 * (x1 - x), y + 2 / 3 * (y1 - y))
        return self.C(*c1, *c2, x, y)

    def arc(self, cx, cy, r, a0, a1):
        """Arc round (cx, cy) from a0 to a1 degrees (y down: + turns clockwise on screen)."""
        n = max(1, math.ceil(abs(a1 - a0) / 90))
        step = (a1 - a0) / n
        for i in range(n):
            t0, t1 = math.radians(a0 + i * step), math.radians(a0 + (i + 1) * step)
            k = 4 / 3 * math.tan((t1 - t0) / 4) * r
            p0 = (cx + r * math.cos(t0), cy + r * math.sin(t0))
            p1 = (cx + r * math.cos(t1), cy + r * math.sin(t1))
            c1 = (p0[0] - k * math.sin(t0), p0[1] + k * math.cos(t0))
            c2 = (p1[0] + k * math.sin(t1), p1[1] - k * math.cos(t1))
            start = p0 if (i == 0 and not self.segs) else self.cur
            self.segs.append((start, c1, c2, p1))
            self.cur = p1
        return self


def rpoly(pts, r, closed=False):
    """Polyline through grid-snapped points with each corner rounded (one radius or one per point)."""
    pts = [snp(p) for p in pts]
    n = len(pts)
    rr = list(r) if isinstance(r, (list, tuple)) else [r] * n

    def corner(i):
        p, a, b = pts[i], pts[i - 1], pts[(i + 1) % n]
        da, db = math.dist(p, a), math.dist(p, b)
        k = max(0.05, min(rr[i], da / 2, db / 2))
        return lerp(p, a, k / da), p, lerp(p, b, k / db)

    if closed:
        e = corner(0)[2]
        path = Path(*e, snap=False)
        for i in list(range(1, n)) + [0]:
            s, p, e = corner(i)
            path.L(*s, snap=False).Q(*p, *e)
        return path
    path = Path(*pts[0], snap=False)
    for i in range(1, n - 1):
        s, p, e = corner(i)
        path.L(*s, snap=False).Q(*p, *e)
    return path.L(*pts[-1], snap=False)


def circle(cx, cy, r, snap=True):
    if snap:
        cx, cy, r = sn(cx), sn(cy), sn(r)
    return Path(cx + r, cy, snap=False).arc(cx, cy, r, 0, 360)


def box(x0, y0, x1, y1, root=0.6, soft=None):
    """Container outline with the tight 'root' corner at top left."""
    soft = soft if soft is not None else (2.5 if not S["small"] else 1.5)
    return rpoly([(x0, y0), (x1, y0), (x1, y1), (x0, y1)], [root, soft, soft, soft], True)


# ------------------------------------------------------------ blender objects
def coll_for(name):
    c = bpy.data.collections.get(name)
    if c:
        for o in list(c.objects):
            bpy.data.objects.remove(o, do_unlink=True)
    else:
        c = bpy.data.collections.new(name)
        bpy.context.scene.collection.children.link(c)
    return c


def put(coll, path, closed=False, **ink):
    cu = bpy.data.curves.new(coll.name, "CURVE")
    cu.dimensions = "2D"
    sp = cu.splines.new("BEZIER")
    segs = path.segs
    cyclic = closed and math.dist(segs[-1][3], segs[0][0]) < 1e-3
    pts = [s[0] for s in segs] + ([] if cyclic else [segs[-1][3]])
    sp.use_cyclic_u = cyclic
    sp.bezier_points.add(len(pts) - 1)
    for i, bp in enumerate(sp.bezier_points):
        p = pts[i]
        left = segs[i - 1][2] if (i > 0 or cyclic) else p
        right = segs[i][1] if i < len(segs) else p
        bp.co = (p[0], -p[1], 0)
        bp.handle_left = (left[0], -left[1], 0)
        bp.handle_right = (right[0], -right[1], 0)
    ob = bpy.data.objects.new(f"{coll.name}.{len(coll.objects):02d}", cu)
    for k, v in ink.items():
        ob[k] = v
    coll.objects.link(ob)
    return ob


def stroke(c, path, w0=None, w1=None):
    return put(c, path, w0=w0 or S["root"], w1=w1 or S["tip"])


def even(c, path, w=None):
    """An open stroke with no taper."""
    w = w or S["line"]
    return put(c, path, w0=w, w1=w)


def line(c, path, w=None):
    return put(c, path, closed=True, w=w or S["line"])


def fill(c, path, hole=False):
    return put(c, path, closed=True, fill=1, hole=int(hole))


def chevron(c, tip, d, size, w=None, spread=42):
    """Open arrowhead: two barbs meeting at the tip, pointing along angle d (degrees)."""
    w = w or S["line"]
    a, b = math.radians(d + 180 - spread), math.radians(d + 180 + spread)
    p1 = (tip[0] + size * math.cos(a), tip[1] + size * math.sin(a))
    p2 = (tip[0] + size * math.cos(b), tip[1] + size * math.sin(b))
    return put(c, rpoly([p1, tip, p2], 0.6), w0=w, w1=w)


# ------------------------------------------------------------------ the glyphs
G = {}


def glyph(fn):
    G[fn.__name__.rstrip("_").replace("_", "-")] = fn
    return fn


def folder_body(c):
    # tab on the left; its top-left corner is the tight root corner
    s = S["small"]
    soft = 2.5 if not s else 1.5
    line(c, rpoly([(3, 4.5), (9, 4.5), (11, 7), (21, 7), (21, 19.5), (3, 19.5)],
                  [0.6, 1.0, 1.0, soft, soft, soft], True))


# tools -----------------------------------------------------------------------
@glyph
def folder(c):
    folder_body(c)


@glyph
def file(c):
    s = S["small"]
    # the page; its top edge rolls over at the corner into a small curl (the arm's curl)
    even(c, rpoly([(19, 9), (19, 21), (5, 21), (5, 3), (13, 3)], [0, 2.5 if not s else 1.5, 2.5 if not s else 1.5, 0.6, 0]))
    if not s:
        stroke(c, Path(13, 3).C(17.4, 3, 19.6, 5.2, 19.3, 7.4).C(19.0, 9.4, 16.2, 9.4, 16.0, 7.5), 2.0, 1.4)
    else:
        # at 16 px the curl would be a blot: the corner is simply turned down
        even(c, rpoly([(13.5, 3), (13.5, 9), (19, 9)], 0.6))
        even(c, Path(13.5, 3).L(19, 9))


@glyph
def read(c):
    s = S["small"]
    # an eye with the octopus's own pupil, a horizontal bar
    if not s:
        line(c, Path(2.5, 12, snap=False).C(6.2, 6.3, 17.8, 6.3, 21.5, 12).C(17.8, 17.7, 6.2, 17.7, 2.5, 12))
        fill(c, rpoly([(9, 10.5), (15, 10.5), (15, 13.5), (9, 13.5)], 1.4, True))
    else:
        line(c, Path(1.5, 12, snap=False).C(5.6, 5.4, 18.4, 5.4, 22.5, 12).C(18.4, 18.6, 5.6, 18.6, 1.5, 12))
        fill(c, rpoly([(7.5, 10.5), (16.5, 10.5), (16.5, 13.5), (7.5, 13.5)], 1.2, True))


@glyph
def list_(c):
    s = S["small"]
    rows = (6, 12, 18) if not s else (4.5, 12, 19.5)
    for y in rows:
        fill(c, circle(4.5 if not s else 4.5, y, 2.0 if not s else 1.5 * 1.0 + 0.6, snap=False))
        stroke(c, Path(9.5 if not s else 9, y).L(21, y), S["root"], S["tip"] if not s else 2.4)


@glyph
def write(c):
    s = S["small"]
    # a pencil on the slant
    if not s:
        line(c, rpoly([(15, 4), (20, 9), (10, 19), (5, 19), (5, 14)], [1.0, 1.0, 0.6, 0.6, 0.6], True))
        even(c, Path(12.5, 6.5).L(17.5, 11.5))
        # the line it writes, ending in a small curl
        stroke(c, Path(12, 21.5, snap=False).C(15, 21.5, 18.5, 21.6, 20.2, 20.6).C(21.4, 19.8, 20.4, 18.4, 19.4, 19.4), 1.9, 1.3)
    else:
        line(c, rpoly([(15, 3), (21, 9), (10.5, 19.5), (4.5, 19.5), (4.5, 13.5)], [0.8, 0.8, 0.4, 0.4, 0.4], True))
        even(c, Path(12, 6).L(18, 12))


@glyph
def copy(c):
    s = S["small"]
    if not s:
        line(c, box(9, 8, 20, 21))
        even(c, rpoly([(4, 16), (4, 3), (15, 3), (15, 5)], [0, 0.6, 2.5, 0]))
    else:
        line(c, box(9, 9, 21, 21))
        even(c, rpoly([(3, 16.5), (3, 3), (16.5, 3), (16.5, 4.5)], [0, 0.6, 1.5, 0]))


@glyph
def move(c):
    s = S["small"]
    if not s:
        line(c, box(13, 6, 21, 18 + 1))
        stroke(c, Path(2, 12.5).L(10, 12.5), 2.8, 1.8)
        chevron(c, (10.5, 12.5), 0, 4.6)
    else:
        line(c, box(13.5, 4.5, 21, 19.5, soft=1.5))
        stroke(c, Path(1.5, 12).L(9, 12), 3.3, 2.6)
        chevron(c, (9.6, 12), 0, 5.0)


@glyph
def delete(c):
    s = S["small"]
    # a bin with its lid lifted: it goes to Galamay's trash and can come back out
    if not s:
        line(c, rpoly([(6, 9), (18, 9), (17, 21), (7, 21)], [0.6, 0.8, 2.0, 2.0], True))
        even(c, Path(4, 6.6, snap=False).L(19.6, 4.2, snap=False))
        even(c, Path(9.6, 5.9, snap=False).C(9.4, 3.4, 13.6, 2.6, 14.3, 5.0), 1.8)
        even(c, Path(10.5, 12.5, snap=False).L(10.7, 17.8, snap=False), 1.6)
        even(c, Path(13.5, 12.5, snap=False).L(13.3, 17.8, snap=False), 1.6)
    else:
        line(c, rpoly([(6, 10.5), (18, 10.5), (16.5, 21), (7.5, 21)], [0.4, 0.4, 1.2, 1.2], True))
        even(c, Path(3, 6.8, snap=False).L(21, 4.4, snap=False))


@glyph
def mkdir(c):
    s = S["small"]
    folder_body(c)
    even(c, Path(12, 10).L(12, 16.5 if not s else 16.5))
    even(c, Path(9 if not s else 7.5, 13.5 if not s else 13.5).L(15 if not s else 16.5, 13.5))


# actions ---------------------------------------------------------------------
@glyph
def approve(c):
    s = S["small"]
    # one brush movement: a short press down, then a long flick that thins out
    stroke(c, rpoly([(3.5, 12.5), (9, 18), (21, 5.5)], 1.0), 3.0 if not s else 3.4, 1.6 if not s else 2.4)


@glyph
def deny(c):
    line(c, circle(12, 12, 9 if not S["small"] else 9))
    even(c, Path(5.9, 5.9, snap=False).L(18.1, 18.1, snap=False))


@glyph
def undo(c):
    s = S["small"]
    # the app icon's gesture: the arm sweeps back over itself, root heavy, tip fine
    stroke(c, Path(19.5, 20, snap=False).C(22, 13.5, 18.8, 6.2, 12.2, 6.0).C(8.8, 5.9, 6.0, 7.4, 4.8, 10.6),
           3.0 if not s else 3.4, 1.8 if not s else 2.4)
    chevron(c, (4.3, 12.2), 112, 5.0 if not s else 5.6, 2.1 if not s else 2.8, spread=44)


@glyph
def stop(c):
    s = S["small"]
    fill(c, box(5, 5, 19, 19, soft=2.5 if not s else 1.5) if not s else box(4.5, 4.5, 19.5, 19.5, soft=1.5))


@glyph
def view_raw(c):
    s = S["small"]
    # the exact text: square brackets round lines of it
    if not s:
        even(c, rpoly([(8, 3), (4, 3), (4, 21), (8, 21)], [0, 0.6, 0.6, 0]))
        even(c, rpoly([(16, 3), (20, 3), (20, 21), (16, 21)], [0, 0.6, 0.6, 0]))
        stroke(c, Path(8.5, 9).L(15.5, 9), 2.4, 1.6)
        stroke(c, Path(8.5, 15).L(13.5, 15), 2.4, 1.6)
    else:
        even(c, rpoly([(7.5, 3), (3, 3), (3, 21), (7.5, 21)], [0, 0.4, 0.4, 0]))
        even(c, rpoly([(16.5, 3), (21, 3), (21, 21), (16.5, 21)], [0, 0.4, 0.4, 0]))
        even(c, Path(9, 9).L(15, 9))
        even(c, Path(9, 15).L(13.5, 15))


@glyph
def pair(c):
    s = S["small"]
    # two links hooked through each other
    a, d = math.radians(-45), (3.8 if not s else 3.9)
    for sx in (-1, 1):
        cx, cy = 12 + sx * d * math.cos(a), 12 + sx * d * math.sin(a)
        L_, H = (6.4, 3.4) if not s else (6.6, 3.6)
        pts = [(cx + px * math.cos(a) - py * math.sin(a), cy + px * math.sin(a) + py * math.cos(a))
               for px, py in ((-L_, -H), (L_, -H), (L_, H), (-L_, H))]
        line(c, rpoly_free(pts, 3.3))


def rpoly_free(pts, r):
    """rpoly without grid snapping, for shapes on the diagonal."""
    g = S["grid"]
    S["grid"] = 1e-6
    try:
        return rpoly(pts, r, True)
    finally:
        S["grid"] = g


@glyph
def settings(c):
    s = S["small"]
    # sliders: lines with a sucker set at its own place on each
    rows = ((6, 16), (12, 8), (18, 14)) if not s else ((6, 15), (18, 9))
    for y, x in rows:
        even(c, Path(3, y).L(21, y), 1.8 if not s else S["line"])
        fill(c, circle(x, y, 3.0 if not s else 3.0))


@glyph
def history(c):
    s = S["small"]
    # a dial whose rim runs back on itself, with two hands
    r = 8.5 if not s else 9
    stroke(c, Path(0, 0, snap=False).arc(12, 12, r, 150.0, 150.0 + 295), S["line"], S["line"])
    tip = (12 + r * math.cos(math.radians(150)), 12 + r * math.sin(math.radians(150)))
    chevron(c, (tip[0] - 0.2, tip[1] + 0.6), 118, 4.4 if not s else 5.2, spread=46)
    even(c, rpoly([(12, 7.5), (12, 12), (15, 14)] if not s else [(12, 7.5), (12, 12), (15, 13.5)], 0.6))


@glyph
def scope(c):
    s = S["small"]
    # a folder you have granted: it carries a check
    folder_body(c)
    stroke(c, rpoly([(8, 13.5), (11, 16.5), (16, 11)] if not s else [(7.5, 13.5), (10.5, 16.5), (16.5, 10.5)], 0.6),
           2.4 if not s else 3.0, 1.8 if not s else 2.6)


@glyph
def close(c):
    s = S["small"]
    a, b = (6, 18) if not s else (6, 18)
    even(c, Path(a, a).L(b, b))
    even(c, Path(b, a).L(a, b))


@glyph
def expand(c):
    s = S["small"]
    even(c, rpoly([(5, 9), (12, 16), (19, 9)] if not s else [(4.5, 9), (12, 16.5), (19.5, 9)], 0.8), 2.2 if not s else S["line"])


# status: the sucker family. A ring that fills, opens, is crossed or marked.
def ring(c, r=None):
    line(c, circle(12, 12, r or 9))


@glyph
def waiting(c):
    # a sucker with nothing in it yet: three small dots, still
    ring(c)
    for x in ((8.5, 12, 15.5) if not S["small"] else (7.5, 12, 16.5)):
        fill(c, circle(x, 12, 1.25 if not S["small"] else 1.5, snap=False))


@glyph
def needs_approval(c):
    # the sucker opens to you: a ring with a full dot in its mouth
    ring(c)
    fill(c, circle(12, 12, 4.0 if not S["small"] else 4.5))


@glyph
def running(c):
    s = S["small"]
    # a thin ring with a heavy arc travelling round it (still; the motion is in the card spine)
    line(c, circle(12, 12, 9), 1.4 if not s else 2.0)
    stroke(c, Path(0, 0, snap=False).arc(12, 12, 9, -90, 40), 4.0 if not s else 4.8, 1.4 if not s else 2.0)


@glyph
def done(c):
    s = S["small"]
    fill(c, circle(12, 12, 10 if not s else 10.5))
    stroke(c, rpoly([(7, 12.5), (10.5, 16), (17, 9)] if not s else [(6, 12), (10.5, 16.5), (18, 9)], 0.8),
           2.8 if not s else 3.2, 2.2 if not s else 2.8)["hole"] = 1


@glyph
def failed(c):
    s = S["small"]
    # an ink blot, a little uneven, with a cross cut out of it as one shape
    fill(c, Path(21.6, 12, snap=False).C(21.7, 16.9, 17.6, 21.9, 12.3, 21.6).C(6.7, 21.4, 2.4, 17.4, 2.5, 11.9)
         .C(2.6, 6.4, 6.6, 2.4, 12.2, 2.5).C(17.9, 2.6, 21.5, 6.8, 21.6, 12))
    h, L = (1.3, 5.0) if not s else (1.6, 5.4)
    arm = [(-h, -L), (h, -L), (h, -h), (L, -h), (L, h), (h, h), (h, L), (-h, L), (-h, h), (-L, h), (-L, -h), (-h, -h)]
    a = math.radians(45)
    pts = [(12 + x * math.cos(a) - y * math.sin(a), 12 + x * math.sin(a) + y * math.cos(a)) for x, y in arm]
    g = S["grid"]
    S["grid"] = 1e-6
    fill(c, rpoly(pts, [h * 0.9, h * 0.9, 0.2] * 4, True), hole=True)
    S["grid"] = g


@glyph
def blocked(c):
    s = S["small"]
    # no entry: a ring with a bar across
    ring(c)
    even(c, Path(7.5, 12).L(16.5, 12), 3.0 if not s else 3.0)


@glyph
def denied(c):
    deny(c)


@glyph
def undone(c):
    s = S["small"]
    # the status ring with the undo gesture inside it: done, then taken back
    ring(c)
    if not s:
        stroke(c, Path(15.4, 16.4, snap=False).C(17.2, 12.8, 15.2, 8.9, 11.4, 8.9).L(8.4, 8.9), 2.6, 1.7)
        chevron(c, (7.9, 8.9), 180, 3.3, 1.8, spread=44)
    else:
        stroke(c, Path(15.6, 16.6, snap=False).C(17.4, 12.6, 15.4, 9.0, 11.6, 9.0).L(8.6, 9.0), 3.0, 2.4)
        chevron(c, (7.6, 9.0), 180, 3.4, 2.5, spread=46)


@glyph
def paused(c):
    s = S["small"]
    ring(c)
    for x in ((9.5, 14.5) if not s else (9, 15)):
        even(c, Path(x, 8.5 if not s else 7.5).L(x, 15.5 if not s else 16.5), 2.2 if not s else 3.0)


@glyph
def tainted(c):
    s = S["small"]
    # a drop of outside ink has got into the ring
    ring(c)
    k = 1.0 if not s else 1.12
    pts = [(12, 6.4), (15.6, 13.2), (12, 16.9), (8.4, 13.2)]
    f = lambda x, y: (12 + (x - 12) * k, 12.2 + (y - 12.2) * k)
    p = Path(*f(12, 6.4), snap=False)
    p.C(*f(13.2, 8.4), *f(15.6, 10.6), *f(15.6, 13.2)).C(*f(15.6, 15.3), *f(14.0, 16.9), *f(12, 16.9)) \
        .C(*f(10.0, 16.9), *f(8.4, 15.3), *f(8.4, 13.2)).C(*f(8.4, 10.6), *f(10.8, 8.4), *f(12, 6.4))
    fill(c, p)


@glyph
def connected(c):
    s = S["small"]
    # two suckers holding one line
    r = 3.5 if not s else 3.75
    fill(c, circle(5, 12, r, snap=False))
    fill(c, circle(19, 12, r, snap=False))
    even(c, Path(7, 12).L(17, 12), 2.4 if not s else 3.0)


@glyph
def disconnected(c):
    s = S["small"]
    r = 3.5 if not s else 3.75
    fill(c, circle(5, 12, r, snap=False))
    fill(c, circle(19, 12, r, snap=False))
    w = 2.4 if not s else 3.0
    even(c, Path(7, 12).L(9.5, 12, snap=False), w)
    even(c, Path(14.5, 12, snap=False).L(17, 12), w)
    even(c, Path(13.6, 7, snap=False).L(10.4, 17, snap=False), 2.0 if not s else 2.6)


def build(save_to=None):
    for name, fn in G.items():
        size(24)
        fn(coll_for(name))
        size(16)
        fn(coll_for(name + "-16"))
    print("drew", len(G), "glyphs, each at 24 and 16 px")
    if save_to:
        for o in [o for o in bpy.data.objects if o.type != "CURVE"]:
            bpy.data.objects.remove(o, do_unlink=True)
        t = bpy.data.texts.get("author_icons.py") or bpy.data.texts.new("author_icons.py")
        t.clear()
        t.write(open(__file__, encoding="utf-8").read())
        bpy.ops.wm.save_as_mainfile(filepath=os.path.abspath(save_to))


if __name__ == "__main__":
    argv = sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else []
    build(argv[0] if argv else None)
