<script context="module" lang="ts">
  const componentCache = new Map<string, any>();
</script>

<script lang="ts">
  export let cacheKey: string;
  export let loader: () => Promise<{ default: any }>;
  export let props: Record<string, any> = {};

  let Component: any = componentCache.get(cacheKey) ?? null;
  let loadSeq = 0;

  async function ensureLoaded(key: string, loadFn: () => Promise<{ default: any }>) {
    const cached = componentCache.get(key);
    if (cached) {
      Component = cached;
      return;
    }
    const seq = ++loadSeq;
    try {
      const mod = await loadFn();
      if (mod?.default) {
        componentCache.set(key, mod.default);
        if (seq === loadSeq) {
          Component = mod.default;
        }
      }
    } catch (err) {
      console.error(`[LazyComponent] Failed to load "${key}":`, err);
    }
  }

  $: {
    const cached = componentCache.get(cacheKey);
    if (cached) {
      Component = cached;
    } else {
      Component = null;
      void ensureLoaded(cacheKey, loader);
    }
  }
</script>

{#if Component}
  <svelte:component this={Component} {...props} on:close />
{/if}
