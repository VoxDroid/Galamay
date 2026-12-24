// The arm on the project page. It is the app's own arm (apps/desktop/src/lib/stage.ts):
// it brings a question, takes the answered tag away and brings the next one.
// The folder and the history below it are pretend; nothing leaves the page.
import { Stage } from './stage.js';
import { GLYPHS } from './glyphs.js';

const $ = (id) => document.getElementById(id);

const STEPS = [
  { glyph: 'move', ask: 'Move tickets.pdf into Bookings', done: 'Moved tickets.pdf into Bookings', no: 'Not moved: tickets.pdf' },
  { glyph: 'move', ask: 'Rename IMG_2041.jpg to beach.jpg', done: 'Renamed IMG_2041.jpg to beach.jpg', no: 'Not renamed: IMG_2041.jpg' },
  { glyph: 'write', ask: 'Write a new file packing.txt', done: 'Wrote packing.txt', no: 'Not written: packing.txt' },
];
/** What became of each question: undefined, 'yes', 'no' or 'undone'. */
const answers = [];
const yes = (i) => answers[i] === 'yes';

function files() {
  return [
    { name: 'Bookings', glyph: 'folder', note: yes(0) ? '3 files' : '2 files' },
    { name: yes(1) ? 'beach.jpg' : 'IMG_2041.jpg', glyph: 'file' },
    ...(yes(2) ? [{ name: 'packing.txt', glyph: 'file' }] : []),
    ...(yes(0) ? [] : [{ name: 'tickets.pdf', glyph: 'file' }]),
  ];
}

const icon = (name) => {
  const box = document.createElement('template');
  box.innerHTML = GLYPHS[name];
  return box.content.firstElementChild;
};
const text = (tag, words) => Object.assign(document.createElement(tag), { textContent: words });

let before = null;
function render() {
  const now = files();
  $('files').replaceChildren(
    ...now.map((f) => {
      const li = document.createElement('li');
      li.append(icon(f.glyph), text('span', f.name));
      if (f.note) li.append(text('small', f.note));
      if (before && !before.has(f.name + (f.note ?? ''))) li.className = 'new';
      return li;
    }),
  );
  before = new Set(now.map((f) => f.name + (f.note ?? '')));
  $('log').replaceChildren(
    ...answers.map((a, i) => {
      const li = document.createElement('li');
      const s = STEPS[i];
      li.append(icon(a === 'yes' ? 'done' : a === 'no' ? 'denied' : 'undone'), text('span', a === 'no' ? s.no : a === 'yes' ? s.done : `Undone: ${s.done}`));
      if (a === 'yes') {
        const b = text('button', 'Undo');
        b.type = 'button';
        b.setAttribute('aria-label', `Undo: ${s.done}`);
        b.addEventListener('click', () => {
          answers[i] = 'undone';
          render();
          $('hear').textContent = `Undone: ${s.done}`;
          $('log-h').focus({ preventScroll: true });
        });
        li.append(b);
      }
      return li;
    }),
  );
  $('log-none').hidden = answers.length > 0;
}

const hero = $('hero');
const tag = $('tag');
$('stage').hidden = false;
$('try').hidden = false;
const stage = new Stage({ back: $('back'), front: $('front'), tag, shade: $('shade'), body: $('body'), eyelet: $('eyelet'), label: $('label') });
const less = matchMedia('(prefers-reduced-motion: reduce)');
stage.calm = less.matches;
less.addEventListener('change', () => { stage.calm = less.matches; });

/** Where the tag hangs, from the empty place the page leaves for it. */
function rest() {
  const h = hero.getBoundingClientRect();
  const p = $('perch').getBoundingClientRect();
  if (answers.length >= STEPS.length) return { kind: 'coil', y: p.top - h.top + 190 };
  const x = p.left - h.left + p.width * (p.width > 420 ? 0.45 : 0.42);
  return { kind: 'hold', x: Math.max(134, x), y: p.top - h.top + 34 };
}

function bring() {
  const s = STEPS[answers.length];
  if (s) {
    $('glyph').replaceChildren(icon(s.glyph));
    $('words').textContent = s.ask;
  }
  stage.settle(rest(), Boolean(s));
}

let busy = false;
function answer(value) {
  if (busy) return;
  busy = true;
  const typed = tag.contains(document.activeElement) && document.activeElement.matches(':focus-visible');
  const s = STEPS[answers.length];
  answers.push(value);
  render();
  $('hear').textContent = value === 'yes' ? s.done : s.no;
  // The answered tag leaves with the arm; the next one comes once it is gone.
  stage.settle({ kind: 'none' }, false);
  const since = performance.now();
  const next = () => {
    if (stage.hasTag && performance.now() - since < 1500) {
      setTimeout(next, 40);
      return;
    }
    busy = false;
    bring();
    const more = STEPS[answers.length];
    if (more) $('hear').textContent += `. Next question: ${more.ask}`;
    if (typed) (more ? $('allow') : $('log-h')).focus({ preventScroll: true });
  };
  next();
}
$('allow').addEventListener('click', () => answer('yes'));
$('deny').addEventListener('click', () => answer('no'));
hero.addEventListener('pointermove', (e) => {
  const h = hero.getBoundingClientRect();
  stage.pointer(e.clientX - h.left, e.clientY - h.top);
});

render();
let size = '';
const fit = () => {
  const now = `${hero.clientWidth} ${hero.clientHeight}`;
  if (now === size) return;
  size = now;
  stage.resize(hero.clientWidth, hero.clientHeight);
  if (!busy) bring();
};
document.fonts.ready.then(() => new ResizeObserver(fit).observe(hero));

const system = /Windows/.test(navigator.userAgent) ? 'Windows' : /Macintosh/.test(navigator.userAgent) ? 'macOS' : /Linux/.test(navigator.userAgent) && !/Android/.test(navigator.userAgent) ? 'Linux' : '';
if (system) $('get').textContent = `Download for ${system}`;
