// The arm and the tag it holds: where the tag comes to rest, that the arm
// goes still again, and that a movement can be cut short by the next one.
// jsdom paints nothing, so the canvases only note what they were asked to do.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { Stage, TAG_WIDTH } from '../../src/lib/stage.ts';

const SVG = 'http://www.w3.org/2000/svg';
const card = { x: 100, y: 100, w: 600, h: 300 };
const into = { x: 20, y: 400, w: 120, h: 40 };
const hold = { kind: 'hold', x: 400, y: 200 } as const;

function pen() {
  return { fillStyle: '', setTransform: vi.fn(), clearRect: vi.fn(), beginPath: vi.fn(), lineTo: vi.fn(), closePath: vi.fn(), fill: vi.fn(), arc: vi.fn(), ellipse: vi.fn() };
}

function build(textHeight = 90, painted = true) {
  const pens = { back: pen(), front: pen() };
  const canvas = (p: ReturnType<typeof pen>): HTMLCanvasElement => {
    const c = document.createElement('canvas');
    c.getContext = (() => (painted ? p : null)) as unknown as HTMLCanvasElement['getContext'];
    return c;
  };
  const tag = document.createElement('button');
  tag.hidden = true;
  const label = document.createElement('span');
  Object.defineProperty(label, 'offsetHeight', { get: () => (tag.hidden ? 0 : textHeight) });
  const parts = {
    back: canvas(pens.back),
    front: canvas(pens.front),
    tag,
    label,
    shade: document.createElementNS(SVG, 'path'),
    body: document.createElementNS(SVG, 'path'),
    eyelet: document.createElementNS(SVG, 'g'),
  };
  const stage = new Stage(parts);
  stage.resize(1000, 700);
  return { stage, tag, parts, pens };
}

/** Where the tag is drawn. */
function place(tag: HTMLElement): { x: number; y: number; turn: number; w: number; h: number } {
  const m = /translate\(([-\d.e]+)px, ([-\d.e]+)px\) rotate\(([-\d.e]+)deg\)/.exec(tag.style.transform);
  if (!m) throw new Error(`not placed: ${tag.style.transform}`);
  return { x: Number(m[1]), y: Number(m[2]), turn: Number(m[3]), w: parseFloat(tag.style.width), h: parseFloat(tag.style.height) };
}

const run = (ms: number): void => void vi.advanceTimersByTime(ms);

/** Runs until nothing moves; a window at rest must cost nothing. */
function untilStill(stage: Stage): void {
  for (let i = 0; i < 100 && stage.moving; i += 1) run(100);
  expect(stage.moving).toBe(false);
}

/** Runs frame by frame until something is so, and says that it came to be. */
function until(test: () => boolean): void {
  for (let i = 0; i < 600 && !test(); i += 1) run(16);
  expect(test()).toBe(true);
}

const heldAtRest = (tag: HTMLElement): void => {
  const at = place(tag);
  expect(Math.abs(at.x + at.w / 2 - hold.x)).toBeLessThan(25);
  expect(at.y).toBeGreaterThan(hold.y);
  expect(at.y).toBeLessThan(hold.y + 90);
};

beforeEach(() => {
  vi.useFakeTimers({ toFake: ['requestAnimationFrame', 'cancelAnimationFrame', 'performance'] });
});
afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

describe('The arm without movement', () => {
  const calm = (height?: number) => {
    const made = build(height);
    made.stage.calm = true;
    return made;
  };

  it('draws sharp on a dense screen, but never more than twice over', () => {
    vi.stubGlobal('devicePixelRatio', 3);
    expect(calm().parts.back.width).toBe(2000);
    vi.stubGlobal('devicePixelRatio', 0);
    expect(calm().parts.front.width).toBe(1000);
  });

  it('holds the tag where asked, as tall as its words, at once', () => {
    const { stage, tag, pens } = calm(90);
    stage.settle(hold, true);
    expect(tag.hidden).toBe(false);
    expect(stage.hasTag).toBe(true);
    expect(stage.moving).toBe(false);
    heldAtRest(tag);
    expect(place(tag).h).toBe(90);
    expect(place(tag).w).toBe(TAG_WIDTH);
    // The tip lies over the tag.
    expect(pens.front.fill).toHaveBeenCalled();
  });

  it('keeps the height it had when the words cannot be measured', () => {
    const { stage, tag } = calm(0);
    stage.settle(hold, true);
    expect(place(tag).h).toBe(120);
    expect(stage.waitHeight).toBe(120);
  });

  it('lays a waiting tag under the menu', () => {
    const { stage, tag } = calm();
    stage.settle({ kind: 'wait', x: 15, y: 500 }, true);
    expect(tag.style.transform).toBe('translate(15px, 500px) rotate(-2deg)');
    expect(tag.style.width).toBe('186px');
    expect(stage.waitHeight).toBe(90);
  });

  it('takes the tag away when its question is gone, when the page clears it, and when its card opens', () => {
    for (const end of [(s: Stage) => s.settle(hold, false), (s: Stage) => s.clear(), (s: Stage) => s.open(card), (s: Stage) => s.settle({ kind: 'none' }, false)]) {
      const { stage, tag } = calm();
      stage.settle(hold, true);
      end(stage);
      expect(tag.hidden).toBe(true);
      expect(stage.hasTag).toBe(false);
      expect(stage.moving).toBe(false);
    }
  });

  it('opens nothing when it holds nothing', () => {
    const { stage, tag } = calm();
    stage.open(card);
    expect(tag.hidden).toBe(true);
  });

  it('says at once that an answered card arrived, and only where there is somewhere to put it', () => {
    const { stage, tag } = calm();
    const arrived = vi.fn();
    stage.carry(card, into, arrived);
    expect(arrived).toHaveBeenCalledTimes(1);
    stage.carry(card, null, arrived);
    expect(arrived).toHaveBeenCalledTimes(1);
    expect(tag.hidden).toBe(true);
  });

  it('keeps a tag it cannot draw on a machine without canvas drawing', () => {
    const { stage, tag } = build(90, false);
    stage.calm = true;
    stage.settle(hold, true);
    expect(tag.hidden).toBe(false);
    heldAtRest(tag);
  });
});

