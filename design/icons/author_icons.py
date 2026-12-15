"""Draw the Galamay UI glyphs as Blender Bezier curves, one collection per glyph.

Build or rebuild galamay-icons.blend from this file:

    blender -b --factory-startup --python design/icons/author_icons.py -- design/icons/galamay-icons.blend

Coordinates are the 24-unit glyph grid with y pointing down, as in SVG. Each
curve object carries how it is inked, which export_icons.py reads:
  w0, w1        open stroke, width at its start and at its end
  wm, a, b      optional: the stroke swells from w0 to wm over the first a of
                its length, holds, and goes to w1 after b (a brush stroke)
  cap0, cap1    "flat" for a cut end instead of a round one
  w             closed curve inked as a line of constant width
  fill          closed curve filled solid; hole=1 cuts it out of what is beneath
A collection "<name>" is the 24 px drawing and "<name>-16" the 16 px drawing.

The hand is the app icon's, cut as a block print:
- strokes enter as a hairline and swell, like a brush or a gouge, then lift;
- objects are solid shapes, cut rather than outlined: corners are chamfered,
  parts are separated by a carved gap, marks are carved out of the ink;
- the top-left corner of a container stays sharp (the root corner);
- dots are suckers: a disc with a pale centre at 24 px, a plain disc at 16 px;
- the arm's curl carries the meanings of motion and return (undo, move,
  history, running, undone, pair);
- states in progress sit in a brush ring that is heavier at the bottom;
  settled states are a solid seal with the mark carved out.

The 16 px drawings are the same pictures redrawn for the pixel grid: corners of
solid shapes snap to whole pixels (1.5 units), carved gaps are at least one
pixel, and small parts are left out.
"""
import math
import os
import sys

import bpy

S = {}  # drawing context: grid, small


def size(px):
    if px == 24:
        S.update(grid=1.0, small=False)
    else:
        S.update(grid=1.5, small=True)


def sm(big, small):
    """Pick the 24 px or the 16 px value."""
    return small if S["small"] else big


def sn(v):
    g = S["grid"]
    return round(v / g) * g


def snp(p):
    return (sn(p[0]), sn(p[1]))


# ---------------------------------------------------------------- path builder
def lerp(a, b, t):
    return (a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t)


class Path:
    """Cubic segments [(p0, c1, c2, p1)] in glyph units."""

    def __init__(self, x, y, snap=False):
        self.segs, self.cur = [], (snp((x, y)) if snap else (x, y))

    def L(self, x, y, snap=False):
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

    def map(self, f):
        self.segs = [tuple(f(p) for p in s) for s in self.segs]
        self.cur = f(self.cur)
        return self


def rot(cx, cy, deg):
    a = math.radians(deg)
    ca, sa = math.cos(a), math.sin(a)
    return lambda p: (cx + p[0] * ca - p[1] * sa, cy + p[0] * sa + p[1] * ca)


def mirror_x(p):
    return (24 - p[0], p[1])


def mirror_y(p):
    return (p[0], 24 - p[1])


def cpoly(pts, k=0, snap=True):
    """Closed polygon with its corners cut straight (a chamfer of k, or one k per corner)."""
    pts = [snp(p) for p in pts] if snap else list(pts)
    n = len(pts)
    kk = list(k) if isinstance(k, (list, tuple)) else [k] * n

    def corner(i):
        p, a, b = pts[i], pts[i - 1], pts[(i + 1) % n]
        if kk[i] <= 0:
            return p, p
        da, db = math.dist(p, a), math.dist(p, b)
        kx = min(kk[i], da / 2, db / 2)
        return lerp(p, a, kx / da), lerp(p, b, kx / db)

    path = Path(*corner(0)[1])
    for i in list(range(1, n)) + [0]:
        s, e = corner(i)
        path.L(*s)
        if math.dist(s, e) > 1e-6:
            path.L(*e)
    return path


def circle(cx, cy, r):
    return Path(cx + r, cy).arc(cx, cy, r, 0, 360)


