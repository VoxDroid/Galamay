<script lang="ts">
  // A host name, always whole: a name can begin like a known one and end
  // somewhere else, so it wraps instead of being cut, and its end (the last
  // three labels on) is set apart. An address in numbers is set apart whole.
  import { visibleProse } from '../text.ts';

  let { value }: { value: string } = $props();

  const parts = $derived.by(() => {
    const port = /:\d+$/.exec(value)?.[0] ?? '';
    const name = value.slice(0, value.length - port.length);
    const dot = name.endsWith('.') ? '.' : '';
    const labels = name.slice(0, name.length - dot.length).split('.');
    const numbers = name.startsWith('[') || /^[\d.]+$/.test(name);
    const from = numbers ? 0 : Math.max(0, labels.length - 3);
    const lead = from > 0 ? `${labels.slice(0, from).join('.')}.` : '';
    return { lead: visibleProse(lead), end: visibleProse(`${labels.slice(from).join('.')}${dot}${port}`) };
  });
</script>

<span class="host untrusted">{parts.lead}<strong class="end">{parts.end}</strong></span>

<style>
  .host {
    overflow-wrap: anywhere;
  }

  .end {
    font-weight: 700;
    color: var(--gm-text);
  }
</style>
