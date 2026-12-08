import { mount } from 'svelte';
import './app.css';
import App from './App.svelte';
import { tauriBackend } from './lib/backend.ts';
import { AppState } from './lib/state.svelte.ts';

const target = document.getElementById('app');
if (target) {
  const app = new AppState(tauriBackend);
  mount(App, { target, props: { app } });
  void app.start();
}