def stadium(L, W):
    """A rounded bar of length L and width W centred on the origin, along x."""
    r, h = W / 2, L / 2 - W / 2
    return Path(h, -r).arc(h, 0, r, -90, 90).L(-h, r).arc(-h, 0, r, 90, 270).L(h, -r)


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


def fill(c, path, hole=False):
    return put(c, path, closed=True, fill=1, hole=int(hole))


def brush(c, path, w0, wm=None, w1=None, a=0.3, b=0.7, hole=False, flat0=False, flat1=False):
    """An open stroke. With wm it swells like a brush: w0 -> wm -> w1."""
    ink = dict(w0=w0, w1=w1 if w1 is not None else w0)
    if wm is not None:
        ink.update(wm=wm, a=a, b=b)
    if hole:
        ink["hole"] = 1
    if flat0:
        ink["cap0"] = "flat"
    if flat1:
        ink["cap1"] = "flat"
    return put(c, path, **ink)


def dart(c, p, ang, L, W, notch=0.22, bk=0.12, hole=False):
    """A cut arrowhead: a solid wedge with a notch in its back, its base centred on p."""
    d = (math.cos(math.radians(ang)), math.sin(math.radians(ang)))
    n = (-d[1], d[0])
    tip = (p[0] + d[0] * L, p[1] + d[1] * L)
    bk = -bk * L
    b1 = (p[0] + d[0] * bk + n[0] * W, p[1] + d[1] * bk + n[1] * W)
    b2 = (p[0] + d[0] * bk - n[0] * W, p[1] + d[1] * bk - n[1] * W)
    nt = (p[0] + d[0] * notch * L, p[1] + d[1] * notch * L)
    fill(c, cpoly([tip, b1, nt, b2] if notch > 0 else [tip, b1, b2], 0, snap=False), hole=hole)


def arrow(c, path, w0, wm, a, L, W, hole=False):
    """The arm as an arrow: a stroke that swells from a hairline into a cut head.
    Carved (hole=True), the head is a plain wedge butted to the stroke so the two cuts never overlap."""
    brush(c, path, w0, wm, wm, a=a, b=0.99, flat1=True, hole=hole)
    c2, end = path.segs[-1][2], path.segs[-1][3]
    ang = math.degrees(math.atan2(end[1] - c2[1], end[0] - c2[0]))
    if hole:
        dart(c, end, ang, L, W, notch=0, bk=0, hole=True)
    else:
        dart(c, end, ang, L, W)


def sucker(c, x, y, r):
    fill(c, circle(x, y, r))
    if not S["small"]:
        fill(c, circle(x, y, r * 0.36), hole=True)


def ring(c):
    """The brush ring: heavier at the bottom left, as if pressed there."""
    fill(c, circle(12, 12, sm(9.6, 9.75)))
    fill(c, circle(sm(12.35, 12.2), sm(11.35, 11.55), sm(7.1, 6.75)), hole=True)


def seal(c):
    fill(c, circle(12, 12, sm(10, 10.5)))


# ------------------------------------------------------------------ the glyphs
G = {}


def glyph(fn):
    G[fn.__name__.rstrip("_").replace("_", "-")] = fn
    return fn


def folder_body(c):
    # back with its tab, then the front cut away from it by a wedge-shaped gouge
    if not S["small"]:
        fill(c, cpoly([(2.5, 4), (9.5, 4), (11.5, 6.5), (21.5, 6.5), (21.5, 8.8), (2.5, 10.2)], [0, 0.8, 0.8, 1.2, 0, 0], snap=False))
        fill(c, cpoly([(2.5, 11.0), (21.5, 10.4), (21.5, 20), (2.5, 20)], [0, 0, 2.2, 1.2], snap=False))
    else:
        fill(c, cpoly([(1.5, 3), (9, 3), (10.5, 4.5), (22.5, 4.5), (22.5, 9), (1.5, 9)], [0, 0, 0, 1.5, 0, 0]))
        fill(c, cpoly([(1.5, 10.5), (22.5, 10.5), (22.5, 21), (1.5, 21)], [0, 0, 1.5, 1.5]))


# tools -----------------------------------------------------------------------
@glyph
def folder(c):
    folder_body(c)


