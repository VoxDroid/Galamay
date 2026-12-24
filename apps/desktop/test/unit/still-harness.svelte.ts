// A Stillness outside a component: it is made while a component starts, so
// the test makes one inside an effect root of its own.
import { Stillness } from '../../src/lib/still.svelte.ts';

export function stillness(): Stillness {
  let made: Stillness | undefined;
  const stop = $effect.root(() => {
    made = new Stillness(() => ['a']);
  });
  stop();
  if (!made) throw new Error('not made');
  return made;
}
