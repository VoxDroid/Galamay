"""Export the Galamay UI glyphs from galamay-icons.blend to SVG.

    blender -b design/icons/galamay-icons.blend --python design/icons/export_icons.py

Every collection holding inked curves becomes design/icons/out/<collection>.svg:
one <path fill="currentColor"> in a 0 0 24 24 viewBox, nonzero fill, no ids,
no inline colours, no metadata. Strokes are turned into filled outlines here,
so the arm's taper (width w0 at the root, w1 at the tip) survives in any
renderer; a stroke with a middle width wm swells like a brush (see widths()).
See author_icons.py for what the custom properties mean.
"""
import math
import os

import bpy
from mathutils.geometry import interpolate_bezier

OUT = bpy.path.abspath("//out")
TOL = 0.012  # simplification tolerance, glyph units


def sample(spline):
    bps = list(spline.bezier_points)
    pairs = list(zip(bps[:-1], bps[1:]))
    if spline.use_cyclic_u:
        pairs.append((bps[-1], bps[0]))
    pts = []
    for a, b in pairs:
        approx = (a.co - a.handle_right).length + (a.handle_right - b.handle_left).length + (b.handle_left - b.co).length
        n = max(4, math.ceil(approx * 3))
        seg = interpolate_bezier(a.co, a.handle_right, b.handle_left, b.co, n + 1)
        pts.extend((p.x, -p.y) for p in seg[:-1])
    if not spline.use_cyclic_u:
        pts.append((bps[-1].co.x, -bps[-1].co.y))
    clean = [pts[0]]
    for p in pts[1:]:
        if math.dist(p, clean[-1]) > 1e-4:
            clean.append(p)
    if spline.use_cyclic_u and math.dist(clean[0], clean[-1]) < 1e-4:
        clean.pop()
    return clean


def unit(v):
    d = math.hypot(*v) or 1.0
    return (v[0] / d, v[1] / d)


def side(pts, half, s, closed):
    """Offset one side (s=+1 left, -1 right) with round outer joins and mitred inner joins."""
    n = len(pts)
    out = []
    for i in range(n):
        p = pts[i]
        has_in = closed or i > 0
        has_out = closed or i < n - 1
        d_in = unit((p[0] - pts[i - 1][0], p[1] - pts[i - 1][1])) if has_in else None
        d_out = unit((pts[(i + 1) % n][0] - p[0], pts[(i + 1) % n][1] - p[1])) if has_out else None
        d_in = d_in or d_out
        d_out = d_out or d_in
        n_in = (-d_in[1] * s, d_in[0] * s)
        n_out = (-d_out[1] * s, d_out[0] * s)
        h = half[i]
        cosang = max(-1.0, min(1.0, d_in[0] * d_out[0] + d_in[1] * d_out[1]))
        turn = math.acos(cosang)
        if turn < math.radians(18):
            b = unit((n_in[0] + n_out[0], n_in[1] + n_out[1]))
            k = h / max(0.5, math.cos(turn / 2))
            out.append((p[0] + b[0] * k, p[1] + b[1] * k))
        elif n_in[0] * d_out[0] + n_in[1] * d_out[1] < 0:  # this side is the outside of the bend
            a0 = math.atan2(n_in[1], n_in[0])
            a1 = math.atan2(n_out[1], n_out[0])
            da = (a1 - a0 + math.pi) % (2 * math.pi) - math.pi
            steps = max(2, int(abs(da) / math.radians(15)))
            for j in range(steps + 1):
                a = a0 + da * j / steps
                out.append((p[0] + math.cos(a) * h, p[1] + math.sin(a) * h))
        else:
            b = unit((n_in[0] + n_out[0], n_in[1] + n_out[1]))
            k = min(h / max(0.2, math.cos(turn / 2)), 2.5 * h)
            out.append((p[0] + b[0] * k, p[1] + b[1] * k))
    return out


def cap(p, d, h):
    """Round cap at p facing direction d, from the left side round to the right side."""
    a0 = math.atan2(d[0], -d[1])  # angle of the left normal
    return [(p[0] + math.cos(a0 - math.pi * j / 10) * h, p[1] + math.sin(a0 - math.pi * j / 10) * h) for j in range(1, 10)]


def smooth(t):
    t = max(0.0, min(1.0, t))
    return t * t * (3 - 2 * t)


