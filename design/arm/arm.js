/* The living arm. Its taper, band and sucker rows are the numbers of the Blender model.
   It moves like a real octopus arm: a bend travels from the base to the tip with a bell-shaped speed,
   and every part follows on its own spring, so any movement can be changed half way.
   The last stretch is the grip. It always has the same size, the same turn and the same thickness. */
export const INK = '#1C1214', MADDER = '#B4452B', BLUSH = '#E3A48A', SUCKER = '#F3E7D3', KEY = 2.2;
export const clamp = (v, a, b) => Math.min(b, Math.max(a, v));
export const ss = (a, b, x) => { x = clamp((x - a) / (b - a), 0, 1); return x * x * (3 - 2 * x); };
export class Spring {
  constructor(v, w = 14, z = 0.86) { this.x = this.to = v; this.v = 0; this.w = w; this.z = z; }
  step(dt) { this.v += (this.w * this.w * (this.to - this.x) - 2 * this.z * this.w * this.v) * dt; this.x += this.v * dt; }
  set(v) { this.x = this.to = v; this.v = 0; }
  get still() { return Math.abs(this.to - this.x) < 0.15 && Math.abs(this.v) < 3; }
}
const NB = 76, NG = 92, ZONE = 260;
export const N = NB + NG;
export const SEAT = 100;
/* how tightly the grip turns, per pixel, at s pixels from the tip */
export const grip = (s) => (s > SEAT ? (1 - ss(150, 190, s)) / 30 : 1 / 30 + (1 / 17 - 1 / 30) * (1 - s / SEAT) ** 1.3);
/* resting coil, as in the Blender pose "rest" */
export const coil = (tight = 1) => (u) => (u < 0.2 ? 0 : (5.6 + 24 * ((u - 0.2) / 0.8) ** 2.2) * tight);
export class Arm {
  constructor({ x, y, a = Math.PI, L = 640, s = 1, pose = coil() }) {
    this.s = s; this.a = a; this.rx = new Spring(x, 12, 0.92); this.ry = new Spring(y, 12, 0.92); this.L = new Spring(L, 11, 0.95);
    /* g: 0 is an open tip, 1 a closed one. pin: 1 keeps the turning point level while something hangs in it */
    this.g = new Spring(1, 17, 0.8); this.pin = new Spring(0, 24, 1); this.head = a + Math.PI;
    this.k = new Float64Array(N); this.v = new Float64Array(N); this.t = new Float64Array(N); this.n = new Float64Array(N);
    this.front = 1; this.T = 0.5; this.bend = 4;
    this.px = new Float64Array(N + 1); this.py = new Float64Array(N + 1); this.th = new Float64Array(N + 1); this.d = new Float64Array(N + 1);
    this.iSeat = NB + Math.round(NG * (1 - SEAT / ZONE));
    this.suckers = []; let q = 9 * s, c = 0; while (q < 2100) { const r = this.rad(q); this.suckers.push([q, c++ % 2, r * 0.36]); q += r * 0.44; }
    this.suckers.reverse(); this.jump(pose);
  }
  /* half the thickness, s pixels from the tip */
  rad(s) { return this.s * (2.2 + 28.8 * Math.min(1, Math.max(0, s) / (560 * this.s)) ** 0.95); }
  seg(i, L = this.L.x) { const z = ZONE * this.s; return i < NB ? Math.max(1, L - z) / NB : z / NG; }
  turns(f) { const L = this.L.to, out = new Float64Array(N); let p = 0; for (let i = 0; i < N; i++) { const d = this.seg(i, L); out[i] = f((p + d / 2) / L) * (d / L) * N; p += d; } return out; }
  aim(f) { this.n.set(typeof f === 'function' ? this.turns(f) : f); }
  pose(f, T = 0.5, bend = 4) { this.aim(f); this.bend = bend; this.front = 0; this.T = T; }
  jump(f) { if (f) this.aim(f); this.k.set(this.n); this.t.set(this.n); this.v.fill(0); this.front = 1; this.g.set(this.g.to); this.pin.set(this.pin.to); this.shape(); }
  /* the arm from rx, ry whose grip turns over the point x, y, level there (in the direction "head") */
  hook(x, y, rx, ry) {
    const L = this.L.to, z = ZONE * this.s, dz = z / NG, db = Math.max(1, L - z) / NB, out = new Float64Array(N);
    let turn = 0; for (let i = NB; i < N; i++) { out[i] = (grip((N - i - 0.5) * dz / this.s) / this.s) * dz; if (i < this.iSeat) turn += out[i]; }
    const B = [0, 0, 0].map(() => new Float64Array(NB)), S = [0, 0, 0];
    for (let i = 0; i < NB; i++) { const u = (i + 0.5) / NB, p = ss(0.28, 0.46, u), q = ss(0.6, 0.8, u); B[0][i] = 1 - p; B[1][i] = p * (1 - q); B[2][i] = q; for (let j = 0; j < 3; j++) S[j] += B[j][i]; }
    const T = this.head - this.a - turn, third = (a, b) => T - a - b;
    const walk = (a, b) => { const c = third(a, b); let th = this.a, X = rx, Y = ry; for (let i = 0; i < this.iSeat; i++) { th += i < NB ? (a * B[0][i]) / S[0] + (b * B[1][i]) / S[1] + (c * B[2][i]) / S[2] : out[i]; const d = i < NB ? db : dz; X += Math.cos(th) * d; Y += Math.sin(th) * d; } return [X - x, Y - y]; };
    let best = null;
    for (const [a0, b0] of [[0, 0.3], [-0.5, 0.6], [0.5, -0.3], [-1, 1.4], [0.9, 0.9], [-1.2, 0.4]]) {
      let a = a0, b = b0;
      for (let q = 0; q < 26; q++) {
        const [e, f] = walk(a, b), h = 1e-3, [e1, f1] = walk(a + h, b), [e2, f2] = walk(a, b + h);
        const p = (e1 - e) / h, r = (e2 - e) / h, s = (f1 - f) / h, t = (f2 - f) / h, det = p * t - r * s, m = det + (det < 0 ? -1e-4 : 1e-4);
        a = clamp(a - clamp((t * e - r * f) / m, -0.3, 0.3), -2.6, 2.6); b = clamp(b - clamp((p * f - s * e) / m, -0.3, 0.3), -2.6, 2.6);
      }
      const [e, f] = walk(a, b), c = third(a, b), cost = 6 * Math.hypot(e, f) + 20 * (a * a + b * b + c * c);
      if (!best || cost < best[2]) best = [a, b, cost, Math.hypot(e, f)];
    }
    this.miss = best[3]; const [a, b] = best, c = third(a, b);
    for (let i = 0; i < NB; i++) out[i] = (a * B[0][i]) / S[0] + (b * B[1][i]) / S[1] + (c * B[2][i]) / S[2];
    for (let i = 0; i < N; i++) out[i] *= N;
    return out;
  }
  seat() { const i = this.iSeat; return { x: this.px[i], y: this.py[i], r: this.rad(SEAT * this.s) }; }
  along(s) { const i = clamp(Math.round(NB + NG * (1 - s / (ZONE * this.s))), 0, N); return [this.px[i], this.py[i]]; }
  step(dt) {
    this.front = Math.min(1.25, this.front + dt / this.T);
    const p = ss(0, 1, this.front) * 1.12, speed = this.front < 1 ? Math.sin(Math.PI * this.front) : 0;
    for (let i = 0; i < N; i++) {
      const u = (i + 0.5) / N; if (u <= p || this.front >= 1) this.t[i] = this.n[i];
      const bend = speed * this.bend * Math.exp(-(((u - p) / 0.12) ** 2)), w = 17 + 9 * u, z = 0.8;
      this.v[i] += (w * w * (this.t[i] + bend - this.k[i]) - 2 * z * w * this.v[i]) * dt; this.k[i] += this.v[i] * dt;
    }
    this.rx.step(dt); this.ry.step(dt); this.L.step(dt); this.g.step(dt); this.pin.step(dt); this.shape();
  }
  get still() {
    if (this.front < 1 || !this.rx.still || !this.ry.still || !this.L.still || Math.abs(this.g.to - this.g.x) > 0.004 || Math.abs(this.g.v) > 0.03) return false;
    for (let i = 0; i < N; i += 4) if (Math.abs(this.v[i]) > 0.12 || Math.abs(this.t[i] - this.k[i]) > 0.04) return false; return true;
  }
  shape() {
    const open = 0.1 + 0.9 * this.g.x; let fix = 0;
    if (this.pin.x > 0.001) { let sum = 0; for (let i = 0; i < this.iSeat; i++) sum += this.k[i] / N; fix = ((this.head - this.a - sum) / (NB * 0.7)) * this.pin.x; }
    let th = this.a, x = this.rx.x, y = this.ry.x, q = 0; this.px[0] = x; this.py[0] = y; this.th[0] = th; this.d[0] = 0;
    for (let i = 0; i < N; i++) {
      const d = this.seg(i); th += (this.k[i] / N) * (i >= this.iSeat ? open : 1) + (i >= NB * 0.3 && i < NB ? fix : 0);
      x += Math.cos(th) * d; y += Math.sin(th) * d; q += d; this.px[i + 1] = x; this.py[i + 1] = y; this.th[i + 1] = th; this.d[i + 1] = q;
    }
  }
  /* paints the stretch between two points; a later stretch lies over an earlier one */
  draw(c, key = INK, from = 0, to = N) {
    const L = this.d[N], nx = (i) => { const t = i === 0 ? this.th[0] : i === N ? this.th[N] : (this.th[i] + this.th[i + 1]) / 2; return [-Math.sin(t), Math.cos(t)]; };
    const side = (i, o, more) => { const r = o * this.rad(L - this.d[i]) + more, [a, b] = nx(i); return [this.px[i] + a * r, this.py[i] + b * r]; };
    const band = (i, j, o1, m1, o2, m2, col) => { c.fillStyle = col; c.beginPath(); for (let q = i; q <= j; q++) c.lineTo(...side(q, o1, m1)); for (let q = j; q >= i; q--) c.lineTo(...side(q, o2, m2)); c.closePath(); c.fill(); };
    const step = 4, sk = this.suckers; let si = 0;
    while (si < sk.length && L - sk[si][0] + sk[si][2] < this.d[from]) si++;
    for (let i = from; i < to; i += step) {
      const j = Math.min(to, i + step), b = Math.max(from, i - 1), b2 = Math.max(from ? from - 1 : 0, i - 2);
      band(b, j, 1, KEY, -1, -KEY, key);
      if (j === N) for (const [m, col] of [[KEY, key], [0, BLUSH]]) { c.fillStyle = col; c.beginPath(); c.arc(this.px[N], this.py[N], this.rad(0) + m, 0, 7); c.fill(); }
      band(b2, j, 0.1, 0, -1, 0, MADDER); band(b2, j, 1, 0, 0.08, 0, BLUSH);
      for (; si < sk.length; si++) {
        const [s, row, rs] = sk[si], pos = L - s; if (pos < 0) continue;
        if (j === to ? pos > this.d[to] : pos + rs + 1 > this.d[j - 2]) break;
        if (rs < 1.15) continue;
        let q = i; while (q > 0 && this.d[q] > pos) q--; while (q < N - 1 && this.d[q + 1] < pos) q++;
        const m = (pos - this.d[q]) / (this.d[q + 1] - this.d[q]), t = this.th[q + 1], r = this.rad(s) * (row ? 0.8 : 0.28), nX = -Math.sin(t), nY = Math.cos(t);
        const x = this.px[q] + (this.px[q + 1] - this.px[q]) * m + nX * r, y = this.py[q] + (this.py[q + 1] - this.py[q]) * m + nY * r, sq = row ? 0.46 : 0.94;
        c.fillStyle = key; c.beginPath(); c.ellipse(x + nX * 0.6, y + nY * 0.6, rs + 0.6, rs * sq + 0.6, t, 0, 7); c.fill();
        c.fillStyle = SUCKER; c.beginPath(); c.ellipse(x, y, rs, rs * sq, t, 0, 7); c.fill();
        if (rs > 2.6) { c.fillStyle = BLUSH; c.beginPath(); c.ellipse(x, y, rs * 0.22, rs * 0.22 * sq, t, 0, 7); c.fill(); }
      }
    }
  }
}
/* ---- one shape for everything the arm holds: a tag with a tab and an eyelet ---- */
const soft = (pts) => { const n = pts.length; let d = ''; pts.forEach(([x, y, r], i) => { const a = pts[(i + n - 1) % n], b = pts[(i + 1) % n], la = Math.hypot(a[0] - x, a[1] - y) || 1, lb = Math.hypot(b[0] - x, b[1] - y) || 1, q = Math.min(r, la / 2, lb / 2); const p = (o, l) => `${(x + ((o[0] - x) * q) / l).toFixed(2)} ${(y + ((o[1] - y) * q) / l).toFixed(2)}`; d += `${i ? 'L' : 'M'}${p(a, la)}Q${x.toFixed(2)} ${y.toFixed(2)} ${p(b, lb)}`; }); return d + 'Z'; };
/* t is how much of the tab is out, z its scale */
export const tagTop = (w, h, t, z = 1) => soft(t < 0.02 ? [[0, 0, 10], [w, 0, 10], [w, h, 10], [0, h, 10]] : [[0, 0, 10], [w / 2 - 50 * z, 0, 12], [w / 2 - 36 * z, -30 * t * z, 12], [w / 2 + 36 * z, -30 * t * z, 12], [w / 2 + 50 * z, 0, 12], [w, 0, 10], [w, h, 10], [0, h, 10]]);
export const tagLeft = (w, h, t) => soft(t < 0.02 ? [[0, 0, 10], [w, 0, 10], [w, h, 10], [0, h, 10]] : [[0, 0, 10], [w, 0, 10], [w, h, 10], [0, h, 10], [-28 * t, h - 9 * t, 11], [-28 * t, 9 * t, 11]]);
