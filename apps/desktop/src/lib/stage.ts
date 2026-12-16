// Moves the arm and the tag it holds. One clock drives everything and stops
// when nothing moves, so a window at rest costs nothing.
//
// The arm only shows what is waiting: it never carries an answer, and it
// never crosses an open question (Stage.svelte sees to that). Any movement
// can be cut short by the next one.
import { Arm, INK, KEY, N, SEAT, Spring, clamp, coil, ss, tagTop } from '../generated/arm/arm.js';

/** How wide the tag is while the arm holds it. */
export const TAG_WIDTH = 216;
const WAIT_WIDTH = 186;
const RAD = Math.PI / 180;
const STEP = 0.0042;

export interface Rect {
  x: number;
  y: number;
  w: number;
  h: number;
}

/** Where the arm and the tag rest. */
export type Rest =
  | { kind: 'coil'; y: number }
  | { kind: 'hold'; x: number; y: number }
  | { kind: 'wait'; x: number; y: number }
  | { kind: 'none' };

export interface StageParts {
  back: HTMLCanvasElement;
  front: HTMLCanvasElement;
  tag: HTMLElement;
  shade: SVGPathElement;
  body: SVGPathElement;
  eyelet: SVGGElement;
  label: HTMLElement;
}

interface Later {
  test: () => boolean;
  by: number;
  go: () => void;
}

export class Stage {
  /** Nothing moves: every change is drawn in its end state. */
  calm = false;
  private readonly parts: StageParts;
  private readonly back: CanvasRenderingContext2D | null;
  private readonly front: CanvasRenderingContext2D | null;
  private width = 0;
  private height = 0;
  private dpr = 1;
  private readonly arm: Arm;
  private readonly x = new Spring(0, 15, 0.82);
  private readonly y = new Spring(0, 15, 0.82);
  private readonly w = new Spring(TAG_WIDTH, 16, 0.88);
  private readonly h = new Spring(120, 16, 0.88);
  private readonly r = new Spring(0, 16, 0.95);
  /** The tag's height while the arm holds it, from its text. */
  private tagHeight = 120;
  private cardWidth = 600;
  private shown = false;
  private held = false;
  private chase = false;
  private opening = false;
  private target = { x: 0, y: 0 };
  private rest: Rest = { kind: 'none' };
  // The tag hangs from the grip: a pendulum driven by how the grip moves.
  private angle = 0;
  private spin = 0;
  private offX = 0;
  private offY = 0;
  private gripX = 0;
  private gripV = 0;
  private later: Later[] = [];
  private frame = 0;
  private last = 0;
  private pointerNear = false;
  private readonly tabHeight: number;

  constructor(parts: StageParts) {
    this.parts = parts;
    this.back = parts.back.getContext('2d');
    this.front = parts.front.getContext('2d');
    this.arm = new Arm({ x: 2400, y: 300, L: 560 });
    this.tabHeight = 30 + this.arm.rad(SEAT) + KEY + 2;
  }

  /** Whether a movement is under way. */
  get moving(): boolean {
    return this.frame !== 0;
  }

  get hasTag(): boolean {
    return this.shown;
  }

  resize(width: number, height: number): void {
    const first = this.width === 0;
    this.width = width;
    this.height = height;
    this.dpr = Math.min(2, window.devicePixelRatio || 1);
    for (const c of [this.parts.back, this.parts.front]) {
      c.width = Math.round(width * this.dpr);
      c.height = Math.round(height * this.dpr);
    }
    if (first) {
      this.arm.rx.set(width + 680);
      this.arm.shape();
    }
    this.paint();
  }

  stop(): void {
    if (this.frame) cancelAnimationFrame(this.frame);
    this.frame = 0;
    this.later = [];
  }

  /** The height of the tag's text at a width. */
  private measure(width: number): void {
    this.parts.label.style.width = `${width}px`;
    // A hidden tag has no height; show it for the measure only.
    const { tag } = this.parts;
    const was = tag.hidden;
    tag.hidden = false;
    this.tagHeight = this.parts.label.offsetHeight || this.tagHeight;
    tag.hidden = was;
  }

  /** How tall the tag is while it waits under the menu. */
  get waitHeight(): number {
    this.measure(WAIT_WIDTH);
    return this.tagHeight;
  }

  /** Goes to rest somewhere. A tag that is not on the stage comes in with the arm. */
  settle(rest: Rest, withTag: boolean): void {
    this.rest = rest;
    this.opening = false;
    this.later = [];
    this.arm.g.w = 17;
    if (withTag) this.measure(rest.kind === 'wait' ? WAIT_WIDTH : TAG_WIDTH);
    if (!withTag && this.shown) {
      this.dismiss();
      return;
    }
    if (withTag && !this.shown && rest.kind === 'hold') this.enter();
    this.toRest();
  }