@glyph
def file(c):
    # a solid page with its corner cut off, and two lines gouged into it
    if not S["small"]:
        fill(c, cpoly([(4.5, 2.5), (13.5, 2.5), (19.5, 8.5), (19.5, 21.5), (4.5, 21.5)], [0, 0, 0, 1.5, 1.5]))
        brush(c, Path(7.6, 12.5).L(16.4, 12.5), 1.7, 1.7, 0.5, a=0.01, b=0.5, hole=True)
        brush(c, Path(7.6, 16.5).L(13.6, 16.5), 1.7, 1.7, 0.5, a=0.01, b=0.5, hole=True)
    else:
        fill(c, cpoly([(4.5, 1.5), (13.5, 1.5), (19.5, 7.5), (19.5, 22.5), (4.5, 22.5)], [0, 0, 0, 1.5, 1.5]))
        brush(c, Path(8.25, 12.75).L(15.75, 12.75), 1.5, hole=True)
        brush(c, Path(8.25, 17.25).L(12.75, 17.25), 1.5, hole=True)


@glyph
def read(c):
    # a solid eye with the iris carved round the octopus's bar-shaped pupil
    if not S["small"]:
        fill(c, Path(1.5, 12).C(5.8, 5.4, 18.2, 5.4, 22.5, 12).C(18.2, 19.0, 5.8, 19.0, 1.5, 12))
        fill(c, circle(12, 12.2, 4.6), hole=True)
        fill(c, cpoly([(8.2, 11.0), (15.8, 11.0), (15.8, 13.4), (8.2, 13.4)], 0.7, snap=False))
    else:
        fill(c, Path(0.75, 12).C(5.2, 4.5, 18.8, 4.5, 23.25, 12).C(18.8, 19.5, 5.2, 19.5, 0.75, 12))
        fill(c, circle(12, 12, 5.25), hole=True)
        fill(c, cpoly([(7.5, 10.5), (16.5, 10.5), (16.5, 13.5), (7.5, 13.5)]))


@glyph
def list_(c):
    # sucker bullets, each line pressed hard and lifted off
    if not S["small"]:
        for y, x1 in ((5.5, 21.5), (12, 18.5), (18.5, 20.5)):
            sucker(c, 4.6, y, 2.4)
            brush(c, Path(9.2, y).L(x1, y), 2.8, 2.8, 0.7, a=0.01, b=0.35)
    else:
        for y, x1 in ((4.5, 22.5), (12, 19.5), (19.5, 21)):
            sucker(c, 4.5, y, 2.4)
            brush(c, Path(9.75, y).L(x1, y), 3.0, 3.0, 1.4, a=0.01, b=0.45)


@glyph
def write(c):
    # a solid pencil cut into three pieces: point, shaft, cap
    s = S["small"]
    p0 = sm((3.0, 20.5), (2.25, 21.75))
    L, h = sm(22.0, 25.0), sm(3.0, 3.3)
    g = sm(1.2, 1.6)
    d = (math.sqrt(0.5), -math.sqrt(0.5))
    n = (math.sqrt(0.5), math.sqrt(0.5))
    W = lambda x, y: (p0[0] + d[0] * x + n[0] * y, p0[1] + d[1] * x + n[1] * y)
    cone = sm(5.6, 6.6)
    capl = sm(3.4, 4.2)
    fill(c, cpoly([W(0, 0), W(cone, h), W(cone, -h)], 0, snap=False))
    fill(c, cpoly([W(cone + g, h), W(L - capl - g, h), W(L - capl - g, -h), W(cone + g, -h)], 0, snap=False))
    fill(c, cpoly([W(L - capl, h), W(L, h), W(L, -h), W(L - capl, -h)], [0, 1.2, 1.2, 0], snap=False))
    if not s:
        # the line it leaves, ink running out
        brush(c, Path(6.0, 22.2).C(10.5, 22.0, 15.5, 21.3, 21.6, 21.7), 2.2, 2.2, 0.4, a=0.01, b=0.3)


