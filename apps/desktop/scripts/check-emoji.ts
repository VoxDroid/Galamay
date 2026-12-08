// Fails when a source file of the app contains an emoji code point. Run on
// every build (`pnpm build`) and by `pnpm check:emoji`.
import { readdirSync, readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const APP = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const ROOTS = [path.join(APP, 'src'), path.join(APP, 'src-tauri', 'src')];

// Extended_Pictographic covers emoji pictographs, including those not drawn
// as emoji by default; the others are the emoji modifiers, the variation
// selector that asks for emoji drawing, regional indicators and keycaps.
const EMOJI = /\p{Extended_Pictographic}|\p{Emoji_Modifier}|\u{FE0F}|[\u{1F1E6}-\u{1F1FF}]|\u{20E3}/u;

function walk(dir: string): string[] {
  return readdirSync(dir, { withFileTypes: true }).flatMap((d) => {
    const p = path.join(dir, d.name);
    return d.isDirectory() ? walk(p) : [p];
  });
}

const problems: string[] = [];
let count = 0;
for (const root of ROOTS) {
  for (const file of walk(root)) {
    count += 1;
    const lines = readFileSync(file, 'utf8').split('\n');
    lines.forEach((line, i) => {
      const m = EMOJI.exec(line);
      if (m) {
        const cp = m[0].codePointAt(0) ?? 0;
        problems.push(`${path.relative(APP, file)}:${String(i + 1)}: U+${cp.toString(16).toUpperCase().padStart(4, '0')}`);
      }
    });
  }
}

if (problems.length > 0) {
  console.error(`Emoji found in the app's source:\n${problems.join('\n')}`);
  process.exit(1);
}
console.log(`check:emoji: ${String(count)} files, no emoji.`);
