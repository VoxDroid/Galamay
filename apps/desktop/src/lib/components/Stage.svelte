<script lang="ts">
  // The arm and the tag it holds, drawn over the window. On Home the arm holds
  // up the question that waits; on the other pages the tag waits under the
  // menu; on Approvals it opens into the question's card and is gone. After
  // the last answer the arm takes the card into History.
  //
  // It is a picture of what waits, never a control that answers: it lets
  // every click through, except the tag itself, which opens Approvals. It
  // never crosses a question that is still open.
  import { tick, untrack } from 'svelte';
  import type { AppState } from '../state.svelte.ts';
  import { Stage, TAG_WIDTH, type Rect, type Rest } from '../stage.ts';
  import { hasArm } from '../look.ts';
  import { cutEnd, proseParts, tagWords, toolInfo } from '../text.ts';
  import { tr, trn } from '../../generated/i18n/tr.ts';
  import Glyph from './Glyph.svelte';
  import Pieces from './Pieces.svelte';
  import type { GlyphName } from '../../generated/glyphs.ts';

  // `scrolled` moves the picture. Where places are measured the page itself is asked how far
  // it is scrolled: the event that sets `scrolled` comes a moment after it was scrolled or exchanged.
  let { app, scrolled, onopen }: { app: AppState; scrolled: number; onopen: () => void } = $props();

  interface Surface {
    stage: Stage;
    layer: HTMLElement;
  }

  interface Item {
    key: string;
    glyph: GlyphName;
    text: string;
    tone: 'ask' | 'yes' | 'no';
  }

  const waiting = $derived.by((): Item | null => {
    const calls = app.approvals.flatMap((p) => p.calls.map((c) => ({ task: p.task, c })));
    const plans = app.pendingPlans.length;
    const first = calls[0];
    if (calls.length + plans > 1) {
      return { key: `many:${String(calls.length + plans)}`, glyph: 'needs-approval', text: trn(calls.length + plans, '{n} question is waiting', '{n} questions are waiting', { n: String(calls.length + plans) }), tone: 'ask' };
    }
    if (first) {
      return { key: `${first.task}:${first.c.call_id}`, glyph: toolInfo(first.c.tool).glyph, text: tagWords(first.c), tone: 'ask' };
    }
    return plans === 1 ? { key: 'plan', glyph: 'needs-approval', text: tr('A plan is waiting for your answer'), tone: 'ask' } : null;
  });

  let root = $state<HTMLElement | null>(null);
  let back = $state<HTMLCanvasElement | null>(null);
  let front = $state<HTMLCanvasElement | null>(null);
  let tag = $state<HTMLElement | null>(null);
  let shade = $state<SVGPathElement | null>(null);
  let body = $state<SVGPathElement | null>(null);
  let eyelet = $state<SVGGElement | null>(null);
  let label = $state<HTMLElement | null>(null);
  let shown = $state<Item | null>(null);
  /** The arm and the layer it is drawn on, while there is one. */
  let surface: Surface | null = null;
  let reduced = $state(false);
  /** Where the arm rests, for the pages that scroll under it. */
  let onHome = $state(false);
  /** Where the page begins, below any bar over it: on Home the arm is part of the page and goes under the bar with it. */
  let pageTop = $state(0);
  /** How wide the page's scrollbar is: the arm comes from behind it, never over it. */
  let pageBar = $state(0);

  const calm = $derived(reduced || app.look.style === 'still');

  function rectOf(on: Surface, el: Element): Rect {
    const a = el.getBoundingClientRect();
    const b = on.layer.getBoundingClientRect();
    return { x: a.left - b.left, y: a.top - b.top, w: a.width, h: a.height };
  }

  /** The right edge of the words of an element, not of its box. */
  function wordsRight(on: Surface, el: Element): number {
    const r = document.createRange();
    r.selectNodeContents(el);
    return r.getBoundingClientRect().right - on.layer.getBoundingClientRect().left;
  }

  function restFor(on: Surface, screen: string, has: boolean): Rest {
    const width = on.layer.clientWidth;
    if (screen === 'status') {
      const hero = document.querySelector('[data-hero]');
      // In a narrow window the page has no room set aside for it (StatusScreen, `.hero.arm`).
      if (!hero || window.innerWidth <= 900) return { kind: 'none' };
      const top = rectOf(on, hero).y + (hero.closest('main')?.scrollTop ?? 0);
      const right = Math.max(...[...hero.querySelectorAll('[data-clear]')].map((el) => wordsRight(on, el)), 0);
      // No room beside the words: the arm stays out of the window.
      if (right + (has ? TAG_WIDTH + 40 : 240) > width) return { kind: 'none' };
      if (!has) return { kind: 'coil', y: top + 212 };
      return { kind: 'hold', x: Math.min(Math.max(width - 270, right + 26 + TAG_WIDTH / 2), width - TAG_WIDTH / 2 - 14), y: top + 40 };
    }
    if (screen === 'approvals' || !has) return { kind: 'none' };
    const last = document.querySelector('[data-rail-end]');
    const y = on.layer.clientHeight - on.stage.waitHeight - 18;
    // Under the menu, when there is room there.
    if (!last || rectOf(on, last).y + 46 > y) return { kind: 'none' };
    return { kind: 'wait', x: 15, y };
  }

  function measurePage(on: Surface): void {
    const page = document.querySelector('main');
    pageTop = page ? Math.max(0, rectOf(on, page).y) : 0;
    pageBar = page ? page.offsetWidth - page.clientWidth : 0;
  }

  function settle(): void {
    const on = surface;
    if (!on) return;
    const item = waiting;
    onHome = app.screen === 'status';
    if (item) shown = item;
    measurePage(on);
    // The words are drawn first: the tag's height comes from them.
    void tick().then(() => {
      const now = surface;
      if (!now) return;
      const rest = restFor(now, app.screen, item !== null);
      now.stage.settle(rest, item !== null && (rest.kind === 'hold' || rest.kind === 'wait'));
    });
  }

  // The arm is set up when its layer is drawn, also when the look is changed to one with an arm later,
  // and taken down with it.
  $effect(() => {
    if (!root || !back || !front || !tag || !shade || !body || !eyelet || !label) return undefined;
    const parts = { back, front, tag, shade, body, eyelet, label };
    const layer = root;
    return untrack(() => setUp(layer, parts));
  });

  function setUp(layer: HTMLElement, parts: ConstructorParameters<typeof Stage>[0]): () => void {
    const s = new Stage(parts);
    surface = { stage: s, layer };
    const query = window.matchMedia('(prefers-reduced-motion: reduce)');
    const motion = (): void => {
      reduced = query.matches;
    };
    motion();
    query.addEventListener('change', motion);
    const size = new ResizeObserver(() => {
      s.resize(layer.clientWidth, layer.clientHeight);
      settle();
    });
    size.observe(layer);
    // A bar over the page makes it shorter, and everything in it lies lower.
    const page = document.querySelector('main');
    if (page) size.observe(page);
    const move = (e: PointerEvent): void => {
      const b = layer.getBoundingClientRect();
      s.pointer(e.clientX - b.left, e.clientY - b.top + scrolled);
    };
    window.addEventListener('pointermove', move, { passive: true });
    return () => {
      query.removeEventListener('change', motion);
      window.removeEventListener('pointermove', move);
      size.disconnect();
      s.stop();
      surface = null;
    };
  }

  let before: { screen: string; key: string | null } = { screen: '', key: null };

  // The page or what waits changed. The page's own content is drawn first, so its places can be measured.
  // Another look moves those places too.
  const now = $derived({ screen: app.screen, key: waiting?.key ?? null, working: app.history.some((h) => h.live), calm, text: app.look.text, spacing: app.look.spacing });
  $effect(() => {
    const { screen, key } = now;
    void tick().then(() => {
      const on = surface;
      if (!on) return;
      on.stage.calm = calm;
      const was = before;
      before = { screen, key };
      if (screen === 'approvals') {
        onHome = false;
        const card = document.querySelector('[data-testid="approval-call"], [data-testid="plan"]');
        if (was.screen !== 'approvals' && key !== null && card && on.stage.hasTag) on.stage.open(rectOf(on, card));
        else if (key !== null) on.stage.clear();
        else if (was.screen !== 'approvals') on.stage.settle({ kind: 'none' }, false);
        return;
      }
      settle();
    });
  });

  // The last open question was answered here: the arm takes the card away.
  $effect(() => {
    const a = app.answered;
    if (!a) return;
    untrack(() => {
      const ids = new Set(a.calls);
      const open = app.approvals.flatMap((p) => p.calls).filter((c) => !ids.has(c.call_id)).length + app.pendingPlans.length;
      const card = document.querySelector(`[data-call="${CSS.escape(a.calls[0] ?? '')}"]`);
      const on = surface;
      if (!on || app.screen !== 'approvals' || open > 0 || !card) return;
      const from = rectOf(on, card);
      const into = document.querySelector('[data-testid="tab-history"]');
      const n = a.calls.length;
      const many = { n: String(n) };
      const text =
        n > 1
          ? a.allow
            ? trn(n, 'Allowed: {n} change', 'Allowed: {n} changes', many)
            : trn(n, 'Denied: {n} change', 'Denied: {n} changes', many)
          : a.allow
            ? tr('Allowed: {what}', { what: a.text })
            : tr('Denied: {what}', { what: a.text });
      shown = { key: 'answered', glyph: a.allow ? 'approve' : 'deny', text, tone: a.allow ? 'yes' : 'no' };
      void tick().then(() => {
        const now = surface;
        if (!now) return;
        now.stage.carry(from, a.allow && into ? rectOf(now, into) : null, () => {
          into?.classList.remove('bump');
          requestAnimationFrame(() => into?.classList.add('bump'));
        });
      });
    });
  });