  private toRest(): void {
    const { rest } = this;
    if (rest.kind === 'coil') {
      this.arm.rx.to = this.width + 24;
      this.arm.ry.to = rest.y;
      this.arm.L.to = 640;
      this.arm.g.to = 1;
      this.arm.pose(coil(), 0.55);
    } else if (rest.kind === 'hold') {
      this.reach(rest.x, rest.y, rest.y + 150);
      this.w.to = TAG_WIDTH;
      this.h.to = this.tagHeight;
      if (!this.held) this.chase = true;
    } else if (rest.kind === 'wait') {
      this.chase = false;
      const { x, y } = rest;
      if (!this.shown) {
        this.show();
        this.w.set(WAIT_WIDTH);
        this.h.set(this.tagHeight);
        this.x.set(x);
        this.y.set(this.height + 60);
        this.r.set(0);
      }
      this.letGo(() => {
        this.w.to = WAIT_WIDTH;
        this.h.to = this.tagHeight;
        this.x.to = x;
        this.y.to = y;
        this.r.to = -2;
        this.away();
        this.wake();
      });
    } else this.away();
    this.wake();
  }

  /** The tag opens into the question's card and is gone; the card is under it. */
  open(card: Rect): void {
    if (!this.shown) return;
    this.later = [];
    this.chase = false;
    this.opening = true;
    this.rest = { kind: 'none' };
    this.cardWidth = Math.max(card.w, TAG_WIDTH + 1);
    if (this.calm) {
      this.hide();
      this.away();
      this.wake();
      return;
    }
    this.letGo(() => {
      this.x.to = card.x;
      this.y.to = card.y;
      this.w.to = card.w;
      this.h.to = card.h;
      this.r.to = 0;
      this.away();
      this.when(
        () => this.w.x > TAG_WIDTH + (this.cardWidth - TAG_WIDTH) * 0.96,
        320,
        () => this.hide(),
      );
    });
  }

  /** The answered card becomes a tag, and the arm takes it into the menu, or off when `into` is null. */
  carry(card: Rect, into: Rect | null, arrived: () => void): void {
    this.later = [];
    this.opening = false;
    this.chase = false;
    if (this.calm || card.w < TAG_WIDTH) {
      this.hide();
      this.away();
      this.wake();
      if (into) arrived();
      return;
    }
    this.show();
    this.measure(TAG_WIDTH);
    this.held = false;
    this.arm.pin.to = 0;
    this.rest = { kind: 'none' };
    this.cardWidth = Math.max(card.w, TAG_WIDTH + 1);
    this.x.set(card.x);
    this.y.set(card.y);
    this.w.set(card.w);
    this.h.set(card.h);
    this.r.set(0);
    this.w.to = TAG_WIDTH;
    this.h.to = this.tagHeight;
    const gx = clamp(card.x + card.w / 2, TAG_WIDTH / 2 + 20, this.width - TAG_WIDTH / 2 - 40);
    const gy = clamp(card.y + 58, 64 + this.tabHeight, this.height - this.tagHeight - 40);
    this.x.to = gx - TAG_WIDTH / 2;
    this.y.to = gy;
    this.reach(gx, gy - this.tabHeight, gy + 170, 0.4);
    this.when(
      () => this.there(),
      900,
      () => {
        this.take();
        this.when(
          () => this.arm.g.x > 0.6,
          220,
          () => {
            if (into) this.drop(into, arrived);
            else this.leave();
          },
        );
      },
    );
  }

  private drop(into: Rect, arrived: () => void): void {
    this.reach(TAG_WIDTH / 2 + 34, Math.max(98, into.y - 30), into.y + 190, 0.5, 1);
    this.when(
      () => this.arm.front >= 1 && Math.abs(this.arm.L.to - this.arm.L.x) < 30,
      800,
      () =>
        this.letGo(() => {
          this.x.to = into.x + 12;
          this.y.to = into.y + 14;
          this.w.to = 22;
          this.h.to = 22;
          this.r.to = 0;
          this.away();
          this.when(
            () => this.w.x < 34,
            420,
            () => {
              this.hide();
              arrived();
            },
          );
        }),
    );
  }

  /** Gone at once: an open question is on the page, and nothing may cross it. */
  clear(): void {
    this.later = [];
    this.rest = { kind: 'none' };
    this.hide();
    this.away();
    this.wake();
  }

  /** The question went away without an answer here: the tag goes with it. */
  private dismiss(): void {
    if (this.calm || !this.held) {
      this.hide();
      this.toRest();
      return;
    }
    this.leave(() => this.toRest());
  }

