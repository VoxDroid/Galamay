// For `tsc`, which does not read .svelte files. svelte-check checks the components themselves.
declare module '*.svelte' {
  import type { Component } from 'svelte';
  const component: Component<Record<string, never>>;
  export default component;
}

declare module '*.css';

declare module '*.css?inline' {
  const css: string;
  export default css;
}