@glyph
def copy(c):
    # a second sheet behind the first: only its edge shows, cut away by a gap
    if not S["small"]:
        fill(c, cpoly([(3, 2.5), (15.5, 2.5), (15.5, 6.2), (7.2, 6.2), (7.2, 16.5), (3, 16.5)], [0, 1.0, 0, 0, 0, 1.0]))
        fill(c, cpoly([(9, 8), (17, 8), (21, 12), (21, 21.5), (9, 21.5)], [0, 0, 0, 1.5, 1.5]))
    else:
        fill(c, cpoly([(1.5, 1.5), (16.5, 1.5), (16.5, 6), (7.5, 6), (7.5, 16.5), (1.5, 16.5)], [0, 1.5, 0, 0, 0, 1.5]))
        fill(c, cpoly([(9, 7.5), (18, 7.5), (22.5, 12), (22.5, 22.5), (9, 22.5)], [0, 0, 0, 1.5, 1.5]))


@glyph
def move(c):
    # the arm swings up from below and puts its tip against the page
    if not S["small"]:
        fill(c, cpoly([(13.5, 3.5), (18.5, 3.5), (21.5, 6.5), (21.5, 20.5), (13.5, 20.5)], [0, 0, 0, 1.5, 1.5]))
        arrow(c, Path(1.8, 20.5).C(2.4, 14.6, 4.8, 11.8, 8.6, 11.8), 0.5, 3.0, 0.55, 3.8, 3.3)
    else:
        fill(c, cpoly([(13.5, 3), (18, 3), (22.5, 7.5), (22.5, 21), (13.5, 21)], [0, 0, 0, 1.5, 1.5]))
        arrow(c, Path(1.5, 21).C(1.9, 15, 4.2, 12, 7.8, 12), 2.0, 3.6, 0.4, 4.6, 4.2)


@glyph
def delete(c):
    # the bin: heavy body with two gouged slits, the lid lifted at an angle so it can come back out
    if not S["small"]:
        fill(c, cpoly([(5, 9.5), (19, 9.5), (17.6, 21.5), (6.4, 21.5)], [0, 0, 2.0, 2.0], snap=False))
        brush(c, Path(10.0, 12.2).L(10.3, 18.8), 1.8, 1.8, 0.5, a=0.01, b=0.3, hole=True)
        brush(c, Path(14.0, 12.2).L(13.7, 18.8), 1.8, 1.8, 0.5, a=0.01, b=0.3, hole=True)
        lid = [(-8, 1.2), (8, 1.2), (8, -1.2), (2.3, -1.2), (2.3, -3.0), (-2.3, -3.0), (-2.3, -1.2), (-8, -1.2)]
        f = rot(12.2, 6.0, -11)
        fill(c, cpoly([f(p) for p in lid], [0, 0.8, 0.8, 0, 0.5, 0.5, 0, 0], snap=False))
    else:
        fill(c, cpoly([(4.5, 10.5), (19.5, 10.5), (18, 22.5), (6, 22.5)], [0, 0, 1.5, 1.5]))
        brush(c, Path(9.75, 13.5).L(9.75, 19.5), 1.5, hole=True)
        brush(c, Path(14.25, 13.5).L(14.25, 19.5), 1.5, hole=True)
        lid = [(-9.4, 1.5), (9.4, 1.5), (9.4, -1.5), (2.6, -1.5), (2.6, -3.4), (-2.6, -3.4), (-2.6, -1.5), (-9.4, -1.5)]
        f = rot(12.0, 6.4, -9)
        fill(c, cpoly([f(p) for p in lid], 0, snap=False))


def carved_plus(c, cx, cy, h, L):
    pts = [(-h, -L), (h, -L), (h, -h), (L, -h), (L, h), (h, h), (h, L), (-h, L), (-h, h), (-L, h), (-L, -h), (-h, -h)]
    fill(c, cpoly([(cx + x, cy + y) for x, y in pts], 0, snap=False), hole=True)


@glyph
def mkdir(c):
    folder_body(c)
    if not S["small"]:
        carved_plus(c, 12, 15.4, 1.1, 3.6)
    else:
        carved_plus(c, 11.25, 15.75, 0.75, 3.75)


