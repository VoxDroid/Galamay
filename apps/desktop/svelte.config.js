// Svelte options shared by the build, svelte-check and the unit tests.
export default {
  compilerOptions: {
    // Styles go to a CSS file, never into inline <style> tags, so the
    // content security policy can stay at style-src 'self'.
    css: 'external',
  },
};