  private leave(then: () => void = () => undefined): void {
    this.away();
    this.when(
      () => this.x.x > this.width + 20,
      900,
      () => {
        this.hide();
        then();
      },
    );
  }

  /** The resting arm loosens when the pointer comes close. */
  pointer(x: number, y: number): void {
    if (this.calm || this.rest.kind !== 'coil' || this.shown) return;
    const [ax, ay] = this.arm.along(150);
    const near = Math.hypot(x - ax, y - ay) < 190;
    if (near === this.pointerNear) return;
    this.pointerNear = near;
    const rest = coil();
    this.arm.pose(near ? (u) => rest(u) * (1 - 0.52 * ss(0.35, 1, u)) : rest, near ? 0.32 : 0.6);
    this.wake();
  }

  private show(): void {
    this.shown = true;
    this.parts.tag.hidden = false;
  }

  private hide(): void {
    this.shown = false;
    this.held = false;
    this.chase = false;
    this.opening = false;
    this.arm.pin.to = 0;
    this.parts.tag.hidden = true;
  }

  /** Comes in from the right with the tag already in the grip. */
  private enter(): void {
    const { width } = this;
    this.show();
    this.w.set(TAG_WIDTH);
    this.h.set(this.tagHeight);
    this.arm.L.set(560);
    this.arm.rx.set(width + 480);
    this.arm.ry.set(268);
    this.arm.g.set(1);
    this.arm.pin.set(1);
    this.arm.jump(this.arm.hook(width + 170, 118, width + 480, 268));
    this.angle = this.spin = this.offX = this.offY = 0;
    this.gripX = this.arm.seat().x;
    this.gripV = 0;
    this.held = true;
    this.chase = false;
    this.hang(0.001);
  }

  private away(): void {
    this.arm.L.to = 560;
    this.arm.rx.to = this.width + (this.held ? 900 : 680);
    if (!this.held) {
      this.arm.g.to = 1;
      this.arm.pose(coil(0.8), 0.5);
    }
  }

  /** x, y is where the grip turns over the tag's tab; the arm comes from the right at the height ry. */
  private reach(x: number, y: number, ry: number, time = 0.5, bend = 2): void {
    const { arm } = this;
    arm.rx.to = this.width + 24;
    arm.ry.to = ry;
    arm.L.to = clamp(Math.hypot(this.width + 24 - x, ry - y) * 1.05 + 190, 400, 2600);
    if (!this.held) arm.g.to = 0;
    this.target = { x, y };
    arm.pose(arm.hook(x, y, this.width + 24, ry), time, bend);
    this.wake();
  }

  /** The open tip stands over the tab: now it can close. */
  private there(): boolean {
    const s = this.arm.seat();
    return this.arm.front >= 0.9 && Math.hypot(s.x - this.x.x - this.w.x / 2, s.y - this.y.x + this.tabHeight) < 9;
  }

  private take(): void {
    const s = this.arm.seat();
    this.angle = -this.r.x * RAD;
    this.spin = 0;
    this.offX = this.x.x + this.w.x / 2 - s.x;
    this.offY = this.y.x - this.tabHeight - s.y;
    this.gripX = s.x;
    this.gripV = 0;
    this.held = true;
    this.chase = false;
    this.arm.g.to = 1;
    this.arm.pin.to = 1;
  }

  /** The tip opens first; then the tag is free. */
  private letGo(go: () => void): void {
    if (!this.held || this.calm) {
      this.held = false;
      this.arm.g.to = 1;
      this.arm.pin.to = 0;
      go();
      return;
    }
    this.arm.g.w = 30;
    this.arm.g.to = 0;
    this.when(
      () => this.arm.g.x < 0.22,
      160,
      () => {
        this.held = false;
        this.arm.pin.to = 0;
        this.arm.g.w = 17;
        go();
      },
    );
  }

  private hang(d: number): void {
    const s = this.arm.seat();
    const v = (s.x - this.gripX) / d;
    const push = clamp((v - this.gripV) / d, -5200, 5200);
    this.gripX = s.x;
    this.gripV += (v - this.gripV) * Math.min(1, d * 60);
    this.spin += (-70 * Math.sin(this.angle) - 6.5 * this.spin - (push / 330) * Math.cos(this.angle)) * d;
    this.spin = clamp(this.spin, -4, 4);
    this.angle = clamp(this.angle + this.spin * d, -0.24, 0.24);
    const k = Math.exp(-d * 11);
    this.offX *= k;
    this.offY *= k;
    this.x.x = this.x.to = s.x + this.offX - this.w.x / 2;
    this.y.x = this.y.to = s.y + this.offY + this.tabHeight;
    this.r.x = this.r.to = -this.angle / RAD;
    this.r.v = 0;
  }

  private when(test: () => boolean, ms: number, go: () => void): void {
    this.later.push({ test, by: performance.now() + ms, go });
    this.wake();
  }