# actions ---------------------------------------------------------------------
@glyph
def approve(c):
    # one brush movement: touch down, press into the turn, flick out long and fine
    if not S["small"]:
        brush(c, Path(3, 12.6).L(8.4, 18.0).Q(9.0, 18.6, 9.7, 17.9).L(21.6, 5.0), 0.9, 4.2, 1.0, a=0.3, b=0.42)
    else:
        brush(c, Path(2.6, 12.4).L(8.4, 18.2).Q(9.0, 18.8, 9.7, 18.1).L(21.6, 5.2), 1.6, 4.8, 2.0, a=0.3, b=0.45)


@glyph
def deny(c):
    # the counter-stroke to approve: two heavy gouge cuts crossed, ends cut square, each
    # heavier where the gouge went in (no pointed tips: it must never read as a star)
    e0, e1 = sm(4.6, 4.2), sm(19.4, 19.8)
    w0, w1 = sm(4.0, 4.4), sm(2.6, 3.2)
    brush(c, Path(e0, e0).L(e1, e1), w0, None, w1, flat0=True, flat1=True)
    brush(c, Path(e1, e0).L(e0, e1), w0 - 0.4, None, w1, flat0=True, flat1=True)


@glyph
def undo(c):
    # the app icon's gesture: the arm rises from a hairline, sweeps back over itself, cut head at its tip
    if not S["small"]:
        arrow(c, Path(19.6, 20.6).C(22.2, 13.8, 18.8, 6.2, 12.4, 6.0).C(9.2, 5.9, 6.6, 7.2, 5.4, 9.4), 0.5, 3.2, 0.45, 4.2, 3.6)
    else:
        arrow(c, Path(19.8, 21.0).C(22.6, 13.8, 19.0, 5.6, 12.6, 5.4).C(9.8, 5.3, 7.6, 6.4, 6.4, 8.4), 2.0, 3.8, 0.35, 5.0, 4.6)


@glyph
def stop(c):
    if not S["small"]:
        fill(c, cpoly([(5, 5), (19, 5), (19, 19), (5, 19)], [0, 2, 2, 2]))
    else:
        fill(c, cpoly([(4.5, 4.5), (19.5, 4.5), (19.5, 19.5), (4.5, 19.5)], [0, 1.5, 1.5, 1.5]))


@glyph
def view_raw(c):
    # the raw text: a pair of braces cut like type, thin at the ends and heavy in the stems
    if not S["small"]:
        top = Path(10.0, 3.0).C(7.4, 3.0, 6.8, 4.2, 6.8, 6.6).L(6.8, 9.4).C(6.8, 11.0, 6.0, 12.0, 3.6, 12.0)
        w = (1.0, 2.8, 0.8)
    else:
        top = Path(10.5, 2.25).C(7.4, 2.25, 6.75, 3.6, 6.75, 6.2).L(6.75, 9.4).C(6.75, 11.1, 5.8, 12.0, 3.0, 12.0)
        w = (1.8, 3.2, 1.6)
    for f in (None, mirror_y, mirror_x, lambda p: mirror_x(mirror_y(p))):
        p = Path(0, 0)
        p.segs, p.cur = list(top.segs), top.cur
        if f:
            p.map(f)
        brush(c, p, *w, a=0.25, b=0.7)


@glyph
def pair(c):
    # two brush rings through each other, pressed heavier where they cross
    if not S["small"]:
        r, t, d = 6.3, 2.2, 3.6
    else:
        r, t, d = 6.6, 2.6, 3.75
    for cx, k in ((12 - d, -1), (12 + d, 1)):
        fill(c, circle(cx, 12, r))
        fill(c, circle(cx + 0.25 * k, 11.7, r - t), hole=True)


@glyph
def settings(c):
    # sliders: each track is broken where its sucker sits
    if not S["small"]:
        r = 3.0
        for y, x in ((5.5, 15.5), (12, 8), (18.5, 13.5)):
            if x - r - 1.0 > 3:
                brush(c, Path(2.5, y).L(x - r - 1.0, y), 1.9, flat1=True)
            brush(c, Path(x + r + 1.0, y).L(21.5, y), 1.9, flat0=True)
            sucker(c, x, y, r)
    else:
        for y, x in ((6, 15), (18, 9)):
            brush(c, Path(1.5, y).L(22.5, y), 3.0)
            sucker(c, x, y, 3.75)


