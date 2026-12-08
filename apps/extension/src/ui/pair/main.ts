import { mount } from 'svelte';
import '../tokens.css';
import '../base.css';
import App from './App.svelte';

const target = document.getElementById('app');
if (!target) throw new Error('missing #app');
mount(App, { target });