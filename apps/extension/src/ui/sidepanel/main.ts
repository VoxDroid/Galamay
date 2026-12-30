import { mount } from 'svelte';
import '../app.css';
import { startPageLanguage } from '../../shared/language.ts';
import { keepFocus } from '../lib/keep-focus.ts';

// The language first: the modules loaded after it hold translated text.
await startPageLanguage();
const { default: App } = await import('./App.svelte');

const target = document.getElementById('app');
if (!target) throw new Error('missing #app');
mount(App, { target });
keepFocus(target);
