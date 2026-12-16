// Draws the pictures of the README from the app's own parts: the arm
// (design/arm), the fonts (design/fonts), the glyphs (design/icons) and the
// colours (design/tokens.css). The screenshots beside them are taken from the
// real app by `pnpm readme:shots` in apps/desktop.
//
//   node design/readme/render.mjs [name]
//
// It uses the Chromium that the extension's tests use (apps/extension), and
// ffmpeg for the banner that moves.
import { execFileSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const root = path.resolve(here, '../..');
const out = path.join(root, 'docs/images');
const { chromium } = createRequire(path.join(root, 'apps/extension/package.json'))('@playwright/test');
const only = process.argv[2];
const WIDTH = 1000;
const FPS = 30;

const b64 = (f) => readFileSync(path.join(root, f)).toString('base64');
const font = (family, file, weight) =>
  `@font-face{font-family:"${family}";src:url(data:font/woff2;base64,${b64(`design/fonts/${file}`)}) format("woff2");font-weight:${weight}}`;
const glyph = (name) => readFileSync(path.join(root, `design/icons/out/${name}.svg`), 'utf8').replace(/<\?xml[^>]*>/, '');
const css = `
${font('Fraunces', 'fraunces/Fraunces-VF.woff2', '100 900')}
${font('Atkinson Hyperlegible Next', 'atkinson-hyperlegible-next/AtkinsonHyperlegibleNext-VF.woff2', '200 800')}
${font('Atkinson Hyperlegible Mono', 'atkinson-hyperlegible-mono/AtkinsonHyperlegibleMono-VF.woff2', '200 800')}
${readFileSync(path.join(root, 'design/tokens.css'), 'utf8')}
*{box-sizing:border-box;margin:0}
html,body{background:transparent}
body{width:${WIDTH}px;color:var(--gm-text);font:400 19px/27px var(--gm-font-text)}
.scene{position:relative;width:${WIDTH}px;overflow:hidden}
.paper{background:var(--gm-bg);border:1.5px solid var(--gm-line);border-radius:16px}
.display{font-family:var(--gm-font-display);font-variation-settings:var(--gm-display-axes);font-weight:620;letter-spacing:-.01em}
canvas{position:absolute;inset:0;width:100%;height:100%}
.tag{position:absolute;left:0;top:0;font-weight:600;font-size:18px;line-height:25px}
.tag svg.shape{position:absolute;left:0;top:0;width:1px;height:1px;overflow:visible}
.shade{fill:var(--gm-plate);transform:translateY(5px)}
.body{fill:var(--gm-surface);stroke:var(--gm-keyline);stroke-width:2;stroke-linejoin:round}
.ring{fill:var(--gm-pigment-madder);stroke:var(--gm-pigment-ink);stroke-width:1.8}
.hole{fill:var(--gm-pigment-sucker)}
.label{position:relative;display:grid;gap:8px;padding:15px 18px 14px}
.label svg,.g svg{width:24px;height:24px;display:block}
.can{display:grid;grid-template-columns:max-content max-content;gap:7px 20px;margin-top:17px;font-size:17px;line-height:23px;font-weight:600}
.can span{display:flex;gap:8px;align-items:center}
.can svg{width:16px;height:16px}
.keys{display:flex;gap:8px;margin-top:4px;font-size:16px;line-height:22px}
.keys b,.keys i{font:inherit;font-weight:600;padding:5px 13px;border-radius:5px;border:1.5px solid var(--gm-keyline)}
.keys b{background:var(--gm-accent);color:var(--gm-on-accent);border-color:var(--gm-accent)}
.card{position:absolute;background:var(--gm-surface);border:2px solid var(--gm-keyline);border-radius:10px;box-shadow:0 5px 0 var(--gm-plate);padding:20px 24px}
.card h2{font-size:26px;line-height:32px;margin-bottom:8px}
.muted{color:var(--gm-text-muted)}
`;

/** A sucker of the arm, as the mark of a list. */
const sucker = '<svg viewBox="0 0 20 20"><circle class="ring" cx="10" cy="10" r="7.5"/><circle class="hole" cx="10" cy="10" r="2.6"/></svg>';

const tag = (id, width, name, words) => `<div class="tag" id="${id}" style="width:${width}px">
  <svg class="shape"><path class="shade"/><path class="body"/><g class="eye"><circle class="ring" r="7.5"/><circle class="hole" r="2.6"/></g></svg>
  <div class="label">${name ? glyph(name) : ''}<span>${words}</span></div></div>`;

/** The pictures. `arms` say where an arm starts, and what it holds or how it curls. */
const PICTURES = {
  banner: {
    height: 330,
    themes: true,
    moving: 3,
    html: `<div class="paper" style="position:absolute;inset:0"></div>
      <div style="position:absolute;left:56px;top:34px;width:620px">
        <h1 class="display" style="font-size:100px;line-height:104px">Galamay</h1>
        <p style="font-size:27px;line-height:35px;font-weight:600;margin-top:16px">Turn web AI chats like ChatGPT and<br>Gemini into agents on your computer.</p>
        <p class="muted" style="font-size:20px;line-height:28px;margin-top:10px">Files, commands, Blender, Roblox Studio, the web, and any MCP<br>server. No API key, and it asks you first.</p>
      </div><canvas class="back"></canvas>${tag('t', 220, '', 'Add a table to your Blender scene?')}<canvas class="front"></canvas>`,
    arms: [{ holds: 't', at: [770, 88], from: [WIDTH + 24, 262], enter: 560 }],
  },
  'divider-left': { height: 88, mirror: true, arms: [{ s: 0.36, from: [WIDTH + 30, 60], L: 1010, wave: true }] },
  'divider-right': { height: 88, arms: [{ s: 0.36, from: [WIDTH + 30, 60], L: 1010, wave: true }] },
  how: {
    height: 300,
    themes: true,
    html: `<div class="card" style="left:8px;top:58px;width:330px;height:228px">
        <h2 class="display">In your browser</h2>
        <p>The extension reads the AI's reply on the chat's own page and types the results back.</p>
        <p class="muted" style="margin-top:10px">It decides nothing.</p></div>
      <canvas class="back"></canvas>
      ${tag('t', 206, 'read', 'Read notes.txt')}
      <canvas class="front"></canvas>
      <div class="card" style="right:8px;top:58px;width:330px;height:228px">
        <h2 class="display">On your computer</h2>
        <p>The app checks every call against the folders you granted, asks you, does it, and writes down how to undo it.</p>
        <p class="muted" style="margin-top:10px">It decides everything.</p></div>`,
    arms: [{ holds: 't', at: [500, 50], from: [706, 196] }],
  },
  // What GitHub and other sites show for a link to the repository (repository
  // settings, Social preview): 1280 by 640 pixels, drawn at twice the size so
  // that it can be read in a small card.
  'social-preview': {
    width: 640,
    height: 320,
    html: `<div style="position:absolute;inset:0;background:var(--gm-bg)"></div>
      <div style="position:absolute;left:36px;top:26px;width:372px">
        <p class="display" style="font-size:24px;line-height:28px;color:var(--gm-accent)">Galamay</p>
        <h1 class="display" style="white-space:nowrap;font-size:28.5px;line-height:36px;margin-top:10px">Turn web AI chats like<br>ChatGPT and Gemini into<br>agents on your computer.</h1>
        <div class="can">${['Edit your files', 'Run commands', 'Control Blender', 'Use Roblox Studio', 'Browse the web', 'Any MCP server'].map((w) => `<span>${sucker}${w}</span>`).join('')}</div>
        <p class="muted" style="font-size:17px;line-height:22px;margin-top:13px">No API key. It asks you first.</p>
      </div><canvas class="back"></canvas>${tag('t', 198, '', `Add a table to your Blender scene?</span><span class="keys"><b>Allow</b><i>Deny</i>`)}<canvas class="front"></canvas>`,
    arms: [{ holds: 't', at: [500, 66], from: [690, 250] }],
  },
  footer: { height: 168, arms: [{ s: 0.6, from: [WIDTH + 40, 144], L: 700 }] },
};

/** Runs in the page: sets a picture up and leaves `window.frame(seconds)`, which draws it at a moment. */
async function stage([armSource, arms, width, height, dpr]) {
  const { Arm, coil, tagTop, SEAT, KEY, INK, N } = await import(armSource);
  await document.fonts.ready;
  const layer = (name) => {
    const c = document.querySelector(`canvas.${name}`);
    c.width = width * dpr;
    c.height = height * dpr;
    const x = c.getContext('2d');
    x.scale(dpr, dpr);
    return x;
  };
  const back = layer('back');
  const front = layer('front');
  const all = arms.map((o) => {
    const { s = 1, from, L, holds, at, enter = 0, wave } = o;
    if (!holds) {
      const arm = new Arm({ x: from[0], y: from[1], L, s });
      // A lazy wave along the length, then a curl at the tip.
      if (wave) arm.jump((u) => (u < 0.9 ? 1.5 * Math.cos((u / 0.9) * 4 * Math.PI) * Math.min(1, (0.9 - u) / 0.1) + 10 * Math.max(0, (u - 0.8) / 0.1) ** 2 : 10 + 270 * ((u - 0.9) / 0.1) ** 1.35));
      else arm.jump((u) => (u < 0.45 ? 0 : coil()(0.2 + ((u - 0.45) / 0.55) * 0.8) * (0.8 / 0.55)));
      arm.shape();
      return { arm, paint: () => arm.draw(back) };
    }
    const el = document.getElementById(holds);
    const w = el.offsetWidth;
    const h = el.querySelector('.label').offsetHeight;
    const path = tagTop(w, h, 1);
    for (const p of el.querySelectorAll('path.shade, path.body')) p.setAttribute('d', path);
    el.querySelector('.eye').setAttribute('transform', `translate(${w / 2} -13)`);
    const arm = new Arm({ x: from[0], y: from[1], L: 560 });
    const tab = 30 + arm.rad(SEAT) + KEY + 2;
    const long = Math.hypot(from[0] - at[0], from[1] - at[1]) * 1.05 + 190;
    arm.L.set(enter ? 560 : long);
    arm.rx.set(from[0] + (enter ? 456 : 0));
    arm.g.set(1);
    arm.pin.set(1);
    arm.jump(enter ? arm.hook(from[0] + 146, at[1], arm.rx.x, from[1]) : arm.hook(at[0], at[1], from[0], from[1]));
    let angle = 0, spin = 0, gx = arm.seat().x, gv = 0;
    if (enter) {
      arm.rx.to = from[0];
      arm.L.to = long;
      arm.pose(arm.hook(at[0], at[1], from[0], from[1]), 0.62, 2);
    }
    return {
      arm,
      // The tag hangs from the grip like a pendulum, as in the app (src/lib/stage.ts).
      step(d) {
        arm.step(d);
        const v = (arm.seat().x - gx) / d;
        const push = Math.max(-5200, Math.min(5200, (v - gv) / d));
        gx = arm.seat().x;
        gv += (v - gv) * Math.min(1, d * 60);
        spin = Math.max(-4, Math.min(4, spin + (-70 * Math.sin(angle) - 6.5 * spin - (push / 330) * Math.cos(angle)) * d));
        angle = Math.max(-0.24, Math.min(0.24, angle + spin * d));
      },
      paint() {
        const q = arm.seat();
        el.style.transformOrigin = `50% ${-tab}px`;
        el.style.transform = `translate(${q.x - w / 2}px, ${q.y + tab}px) rotate(${-angle}rad)`;
        arm.draw(back, INK, 0, arm.iSeat);
        arm.draw(front, INK, arm.iSeat, N);
      },
    };
  });
  let now = 0;
  window.frame = (t) => {
    for (; now < t; now += 1 / 240) for (const x of all) x.step?.(1 / 240);
    for (const c of [back, front]) c.clearRect(0, 0, width, height);
    for (const x of all) x.paint();
  };
}

mkdirSync(out, { recursive: true });
const browser = await chromium.launch();
const arm = `data:text/javascript;base64,${b64('design/arm/arm.js')}`;
for (const [name, p] of Object.entries(PICTURES)) {
  if (only && only !== name) continue;
  for (const theme of p.themes ? ['light', 'dark'] : ['']) {
    const file = path.join(out, [name, theme].filter(Boolean).join('-'));
    const dpr = 2;
    const width = p.width ?? WIDTH;
    const page = await browser.newPage({ viewport: { width, height: p.height }, deviceScaleFactor: dpr });
    page.on('pageerror', (e) => console.error(name, e));
    await page.setContent(`<html data-theme="${theme || 'light'}"><style>${css}</style><body style="width:${width}px"><div class="scene" style="width:${width}px;height:${p.height}px${p.mirror ? ';transform:scaleX(-1)' : ''}">${p.html ?? '<canvas class="back"></canvas><canvas class="front"></canvas>'}</div></body></html>`);
    await page.evaluate(stage, [arm, p.arms, width, p.height, dpr]);
    const shot = () => page.screenshot({ omitBackground: true });
    if (p.moving) {
      const tmp = mkdtempSync(path.join(tmpdir(), 'galamay-readme-'));
      for (let i = 0; i < p.moving * FPS; i++) {
        await page.evaluate((t) => window.frame(t), i / FPS);
        writeFileSync(path.join(tmp, `${String(i).padStart(3, '0')}.png`), await shot());
      }
      // Plays once, then stays at its last picture.
      execFileSync('ffmpeg', ['-y', '-loglevel', 'error', '-framerate', String(FPS), '-i', path.join(tmp, '%03d.png'), '-vf', 'scale=1600:-1:flags=lanczos', '-c:v', 'libwebp_anim', '-quality', '82', '-compression_level', '6', '-loop', '1', `${file}.webp`]);
      rmSync(tmp, { recursive: true });
    }
    await page.evaluate((t) => window.frame(t), p.moving ?? 0);
    writeFileSync(`${file}.png`, await shot());
    await page.close();
  }
}
await browser.close();
