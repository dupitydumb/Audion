<script lang="ts">
  import type { Snippet } from "svelte";
  import { goToHome } from "$lib/stores/view";

  interface Props {
    label?: string;
    compact?: boolean;
    children?: Snippet;
  }

  let { label = "this view", compact = false, children }: Props = $props();

  function formatError(err: unknown): string {
    if (err instanceof Error) return err.message || err.name;
    return String(err ?? "Unknown error");
  }

  function handleError(err: unknown) {
    console.error(`[ErrorBoundary] Caught error in ${label}:`, err);
  }
</script>

<svelte:boundary onerror={handleError}>
  {@render children?.()}

  {#snippet failed(error, reset)}
    <div class="error-boundary" class:compact role="alert" aria-live="assertive">
      <div class="error-card">
        <h2 class="error-title">Something went wrong</h2>
        <p class="error-message">
          Could not render {label}. Playback and navigation are still running.
        </p>

        <div class="error-actions">
          <button type="button" class="btn-primary" onclick={reset}>
            Try again
          </button>
          {#if !compact}
            <button
              type="button"
              class="btn-secondary"
              onclick={() => {
                goToHome();
                reset();
              }}
            >
              Go Home
            </button>
          {/if}
        </div>

        <details class="error-details">
          <summary>Error details</summary>
          <pre>{formatError(error)}</pre>
        </details>
      </div>
    </div>
  {/snippet}
</svelte:boundary>

<style>
  .error-boundary {
    display: flex;
    align-items: center;
    justify-content: center;
    width: 100%;
    height: 100%;
    min-height: 240px;
    padding: 24px;
    box-sizing: border-box;
  }

  .error-boundary.compact {
    min-height: 0;
    padding: 12px;
  }

  .error-card {
    width: 100%;
    max-width: 440px;
    padding: 22px 24px;
    border-radius: 14px;
    background: var(--bg-elevated, #1a1b22);
    border: 1px solid var(--border-color, rgba(255, 255, 255, 0.1));
    color: var(--text-primary, #ffffff);
  }

  .error-title {
    margin: 0 0 6px;
    font-size: 1.05rem;
    font-weight: 700;
    color: var(--text-primary, #ffffff);
  }

  .error-message {
    margin: 0 0 16px;
    font-size: 0.86rem;
    line-height: 1.45;
    color: var(--text-secondary, rgba(255, 255, 255, 0.7));
  }

  .error-actions {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    margin-bottom: 12px;
  }

  .btn-primary,
  .btn-secondary {
    min-height: 36px;
    padding: 0 14px;
    border-radius: 9px;
    border: 1px solid transparent;
    font: inherit;
    font-size: 0.84rem;
    font-weight: 600;
    cursor: pointer;
    transition: background 0.14s ease, filter 0.14s ease;
  }

  .btn-primary {
    background: var(--accent-primary, #6C5CE7);
    color: var(--text-on-accent, #ffffff);
  }

  .btn-primary:hover {
    filter: brightness(1.08);
  }

  .btn-secondary {
    background: var(--bg-highlight, rgba(255, 255, 255, 0.08));
    border-color: var(--border-color, rgba(255, 255, 255, 0.12));
    color: var(--text-primary, #ffffff);
  }

  .btn-secondary:hover {
    background: var(--bg-press, rgba(255, 255, 255, 0.14));
  }

  .error-details {
    border-top: 1px solid var(--border-color, rgba(255, 255, 255, 0.08));
    padding-top: 10px;
  }

  .error-details summary {
    font-size: 0.76rem;
    font-weight: 600;
    color: var(--text-subdued, rgba(255, 255, 255, 0.56));
    cursor: pointer;
    user-select: none;
  }

  .error-details pre {
    margin: 8px 0 0;
    padding: 10px;
    border-radius: 8px;
    background: rgba(0, 0, 0, 0.28);
    color: var(--text-secondary, rgba(255, 255, 255, 0.8));
    font-size: 0.75rem;
    line-height: 1.4;
    white-space: pre-wrap;
    word-break: break-word;
    max-height: 160px;
    overflow: auto;
  }
</style>