describe('The arm in movement', () => {
  it('brings the tag in from the right and then costs nothing', () => {
    const { stage, tag, pens } = build();
    stage.settle(hold, true);
    expect(tag.hidden).toBe(false);
    expect(stage.moving).toBe(true);
    run(16);
    const from = place(tag).x;
    expect(from).toBeGreaterThan(hold.x);
    untilStill(stage);
    heldAtRest(tag);
    const drawn = pens.back.fill.mock.calls.length;
    run(1000);
    expect(pens.back.fill.mock.calls.length).toBe(drawn);
  });

  it('takes the tag out to the right when its question is gone', () => {
    const { stage, tag } = build();
    stage.settle(hold, true);
    untilStill(stage);
    stage.settle({ kind: 'coil', y: 300 }, false);
    let furthest = 0;
    for (let i = 0; i < 300 && !tag.hidden; i += 1) {
      run(16);
      furthest = Math.max(furthest, place(tag).x);
    }
    expect(tag.hidden).toBe(true);
    expect(furthest).toBeGreaterThan(700);
    untilStill(stage);
  });

  it('opens the tag into the card and leaves nothing over it', () => {
    const { stage, tag } = build();
    stage.settle(hold, true);
    untilStill(stage);
    stage.open(card);
    let widest = 0;
    for (let i = 0; i < 300 && !tag.hidden; i += 1) {
      run(16);
      widest = Math.max(widest, place(tag).w);
    }
    expect(widest).toBeGreaterThan(500);
    expect(tag.hidden).toBe(true);
    untilStill(stage);
  });

  it('takes an answered card into the menu, and says once that it arrived', () => {
    const { stage, tag } = build();
    const arrived = vi.fn();
    stage.carry(card, into, arrived);
    expect(tag.hidden).toBe(false);
    until(() => arrived.mock.calls.length > 0);
    expect(tag.hidden).toBe(true);
    untilStill(stage);
    expect(arrived).toHaveBeenCalledTimes(1);
  });

  it('takes a card that was not allowed off the page, into nothing', () => {
    const { stage, tag } = build();
    const arrived = vi.fn();
    stage.carry(card, null, arrived);
    let furthest = 0;
    const shown = (): boolean => !tag.hidden;
    for (let i = 0; i < 400 && shown(); i += 1) {
      run(16);
      if (shown()) furthest = Math.max(furthest, place(tag).x);
    }
    expect(tag.hidden).toBe(true);
    expect(furthest).toBeGreaterThan(700);
    untilStill(stage);
    expect(arrived).not.toHaveBeenCalled();
  });

  it('drops a movement that is cut short', () => {
    for (const cut of [(s: Stage) => s.clear(), (s: Stage) => s.stop()]) {
      const { stage } = build();
      const arrived = vi.fn();
      stage.carry(card, into, arrived);
      run(100);
      cut(stage);
      run(8000);
      expect(arrived).not.toHaveBeenCalled();
      expect(stage.moving).toBe(false);
    }
  });

  it('brings a waiting tag up from below the window', () => {
    const { stage, tag } = build();
    stage.settle({ kind: 'wait', x: 15, y: 500 }, true);
    expect(tag.hidden).toBe(false);
    run(16);
    expect(place(tag).y).toBeGreaterThan(600);
    untilStill(stage);
    expect(place(tag)).toMatchObject({ x: 15, y: 500, w: 186 });
  });

  it('lets go of the tag to leave it waiting, and takes it up again', () => {
    const { stage, tag } = build();
    stage.settle(hold, true);
    untilStill(stage);
    stage.settle({ kind: 'wait', x: 15, y: 500 }, true);
    run(32);
    // The tip opens first: the tag has not left the grip yet.
    expect(place(tag).x).toBeGreaterThan(200);
    untilStill(stage);
    expect(place(tag)).toMatchObject({ x: 15, y: 500 });
    stage.settle(hold, true);
    untilStill(stage);
    heldAtRest(tag);
  });

  it('can be sent elsewhere while it still holds the tag', () => {
    const { stage, tag } = build();
    stage.settle(hold, true);
    untilStill(stage);
    stage.settle({ kind: 'hold', x: 600, y: 300 }, true);
    untilStill(stage);
    expect(Math.abs(place(tag).x + place(tag).w / 2 - 600)).toBeLessThan(25);
  });

  it('loosens when the pointer comes close, and only when it holds nothing', () => {
    const { stage } = build();
    stage.settle({ kind: 'coil', y: 300 }, false);
    untilStill(stage);
    let near: [number, number] | null = null;
    for (let x = 1000; x > 400 && !near; x -= 50) {
      for (let y = 100; y < 600 && !near; y += 50) {
        stage.pointer(x, y);
        if (stage.moving) near = [x, y];
      }
    }
    if (!near) throw new Error('the pointer was never close');
    untilStill(stage);
    stage.pointer(...near);
    expect(stage.moving).toBe(false);
    stage.pointer(-2000, -2000);
    expect(stage.moving).toBe(true);
    untilStill(stage);

    stage.settle(hold, true);
    untilStill(stage);
    stage.pointer(...near);
    expect(stage.moving).toBe(false);
    stage.calm = true;
    stage.pointer(...near);
    expect(stage.moving).toBe(false);
  });
});