@glyph
def history(c):
    # the rim of a dial is the arm running backwards; the hands are two short brush strokes
    if not S["small"]:
        arrow(c, Path(0, 0).arc(12, 12, 8.6, 452, 168), 0.5, 2.8, 0.45, 3.6, 3.2)
        brush(c, Path(12, 12.4).L(12, 7.4), 2.6, None, 1.2)
        brush(c, Path(11.8, 12.2).L(15.4, 14.4), 2.6, None, 1.2)
    else:
        arrow(c, Path(0, 0).arc(12, 12, 8.8, 452, 172), 1.2, 3.2, 0.45, 4.2, 3.8)
        brush(c, Path(12, 12.6).L(12, 7.2), 3.2, None, 2.2)
        brush(c, Path(11.8, 12.2).L(15.6, 14.4), 3.2, None, 2.2)


@glyph
def scope(c):
    # a folder you have granted: the check is carved into its front
    folder_body(c)
    if not S["small"]:
        brush(c, Path(7.4, 14.8).L(10.2, 17.4).Q(10.8, 18.0, 11.4, 17.4).L(16.8, 12.6), 1.2, 2.8, 1.0, a=0.3, b=0.45, hole=True)
    else:
        brush(c, Path(6.75, 15.0).L(9.9, 18.0).Q(10.5, 18.6, 11.1, 18.0).L(17.4, 12.6), 1.6, 3.0, 1.6, a=0.3, b=0.45, hole=True)


@glyph
def close(c):
    # lighter and smaller than deny: two short strokes that thin as they go
    a, b = sm(6.5, 6.0), sm(17.5, 18.0)
    w0, w1 = sm(2.6, 3.2), sm(1.3, 2.2)
    brush(c, Path(a, a).L(b, b), w0, None, w1)
    brush(c, Path(b, a).L(a, b), w0, None, w1)


@glyph
def expand(c):
    # one brush stroke: in fine, pressed at the turn, out fine
    if not S["small"]:
        brush(c, Path(4.6, 8.6).L(11.2, 15.4).Q(12, 16.2, 12.8, 15.4).L(19.4, 8.6), 1.0, 3.8, 1.0, a=0.42, b=0.58)
    else:
        brush(c, Path(4.0, 8.4).L(11.1, 15.6).Q(12, 16.5, 12.9, 15.6).L(20.0, 8.4), 2.0, 4.2, 2.0, a=0.42, b=0.58)


# status ----------------------------------------------------------------------
# In progress (and tainted): the brush ring with something in its mouth.
# Settled: a solid seal with the mark carved out of it.
@glyph
def waiting(c):
    # three small suckers in the ring, still
    ring(c)
    if not S["small"]:
        for x in (8.6, 12.2, 15.8):
            sucker(c, x, 11.8, 1.6)
    else:
        for x in (8.0, 12.0, 16.0):
            sucker(c, x, 12.0, 1.4)


@glyph
def needs_approval(c):
    # one big sucker in the mouth of the ring, held out to you
    ring(c)
    sucker(c, sm(12.25, 12.1), sm(11.5, 11.7), sm(4.3, 4.1))


@glyph
def running(c):
    # the loop from the app icon: in from a hairline, round, out to a fine tip
    if not S["small"]:
        brush(c, Path(0, 0).arc(12, 12, 8.4, 125, 125 + 305), 0.5, 3.8, 1.0, a=0.35, b=0.72)
    else:
        brush(c, Path(0, 0).arc(12, 12, 8.4, 125, 125 + 305), 1.2, 4.4, 2.0, a=0.35, b=0.72)