</script>

{#if hasArm(app.look)}
  <div class="stage" bind:this={root} aria-hidden="true" data-testid="stage" style:clip-path={onHome && pageTop + pageBar > 0 ? `inset(${String(pageTop)}px ${String(pageBar)}px 0 0)` : null}>
    <div class="layers" style:transform={onHome ? `translateY(${-scrolled}px)` : null}>
      <canvas bind:this={back}></canvas>
      <button type="button" class="tag" tabindex="-1" data-tone={shown?.tone} bind:this={tag} hidden onclick={onopen}>
        <svg class="shape" aria-hidden="true">
          <path class="shade" bind:this={shade} />
          <path class="body" bind:this={body} />
          <g bind:this={eyelet}>
            <circle class="ring" r="7.5" />
            <circle class="hole" r="2.6" />
          </g>
        </svg>
        <span class="label" bind:this={label}>
          {#if shown}
            {@const words = cutEnd(proseParts(shown.text, true), 140)}
            <Glyph name={shown.glyph} size={24} />
            <span class="words untrusted"><Pieces pieces={words.shown} />{#if words.cut}{'\u{2026}'}{/if}</span>
          {/if}
        </span>
      </button>
      <canvas bind:this={front}></canvas>
    </div>
  </div>
{/if}

<style>
  .stage {
    position: absolute;
    inset: 0;
    z-index: 4;
    overflow: hidden;
    pointer-events: none;
  }

  .layers {
    position: absolute;
    inset: 0;
  }

  canvas {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    pointer-events: none;
  }

  .tag {
    position: absolute;
    left: 0;
    top: 0;
    padding: 0;
    border: 0;
    background: none;
    color: var(--gm-text);
    font: inherit;
    text-align: left;
    cursor: pointer;
    pointer-events: none;
    will-change: transform;
  }

  .tag[hidden] {
    display: none;
  }

  .tag[data-tone='yes'] {
    color: var(--gm-status-done-fg);
  }

  .tag[data-tone='no'] {
    color: var(--gm-text-muted);
  }

  .shape {
    position: absolute;
    left: 0;
    top: 0;
    width: 1px;
    height: 1px;
    overflow: visible;
  }

  .shade {
    fill: var(--gm-plate);
    transform: translateY(5px);
  }

  .body {
    fill: var(--gm-surface);
    stroke: var(--gm-keyline);
    stroke-width: 2;
    stroke-linejoin: round;
  }

  /* Only a tag that asks can be clicked; one on its way to History cannot. */
  .tag[data-tone='ask'] .body {
    pointer-events: auto;
  }

  .ring {
    fill: var(--gm-pigment-madder);
    stroke: var(--gm-pigment-ink);
    stroke-width: 1.8;
  }

  .hole {
    fill: var(--gm-pigment-sucker);
  }

  .label {
    position: relative;
    display: grid;
    gap: var(--gm-space-3);
    width: 216px;
    padding: 15px 18px 14px;
    transform-origin: 0 0;
    font-weight: var(--gm-weight-strong);
    pointer-events: none;
  }

  .words {
    display: -webkit-box;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 3;
    line-clamp: 3;
    overflow: hidden;
    overflow-wrap: anywhere;
  }
</style>