  private wake(): void {
    if (this.calm) {
      this.jump();
      return;
    }
    if (this.frame) return;
    this.last = performance.now();
    this.frame = requestAnimationFrame((t) => this.tick(t));
  }

  /** Straight to the end state. */
  private jump(): void {
    if (this.frame) cancelAnimationFrame(this.frame);
    this.frame = 0;
    if (this.chase) this.held = true;
    this.chase = false;
    this.angle = this.spin = this.offX = this.offY = 0;
    this.arm.g.to = 1;
    this.arm.pin.to = this.held ? 1 : 0;
    for (const s of [this.arm.rx, this.arm.ry, this.arm.L, this.x, this.y, this.w, this.h, this.r]) s.set(s.to);
    this.arm.jump();
    if (this.held) {
      this.gripX = this.arm.seat().x;
      this.gripV = 0;
      this.hang(1);
      this.angle = this.spin = 0;
      this.r.set(0);
    }
    this.paint();
  }

  private tick(now: number): void {
    this.frame = 0;
    const dt = clamp((now - this.last) / 1000, 0, 0.05);
    this.last = now;
    const n = Math.max(1, Math.ceil(dt / STEP));
    const d = Math.max(dt / n, 1e-5);
    for (let i = 0; i < n; i++) {
      this.arm.step(d);
      if (this.held) this.hang(d);
      else {
        if (this.chase) {
          this.x.to = this.target.x - this.w.x / 2;
          this.y.to = this.target.y + this.tabHeight;
          this.r.to = 0;
          if (this.there()) this.take();
        }
        this.x.step(d);
        this.y.step(d);
        this.r.step(d);
      }
      this.w.step(d);
      this.h.step(d);
    }
    for (const q of [...this.later]) {
      if (!this.later.includes(q) || !(q.test() || now > q.by)) continue;
      this.later = this.later.filter((x) => x !== q);
      q.go();
    }
    const tagStill = this.held
      ? Math.abs(this.angle) < 0.004 && Math.abs(this.spin) < 0.03 && Math.abs(this.offX) + Math.abs(this.offY) < 0.3
      : this.x.still && this.y.still && Math.abs(this.r.to - this.r.x) < 0.05 && Math.abs(this.r.v) < 0.4;
    const still = this.arm.still && !this.chase && this.later.length === 0 && this.w.still && this.h.still && (tagStill || !this.shown);
    if (still && !this.held) for (const s of [this.x, this.y, this.w, this.h]) s.set(Math.round(s.to));
    this.paint();
    // Something above may already have asked for the next frame.
    if (!still && this.frame === 0) this.frame = requestAnimationFrame((t) => this.tick(t));
  }

  private paint(): void {
    const { arm, parts, width, height, dpr } = this;
    for (const c of [this.back, this.front]) {
      c?.setTransform(dpr, 0, 0, dpr, 0, 0);
      c?.clearRect(0, 0, width, height);
    }
    if (this.back && this.front && arm.rx.x - arm.L.x < width + 60) {
      // Up to its turning point the arm is behind the tag; from there on its tip is in front.
      const cut = this.held ? arm.iSeat : N;
      arm.draw(this.back, INK, 0, cut);
      if (cut < N) arm.draw(this.front, INK, cut, N);
    }
    if (!this.shown) return;
    const w = Math.max(8, this.w.x);
    const h = Math.max(8, this.h.x);
    const small = Math.min(1, w / WAIT_WIDTH);
    parts.label.style.width = `${clamp(w, WAIT_WIDTH, TAG_WIDTH)}px`;
    const wide = Math.max(0, (w - TAG_WIDTH) / (this.cardWidth - TAG_WIDTH));
    const tab = 1 - ss(0, 0.3, wide);
    const shape = tagTop(w, h, tab, small);
    parts.shade.setAttribute('d', shape);
    parts.body.setAttribute('d', shape);
    parts.eyelet.setAttribute('transform', `translate(${w / 2} ${-13 * tab * small}) scale(${Math.max(0.001, tab * small)})`);
    parts.tag.style.width = `${w}px`;
    parts.tag.style.height = `${h}px`;
    parts.tag.style.transform = `translate(${this.x.x}px, ${this.y.x}px) rotate(${this.r.x}deg)`;
    parts.tag.style.transformOrigin = `50% ${-this.tabHeight}px`;
    // While it opens the tag fades off the card, which is already there.
    parts.tag.style.opacity = String(this.opening ? 1 - ss(0.35, 0.9, wide) : 1);
    parts.label.style.opacity = String(1 - ss(0.05, 0.42, wide));
    parts.label.style.transform = `scale(${Math.min(1, w / WAIT_WIDTH)})`;
  }
}