def widths(pts, w0, w1, wm=None, a=0.3, b=0.7):
    """Half-widths along the stroke. Two widths: an even taper from w0 to w1.
    With wm: the brush swells from w0 to wm over [0, a], holds, then goes to w1 over [b, 1]."""
    acc = [0.0]
    for p, q in zip(pts[:-1], pts[1:]):
        acc.append(acc[-1] + math.dist(p, q))
    tot = acc[-1] or 1.0
    res = []
    for d in acc:
        u = d / tot
        if wm is None:
            w = w0 + (w1 - w0) * smooth(u)
        elif u < a:
            w = w0 + (wm - w0) * smooth(u / a)
        elif u > b:
            w = wm + (w1 - wm) * smooth((u - b) / (1 - b))
        else:
            w = wm
        res.append(w / 2)
    return res


def area(loop):
    return sum(loop[i][0] * loop[(i + 1) % len(loop)][1] - loop[(i + 1) % len(loop)][0] * loop[i][1] for i in range(len(loop))) / 2


def oriented(loop, positive):
    return loop if (area(loop) > 0) == positive else loop[::-1]


def rdp(pts, tol):
    if len(pts) < 3:
        return pts
    a, b = pts[0], pts[-1]
    dx, dy = b[0] - a[0], b[1] - a[1]
    L = math.hypot(dx, dy) or 1e-9
    idx, dmax = 0, -1.0
    for i in range(1, len(pts) - 1):
        d = abs(dy * pts[i][0] - dx * pts[i][1] + b[0] * a[1] - b[1] * a[0]) / L
        if d > dmax:
            idx, dmax = i, d
    if dmax <= tol:
        return [a, b]
    return rdp(pts[: idx + 1], tol)[:-1] + rdp(pts[idx:], tol)


def simplify_closed(loop):
    # split at the point farthest from the first so RDP has two open runs
    far = max(range(len(loop)), key=lambda i: math.dist(loop[0], loop[i]))
    a = rdp(loop[: far + 1], TOL)
    b = rdp(loop[far:] + [loop[0]], TOL)
    return a[:-1] + b[:-1]


def loops_for(ob):
    hole = bool(ob.get("hole", 0))
    res = []
    for sp in ob.data.splines:
        pts = sample(sp)
        if ob.get("fill"):
            res.append(oriented(pts, not hole))
        elif "w" in ob:
            half = [ob["w"] / 2] * len(pts)
            left, right = side(pts, half, 1, True), side(pts, half, -1, True)
            outer, inner = (left, right) if abs(area(left)) > abs(area(right)) else (right, left)
            res.append(oriented(outer, not hole))
            res.append(oriented(inner, hole))
        else:
            half = widths(pts, ob["w0"], ob["w1"], ob.get("wm"), ob.get("a", 0.3), ob.get("b", 0.7))
            left, right = side(pts, half, 1, False), side(pts, half, -1, False)
            d_end = unit((pts[-1][0] - pts[-2][0], pts[-1][1] - pts[-2][1]))
            d_start = unit((pts[0][0] - pts[1][0], pts[0][1] - pts[1][1]))
            end_cap = [] if ob.get("cap1") == "flat" else cap(pts[-1], d_end, half[-1])
            start_cap = [] if ob.get("cap0") == "flat" else cap(pts[0], d_start, half[0])
            loop = left + end_cap + right[::-1] + start_cap
            res.append(oriented(loop, not hole))
    return res


def fmt(v):
    s = f"{v:.2f}".rstrip("0").rstrip(".")
    return "0" if s in ("-0", "") else s


def to_d(loops):
    parts = []
    for lp in loops:
        lp = simplify_closed(lp)
        parts.append("M" + " ".join(f"{fmt(x)} {fmt(y)}" for x, y in lp) + "Z")
    return "".join(parts)


def export():
    os.makedirs(OUT, exist_ok=True)
    written = []
    for coll in bpy.data.collections:
        obs = [o for o in coll.objects if o.type == "CURVE" and any(k in o for k in ("w", "w0", "fill"))]
        if not obs:
            continue
        obs.sort(key=lambda o: o.name)
        loops = []
        for o in obs:
            loops += loops_for(o)
        px = 16 if coll.name.endswith("-16") else 24
        svg = (f'<svg xmlns="http://www.w3.org/2000/svg" width="{px}" height="{px}" viewBox="0 0 24 24">'
               f'<path fill="currentColor" d="{to_d(loops)}"/></svg>\n')
        path = os.path.join(OUT, coll.name + ".svg")
        with open(path, "w", encoding="utf-8", newline="\n") as f:
            f.write(svg)
        written.append(coll.name)
    print("exported", len(written), "glyphs to", OUT)
    return written


if __name__ == "__main__":
    export()