@glyph
def done(c):
    seal(c)
    if not S["small"]:
        brush(c, Path(6.8, 12.4).L(9.8, 15.4).Q(10.4, 16.0, 11.0, 15.4).L(17.4, 8.8), 1.2, 3.0, 1.2, a=0.3, b=0.45, hole=True)
    else:
        brush(c, Path(6.4, 12.2).L(9.8, 15.6).Q(10.5, 16.3, 11.2, 15.6).L(17.8, 8.8), 1.8, 3.4, 2.0, a=0.3, b=0.45, hole=True)


@glyph
def failed(c):
    # an ink blot, a little uneven, with a mark of alarm carved out of it
    fill(c, Path(21.6, 12).C(21.7, 16.9, 17.6, 21.9, 12.3, 21.6).C(6.7, 21.4, 2.4, 17.4, 2.5, 11.9)
         .C(2.6, 6.4, 6.6, 2.4, 12.2, 2.5).C(17.9, 2.6, 21.5, 6.8, 21.6, 12))
    if not S["small"]:
        brush(c, Path(12, 6.4).L(12.1, 13.4), 3.2, None, 1.5, hole=True)
        fill(c, circle(12.1, 17.0, 1.6), hole=True)
    else:
        brush(c, Path(12, 5.6).L(12, 13.2), 3.6, None, 2.2, hole=True)
        fill(c, circle(12, 17.4, 1.8), hole=True)


@glyph
def blocked(c):
    # a rule said no: the bar of a closed road, carved across the seal
    seal(c)
    if not S["small"]:
        fill(c, cpoly([(6, 10.5), (18, 10.5), (18, 13.5), (6, 13.5)], 0.8, snap=False), hole=True)
    else:
        fill(c, cpoly([(5.25, 10.5), (18.75, 10.5), (18.75, 13.5), (5.25, 13.5)], 0, snap=False), hole=True)


@glyph
def denied(c):
    # what deny leaves behind: its cross carved into the seal
    seal(c)
    h, L = sm((1.25, 5.0), (1.6, 5.6))
    arm = [(-h, -L), (h, -L), (h, -h), (L, -h), (L, h), (h, h), (h, L), (-h, L), (-h, h), (-L, h), (-L, -h), (-h, -h)]
    f = rot(12, 12, 45)
    fill(c, cpoly([f(p) for p in arm], 0, snap=False), hole=True)


@glyph
def undone(c):
    # what undo leaves behind: its arm carved into the seal
    seal(c)
    if not S["small"]:
        arrow(c, Path(15.4, 17.4).C(17.8, 13.2, 15.6, 8.6, 11.6, 8.6), 0.8, 2.6, 0.4, 3.8, 3.2, hole=True)
    else:
        arrow(c, Path(15.6, 17.8).C(18.2, 13.2, 15.9, 8.7, 11.4, 8.7), 1.6, 3.0, 0.4, 4.2, 3.6, hole=True)


@glyph
def paused(c):
    ring(c)
    if not S["small"]:
        for x in (8.6, 13.6):
            fill(c, cpoly([(x, 8.0), (x + 2.2, 8.0), (x + 2.2, 15.6), (x, 15.6)], [0, 0, 0.6, 0.6], snap=False))
    else:
        for x in (7.5, 13.5):
            fill(c, cpoly([(x, 9), (x + 3, 9), (x + 3, 15), (x, 15)]))


@glyph
def tainted(c):
    # a drop of outside ink has got into the ring
    ring(c)
    k = sm(1.0, 1.12)
    f = lambda x, y: (12 + (x - 12) * k, 12.2 + (y - 12.2) * k)
    p = Path(*f(12, 6.4))
    p.C(*f(13.2, 8.4), *f(15.6, 10.6), *f(15.6, 13.2)).C(*f(15.6, 15.3), *f(14.0, 16.9), *f(12, 16.9)) \
        .C(*f(10.0, 16.9), *f(8.4, 15.3), *f(8.4, 13.2)).C(*f(8.4, 10.6), *f(10.8, 8.4), *f(12, 6.4))
    fill(c, p)


def link(c, cx, cy, L, W, t, ang=-45):
    f = rot(cx, cy, ang)
    fill(c, stadium(L, W).map(f))
    fill(c, stadium(L - 2 * t, W - 2 * t).map(f), hole=True)


