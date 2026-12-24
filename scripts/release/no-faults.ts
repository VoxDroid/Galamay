// Fails when a program that is shipped would be built with the feature
// `faults` of galamay-node, which lets a test make a step fail
// (crates/galamay-node/src/fault.rs): `node scripts/release/no-faults.ts`
import { execFileSync } from 'node:child_process';

let bad = false;
for (const name of ['galamay-engine', 'galamay-desktop']) {
  const tree = execFileSync('cargo', ['tree', '--locked', '--package', name, '--edges', 'normal,build,features', '--prefix', 'none', '--target', 'all'], { encoding: 'utf8', maxBuffer: 1 << 28 });
  if (!tree.includes('galamay-node')) throw new Error(`${name} does not use galamay-node any more: this check looks at the wrong place.`);
  if (/galamay-node feature "faults"/.test(tree)) {
    console.error(`${name} would be built with galamay-node's feature "faults", which is for tests alone.`);
    bad = true;
  }
}
if (bad) process.exitCode = 1;
else console.log('No shipped program is built with failures on demand.');
