import { mount } from 'svelte';
import './app.css';
import { tauriBackend } from './lib/backend.ts';
import { startLanguage } from './lib/language.ts';

// The language first: the modules loaded after it hold translated text.
const chosen = await startLanguage(tauriBackend);
const [{ default: App }, { AppState }] = await Promise.all([import('./App.svelte'), import('./lib/state.svelte.ts')]);

const target = document.getElementById('app');
if (target) {
  const app = new AppState(tauriBackend);
  app.language = chosen;
  mount(App, { target, props: { app } });
  void app.start();
}