@glyph
def connected(c):
    # a link made: two solid links hooked through each other
    L, W, t, o = sm((11.6, 6.8, 2.2, 3.5), (12.0, 7.5, 2.4, 3.5))
    k = o * math.sqrt(0.5)
    link(c, 12 - k, 12 + k, L, W, t)
    link(c, 12 + k, 12 - k, L, W, t)


@glyph
def disconnected(c):
    # a link broken: the two links pulled apart, with the two cut ends marked
    L, W, t, o = sm((9.6, 6.8, 2.2, 6.4), (9.6, 7.5, 2.4, 6.6))
    k = o * math.sqrt(0.5)
    link(c, 12 - k, 12 + k, L, W, t)
    link(c, 12 + k, 12 - k, L, W, t)
    if not S["small"]:
        brush(c, Path(14.4, 14.4).L(16.6, 16.6), 1.8, None, 0.6)
        brush(c, Path(9.6, 9.6).L(7.4, 7.4), 1.8, None, 0.6)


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



@glyph
def home(c):
    # the den: a solid roof, a cut gap, and walls with a carved door
    if not S["small"]:
        fill(c, cpoly([(12, 2.2), (22.4, 10.6), (1.6, 10.6)], [1.0, 0.6, 0.6], snap=False))
        fill(c, cpoly([(4, 11.8), (20, 11.8), (20, 21.5), (4, 21.5)], [0, 0, 1.5, 1.2], snap=False))
        fill(c, circle(12, 17.0, 2.6), hole=True)
        fill(c, cpoly([(9.4, 17.0), (14.6, 17.0), (14.6, 21.6), (9.4, 21.6)], 0, snap=False), hole=True)
    else:
        fill(c, cpoly([(12, 1.5), (22.5, 10.5), (1.5, 10.5)], 0))
        fill(c, cpoly([(4.5, 12), (19.5, 12), (19.5, 22.5), (4.5, 22.5)], 0))
        fill(c, cpoly([(10.5, 15), (13.5, 15), (13.5, 22.5), (10.5, 22.5)], 0), hole=True)


@glyph
def chats(c):
    # a solid speech block with its tail, two lines gouged out
    fill(c, cpoly([(2, 3.5), (22, 3.5), (22, 17), (11.5, 17), (6, 21.8), (6, 17), (2, 17)], [0, 1.5, 1.5, 0, 0, 0, 1.2], snap=False))
    brush(c, Path(6, 8.2).L(18, 8.2), 1.8, 1.8, 0.6, a=0.01, b=0.5, hole=True)
    brush(c, Path(6, 12.4).L(14, 12.4), 1.8, 1.8, 0.6, a=0.01, b=0.5, hole=True)


@glyph
def tools(c):
    # a plug: two pins, a cut body, and a cable that swells like an arm
    fill(c, cpoly([(7, 2), (9.6, 2), (9.6, 7.4), (7, 7.4)], 0.5, snap=False))
    fill(c, cpoly([(14.4, 2), (17, 2), (17, 7.4), (14.4, 7.4)], 0.5, snap=False))
    fill(c, cpoly([(4.5, 8.5), (19.5, 8.5), (19.5, 12.5), (15.5, 16.5), (8.5, 16.5), (4.5, 12.5)], [0, 1, 0, 0.8, 0.8, 0], snap=False))
    brush(c, Path(12, 17.4).C(12, 21.6, 16.5, 22.2, 20.5, 20.2), 3.0, 3.0, 0.8, a=0.01, b=0.35)



@glyph
def win_min(c):
    brush(c, Path(4, 12.5).L(20, 12.5), 2.4, 2.4, 1.0, a=0.01, b=0.45)


@glyph
def win_max(c):
    # a cut frame with the sharp root corner and one chamfer
    fill(c, cpoly([(4, 4), (20, 4), (20, 20), (4, 20)], [0, 3, 0, 0], snap=False))
    fill(c, cpoly([(6, 6.6), (18, 6.6), (18, 18), (6, 18)], [0, 1.2, 0, 0], snap=False), hole=True)


if __name__ == "__main__":
    argv = sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else []
    build(argv[0] if argv else None)
