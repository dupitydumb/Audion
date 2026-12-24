<script lang="ts">
    import { modalLifecycle } from "$lib/actions/modalLifecycle";
  import Icon from "$lib/components/Icon.svelte";
  import { isMobile } from "$lib/stores/mobile";
  import {
    modalBackdropTransition,
    responsiveModalInTransition,
    responsiveModalOutTransition,
  } from "$lib/motion";
  import { sheetDragDismiss } from "$lib/actions/sheetDrag";
  import {
    CARD_FONTS,
    CARD_TEXT_COLORS,
    CARD_THEMES,
    type AspectRatio,
    type CardFontId,
    type CardTheme,
  } from "./helpers";

  interface ShareCardTab {
    id: string;
    label: string;
    badge?: string;
  }

  export let open: boolean = false;
  export let ariaLabel: string = "Share Card";
  export let title: string = "Share";
  export let subtitle: string = "";
  export let aspectRatio: AspectRatio = "1:1";
  export let theme: CardTheme = "poster";
  export let fontId: CardFontId = "inter";
  export let textColor: string = "auto";
  export let caption: string = "";
  export let tabs: ShareCardTab[] = [
    { id: "theme", label: "Theme" },
    { id: "text", label: "Text" },
    { id: "details", label: "Details" },
  ];
  export let activeTab: string = "theme";
  export let isSaving: boolean = false;
  export let isCopying: boolean = false;

  export let onClose: () => void = () => {};
  export let onAspectRatioChange: (ratio: AspectRatio) => void = () => {};
  export let onThemeChange: (t: CardTheme) => void = () => {};
  export let onFontChange: (id: CardFontId) => void = () => {};
  export let onTextColorChange: (color: string) => void = () => {};
  export let onTabChange: (tabId: string) => void = () => {};
  export let onSave: () => void = () => {};
  export let onCopy: () => void = () => {};
  export let onShare: () => void = () => {};

  $: isCustomColor =
    textColor !== "auto" &&
    !CARD_TEXT_COLORS.some((c) => c.value.toLowerCase() === textColor.toLowerCase());

  $: hasTextOverrides = fontId !== "inter" || textColor !== "auto";

  function handleWindowKeydown(e: KeyboardEvent) {
    if (open && e.key === "Escape") {
      e.preventDefault();
      onClose();
    }
  }

  function handleCustomColorInput(e: Event) {
    const val = (e.currentTarget as HTMLInputElement).value;
    if (val) onTextColorChange(val);
  }

  function resetTextStyle() {
    onFontChange("inter");
    onTextColorChange("auto");
  }
</script>

<svelte:window on:keydown={handleWindowKeydown} />

{#if open}
  <div
    class="share-overlay"
    class:mobile-menu-backdrop={$isMobile}
    transition:modalBackdropTransition
    role="presentation"
    on:click|self={onClose}
  >
    <div
      class="share-modal"
      class:mobile-menu-sheet={$isMobile}
      use:sheetDragDismiss={{ enabled: $isMobile, onClose }}
      in:responsiveModalInTransition
      out:responsiveModalOutTransition
      role="dialog" use:modalLifecycle={{ trapFocus: false, restoreFocus: true }}
      aria-modal="true"
      aria-label={ariaLabel}
    >
      {#if $isMobile}
        <div class="sheet-handle-zone" aria-hidden="true">
          <div class="sheet-handle"></div>
        </div>
      {/if}

      <header class="share-header">
        <div class="header-text">
          <h2 class="modal-title">{title}</h2>
          {#if subtitle}
            <p class="modal-subtitle">{subtitle}</p>
          {/if}
        </div>
        <button type="button" class="btn-close" on:click={onClose} aria-label="Close">
          <Icon name="x" size={18} />
        </button>
      </header>

      <div class="share-body">
        <!-- Live Preview Stage: pinned on mobile, left column on desktop/tablet/landscape -->
        <section class="preview-stage" aria-label="Card preview">
          <div class="canvas-wrap">
            <div class="canvas-frame" class:story={aspectRatio === "9:16"}>
              <slot name="canvas" />
            </div>
          </div>

          <div class="preview-toolbar">
            <div class="ratio-pill" role="group" aria-label="Aspect ratio">
              <button
                type="button"
                class="ratio-btn"
                class:active={aspectRatio === "1:1"}
                aria-pressed={aspectRatio === "1:1"}
                on:click={() => onAspectRatioChange("1:1")}
              >
                Square <span class="ratio-meta">1:1</span>
              </button>
              <button
                type="button"
                class="ratio-btn"
                class:active={aspectRatio === "9:16"}
                aria-pressed={aspectRatio === "9:16"}
                on:click={() => onAspectRatioChange("9:16")}
              >
                Story <span class="ratio-meta">9:16</span>
              </button>
            </div>
            {#if caption}
              <span class="preview-caption">{caption}</span>
            {/if}
          </div>
        </section>

        <!-- Focused Tabbed Editor Dock -->
        <section class="editor-dock">
          <div class="tab-bar" role="tablist" aria-label="Customization sections">
            {#each tabs as tab (tab.id)}
              <button
                type="button"
                role="tab"
                class="tab-btn"
                class:active={activeTab === tab.id}
                aria-selected={activeTab === tab.id}
                on:click={() => onTabChange(tab.id)}
              >
                <span>{tab.label}</span>
                {#if tab.badge}
                  <span class="tab-badge">{tab.badge}</span>
                {/if}
              </button>
            {/each}
          </div>

          <div class="tab-content" role="tabpanel">
            {#if activeTab === "theme"}
              <div class="preset-grid">
                {#each CARD_THEMES as t (t.id)}
                  <button
                    type="button"
                    class="preset-card"
                    class:active={theme === t.id}
                    aria-pressed={theme === t.id}
                    on:click={() => onThemeChange(t.id)}
                    title={t.long}
                  >
                    <span class="preset-thumb thumb-{t.id}" aria-hidden="true">
                      {#if t.id === "poster"}
                        <span class="mini-art"></span>
                        <span class="mini-line w70"></span>
                        <span class="mini-line w45 muted"></span>
                      {:else if t.id === "vivid"}
                        <span class="mini-art"></span>
                        <span class="mini-line w75"></span>
                        <span class="mini-line w40 muted"></span>
                      {:else if t.id === "vinyl"}
                        <span class="mini-vinyl-wrap">
                          <span class="mini-disc"></span>
                          <span class="mini-jacket"></span>
                        </span>
                        <span class="mini-line w60 center"></span>
                      {:else if t.id === "paper"}
                        <span class="mini-rule-accent"></span>
                        <span class="mini-art light"></span>
                        <span class="mini-line w70 dark"></span>
                        <span class="mini-line w45 dark muted"></span>
                      {:else if t.id === "polaroid"}
                        <span class="mini-polaroid">
                          <span class="mini-polaroid-photo"></span>
                          <span class="mini-line w65 dark"></span>
                        </span>
                      {:else if t.id === "swiss"}
                        <span class="mini-swiss-bar"></span>
                        <span class="mini-art flat"></span>
                        <span class="mini-swiss-rule"></span>
                        <span class="mini-line w70"></span>
                      {/if}
                    </span>
                    <span class="preset-label">{t.label}</span>
                  </button>
                {/each}
              </div>
            {:else if activeTab === "text"}
              <div class="text-controls">
                <div class="group-header">
                  <span class="group-label">Font</span>
                  {#if hasTextOverrides}
                    <button type="button" class="reset-link" on:click={resetTextStyle}>
                      Reset
                    </button>
                  {/if}
                </div>

                <div class="font-grid">
                  {#each CARD_FONTS as f (f.id)}
                    <button
                      type="button"
                      class="font-tile"
                      class:active={fontId === f.id}
                      aria-pressed={fontId === f.id}
                      on:click={() => onFontChange(f.id)}
                    >
                      <span class="font-specimen" style="font-family: {f.family};">Aa</span>
                      <span class="font-name">{f.label}</span>
                    </button>
                  {/each}
                </div>

                <div class="group-header color-header">
                  <span class="group-label">Text color</span>
                  <span class="group-hint">
                    {textColor === "auto" ? "Auto" : textColor.toUpperCase()}
                  </span>
                </div>

                <div class="color-row">
                  {#each CARD_TEXT_COLORS as c (c.id)}
                    <button
                      type="button"
                      class="color-swatch"
                      class:auto={c.value === "auto"}
                      class:active={textColor.toLowerCase() === c.value.toLowerCase()}
                      aria-pressed={textColor.toLowerCase() === c.value.toLowerCase()}
                      aria-label={`Text color: ${c.label}`}
                      title={c.label}
                      on:click={() => onTextColorChange(c.value)}
                    >
                      <span
                        class="swatch-fill"
                        style={c.value === "auto" ? "" : `background: ${c.value};`}
                      >
                        {#if c.value === "auto"}
                          <span class="auto-glyph">A</span>
                        {/if}
                      </span>
                    </button>
                  {/each}

                  <label
                    class="color-swatch custom-swatch"
                    class:active={isCustomColor}
                    title="Custom color"
                    aria-label="Custom text color"
                  >
                    <input
                      type="color"
                      value={textColor === "auto" ? "#ffffff" : textColor}
                      on:input={handleCustomColorInput}
                    />
                    <span
                      class="swatch-fill custom-fill"
                      style={isCustomColor ? `background: ${textColor};` : ""}
                    >
                      <span class="picker-plus" aria-hidden="true">+</span>
                    </span>
                  </label>
                </div>
              </div>
            {:else}
              <slot name="extra-tab" />
            {/if}
          </div>
        </section>
      </div>

      <footer class="share-actions">
        <button type="button" class="action-btn secondary" on:click={onSave} disabled={isSaving}>
          <Icon name="download" size={16} />
          <span>{isSaving ? "Saving..." : "Save"}</span>
        </button>

        {#if $isMobile}
          <button
            type="button"
            class="action-btn icon-only"
            on:click={onCopy}
            disabled={isCopying}
            title="Copy image"
            aria-label="Copy image"
          >
            <Icon name="copy" size={16} />
          </button>
          <button type="button" class="action-btn primary" on:click={onShare}>
            <Icon name="share" size={16} />
            <span>Share</span>
          </button>
        {:else}
          <button
            type="button"
            class="action-btn icon-only"
            on:click={onShare}
            title="Share"
            aria-label="Share"
          >
            <Icon name="share" size={16} />
          </button>
          <button type="button" class="action-btn primary" on:click={onCopy} disabled={isCopying}>
            <Icon name="copy" size={16} />
            <span>{isCopying ? "Copying..." : "Copy image"}</span>
          </button>
        {/if}
      </footer>
    </div>
  </div>
{/if}

<style>
  .share-overlay {
    position: fixed;
    inset: 0;
    z-index: var(--z-modal, 4000);
    display: flex;
    align-items: center;
    justify-content: center;
    padding: calc(16px + var(--safe-area-top, 0px)) 16px calc(16px + var(--safe-area-bottom, 0px));
    background: var(--backdrop-modal);
    backdrop-filter: var(--modal-backdrop-blur, blur(6px));
    -webkit-backdrop-filter: var(--modal-backdrop-blur, blur(6px));
    overscroll-behavior: contain;
  }

  .share-modal {
    display: flex;
    flex-direction: column;
    width: 100%;
    max-width: 820px;
    max-height: min(88dvh, 660px);
    background: var(--bg-elevated);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-lg, 12px);
    box-shadow: 0 28px 80px rgba(0, 0, 0, 0.65);
    overflow: hidden;
    color: var(--text-primary);
  }

  .sheet-handle-zone {
    display: flex;
    justify-content: center;
    padding: 9px 0 3px;
    flex-shrink: 0;
  }

  .sheet-handle {
    width: 36px;
    height: 4px;
    border-radius: 999px;
    background: rgba(255, 255, 255, 0.22);
  }

  .share-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    padding: 14px 18px;
    border-bottom: 1px solid var(--border-subtle);
    flex-shrink: 0;
  }

  .header-text {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
  }

  .modal-title {
    margin: 0;
    font-size: 0.98rem;
    font-weight: 700;
    color: var(--text-primary);
    line-height: 1.2;
    letter-spacing: -0.01em;
  }

  .modal-subtitle {
    margin: 0;
    font-size: 0.76rem;
    color: rgba(255, 255, 255, 0.62);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .btn-close {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 34px;
    height: 34px;
    border-radius: 50%;
    border: none;
    background: var(--surface-subtle);
    color: rgba(255, 255, 255, 0.72);
    cursor: pointer;
    flex-shrink: 0;
    transition: background 0.14s ease, color 0.14s ease;
  }

  .btn-close:hover {
    background: var(--surface-subtle-hover);
    color: var(--text-primary);
  }

  /* ── Main Studio Split (Desktop & Tablet) ──────────────── */
  .share-body {
    display: grid;
    grid-template-columns: minmax(0, 1.05fr) minmax(0, 1fr);
    flex: 1 1 auto;
    min-height: 0;
    overflow: hidden;
  }

  .preview-stage {
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 14px;
    padding: 20px;
    background: #0d0e13;
    border-right: 1px solid var(--border-subtle);
    min-width: 0;
    min-height: 0;
  }

  .canvas-wrap {
    flex: 1 1 auto;
    min-height: 0;
    width: 100%;
    display: flex;
    align-items: center;
    justify-content: center;
  }

  .canvas-frame {
    position: relative;
    height: min(100%, 340px);
    max-width: min(100%, 340px);
    aspect-ratio: 1 / 1;
    border-radius: 12px;
    overflow: hidden;
    box-shadow: 0 18px 48px rgba(0, 0, 0, 0.6);
    background: #090a0e;
  }

  .canvas-frame.story {
    height: min(100%, 370px);
    max-width: min(100%, 208px);
    aspect-ratio: 9 / 16;
  }

  .canvas-frame :global(canvas) {
    display: block;
    width: 100%;
    height: 100%;
  }

  .preview-toolbar {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 10px;
    flex-wrap: wrap;
    flex-shrink: 0;
  }

  .ratio-pill {
    display: inline-flex;
    padding: 3px;
    border-radius: 999px;
    background: var(--surface-subtle);
    border: 1px solid var(--border-subtle);
  }

  .ratio-btn {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    padding: 6px 12px;
    border-radius: 999px;
    border: none;
    background: transparent;
    color: rgba(255, 255, 255, 0.64);
    font: inherit;
    font-size: 0.76rem;
    font-weight: 600;
    cursor: pointer;
    transition: background 0.14s ease, color 0.14s ease;
  }

  .ratio-btn:hover {
    color: var(--text-primary);
  }

  .ratio-btn.active {
    background: var(--surface-subtle-hover);
    color: var(--text-primary);
  }

  .ratio-meta {
    font-size: 0.68rem;
    opacity: 0.68;
    font-weight: 500;
  }

  .preview-caption {
    font-size: 0.72rem;
    color: rgba(255, 255, 255, 0.48);
  }

  /* ── Tabbed Editor Dock ────────────────────────────────── */
  .editor-dock {
    display: flex;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
    background: var(--bg-elevated);
  }

  .tab-bar {
    display: grid;
    grid-auto-flow: column;
    grid-auto-columns: 1fr;
    gap: 4px;
    padding: 12px 16px 0;
    flex-shrink: 0;
  }

  .tab-btn {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 6px;
    min-height: 36px;
    padding: 0 10px;
    border: none;
    border-bottom: 2px solid transparent;
    background: transparent;
    color: rgba(255, 255, 255, 0.56);
    font: inherit;
    font-size: 0.82rem;
    font-weight: 650;
    cursor: pointer;
    transition: color 0.14s ease, border-color 0.14s ease;
  }

  .tab-btn:hover {
    color: rgba(255, 255, 255, 0.88);
  }

  .tab-btn.active {
    color: var(--text-primary);
    border-bottom-color: var(--text-primary);
  }

  .tab-badge {
    font-size: 0.68rem;
    font-weight: 700;
    padding: 1px 6px;
    border-radius: 999px;
    background: rgba(255, 255, 255, 0.1);
    color: rgba(255, 255, 255, 0.82);
  }

  .tab-content {
    flex: 1 1 auto;
    min-height: 0;
    overflow-y: auto;
    padding: 16px;
    border-top: 1px solid var(--border-subtle);
    overscroll-behavior: contain;
  }

  /* ── Theme Miniature Cards ─────────────────────────────── */
  .preset-grid {
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
    gap: 10px;
  }

  .preset-card {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 7px;
    padding: 8px;
    border-radius: 12px;
    border: 1.5px solid rgba(255, 255, 255, 0.08);
    background: rgba(255, 255, 255, 0.03);
    color: rgba(255, 255, 255, 0.72);
    font: inherit;
    cursor: pointer;
    transition: border-color 0.15s ease, background 0.15s ease, color 0.15s ease, transform 0.12s ease;
  }

  .preset-card:hover {
    background: var(--surface-subtle);
    color: var(--text-primary);
  }

  .preset-card:active {
    transform: scale(0.97);
  }

  .preset-card.active {
    border-color: var(--text-primary);
    background: rgba(255, 255, 255, 0.1);
    color: var(--text-primary);
  }

  .preset-thumb {
    width: 100%;
    aspect-ratio: 4 / 3;
    border-radius: 7px;
    padding: 7px;
    box-sizing: border-box;
    display: flex;
    flex-direction: column;
    justify-content: flex-end;
    gap: 4px;
    overflow: hidden;
    position: relative;
  }

  .preset-label {
    font-size: 0.75rem;
    font-weight: 600;
    line-height: 1;
  }

  .thumb-poster {
    background: linear-gradient(160deg, #2d3042 0%, #0c0d12 100%);
  }

  .thumb-vivid {
    background: linear-gradient(135deg, #6c5ce7 0%, #c04d8a 60%, #2a183b 100%);
  }

  .thumb-vinyl {
    background: linear-gradient(180deg, #1a1b22 0%, #0b0c10 100%);
    align-items: center;
    justify-content: center;
  }

  .thumb-paper {
    background: #f5f2eb;
  }

  .thumb-polaroid {
    background: #141418;
    align-items: center;
    justify-content: center;
  }

  .thumb-swiss {
    background: #0b0c10;
    border: 1px solid var(--border-subtle);
  }

  .mini-art {
    width: 52%;
    aspect-ratio: 1 / 1;
    border-radius: 4px;
    background: rgba(255, 255, 255, 0.24);
    margin: 0 auto auto;
  }

  .mini-art.light {
    background: rgba(24, 24, 27, 0.18);
  }

  .mini-art.flat {
    border-radius: 2px;
    width: 48%;
  }

  .mini-line {
    height: 3px;
    border-radius: 2px;
    background: rgba(255, 255, 255, 0.82);
  }

  .mini-line.dark {
    background: rgba(24, 24, 27, 0.8);
  }

  .mini-line.muted {
    opacity: 0.45;
  }

  .mini-line.center {
    margin: 0 auto;
  }

  .w75 { width: 75%; }
  .w70 { width: 70%; }
  .w65 { width: 65%; }
  .w60 { width: 60%; }
  .w45 { width: 45%; }
  .w40 { width: 40%; }

  .mini-vinyl-wrap {
    position: relative;
    width: 42px;
    height: 28px;
    display: block;
    margin-bottom: 4px;
  }

  .mini-disc {
    position: absolute;
    right: 2px;
    top: 2px;
    width: 24px;
    height: 24px;
    border-radius: 50%;
    background: radial-gradient(circle, #6c5ce7 24%, #09090b 26%, #27272a 65%, #09090b 100%);
  }

  .mini-jacket {
    position: absolute;
    left: 2px;
    top: 0;
    width: 28px;
    height: 28px;
    border-radius: 3px;
    background: rgba(255, 255, 255, 0.24);
    box-shadow: 2px 0 6px rgba(0, 0, 0, 0.5);
  }

  .mini-rule-accent {
    width: 16px;
    height: 2px;
    background: #6c5ce7;
    border-radius: 1px;
  }

  .mini-polaroid {
    width: 60%;
    height: 86%;
    background: #f4f1ea;
    border-radius: 3px;
    padding: 4px 4px 7px;
    box-sizing: border-box;
    display: flex;
    flex-direction: column;
    justify-content: space-between;
    transform: rotate(-4deg);
    box-shadow: 0 4px 10px rgba(0, 0, 0, 0.45);
  }

  .mini-polaroid-photo {
    width: 100%;
    flex: 1 1 auto;
    border-radius: 1px;
    background: rgba(24, 24, 27, 0.28);
    margin-bottom: 4px;
  }

  .mini-swiss-bar {
    width: 18px;
    height: 2px;
    background: #6c5ce7;
  }

  .mini-swiss-rule {
    width: 100%;
    height: 1px;
    background: rgba(255, 255, 255, 0.2);
  }

  /* ── Text Tab (Fonts + Color Swatches) ─────────────────── */
  .text-controls {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  .group-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
  }

  .color-header {
    margin-top: 6px;
  }

  .group-label {
    font-size: 0.7rem;
    font-weight: 700;
    letter-spacing: 0.06em;
    text-transform: uppercase;
    color: rgba(255, 255, 255, 0.5);
  }

  .group-hint {
    font-size: 0.7rem;
    font-family: var(--font-mono);
    color: rgba(255, 255, 255, 0.45);
  }

  .reset-link {
    border: none;
    background: transparent;
    color: rgba(255, 255, 255, 0.72);
    font: inherit;
    font-size: 0.72rem;
    font-weight: 600;
    cursor: pointer;
    padding: 2px 4px;
    border-radius: 5px;
  }

  .reset-link:hover {
    color: var(--text-primary);
    background: var(--surface-subtle);
  }

  .font-grid {
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
    gap: 8px;
  }

  .font-tile {
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 3px;
    min-height: 54px;
    padding: 8px 6px;
    border-radius: 10px;
    border: 1.5px solid rgba(255, 255, 255, 0.08);
    background: rgba(255, 255, 255, 0.035);
    color: rgba(255, 255, 255, 0.76);
    cursor: pointer;
    transition: border-color 0.14s ease, background 0.14s ease, color 0.14s ease;
  }

  .font-tile:hover {
    background: var(--surface-subtle);
    color: var(--text-primary);
  }

  .font-tile.active {
    border-color: var(--text-primary);
    background: var(--surface-subtle-hover);
    color: var(--text-primary);
  }

  .font-specimen {
    font-size: 1.05rem;
    font-weight: 700;
    line-height: 1.1;
  }

  .font-name {
    font-size: 0.68rem;
    font-weight: 600;
    opacity: 0.72;
  }

  .color-row {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 4px;
  }

  .color-swatch {
    position: relative;
    width: 38px;
    height: 38px;
    padding: 4px;
    border-radius: 999px;
    border: 1.5px solid transparent;
    background: transparent;
    cursor: pointer;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    transition: border-color 0.14s ease, transform 0.12s ease;
  }

  .color-swatch:hover {
    transform: scale(1.06);
  }

  .color-swatch.active {
    border-color: var(--text-primary);
  }

  .swatch-fill {
    width: 100%;
    height: 100%;
    border-radius: 999px;
    border: 1px solid var(--border-subtle);
    display: inline-flex;
    align-items: center;
    justify-content: center;
    box-sizing: border-box;
  }

  .color-swatch.auto .swatch-fill {
    background: linear-gradient(135deg, #27272a 0%, #f4f1ea 100%);
  }

  .auto-glyph {
    font-size: 0.68rem;
    font-weight: 800;
    color: #18181b;
  }

  .custom-swatch input[type="color"] {
    position: absolute;
    inset: 0;
    opacity: 0;
    cursor: pointer;
    width: 100%;
    height: 100%;
    border: none;
    padding: 0;
  }

  .custom-fill {
    background: conic-gradient(#ef4444, #eab308, #22c55e, #3b82f6, #a855f7, #ec4899, #ef4444);
  }

  .picker-plus {
    font-size: 0.88rem;
    font-weight: 800;
    color: var(--text-primary);
    text-shadow: 0 1px 2px rgba(0, 0, 0, 0.75);
    pointer-events: none;
  }

  /* ── Action Bar ────────────────────────────────────────── */
  .share-actions {
    display: flex;
    align-items: center;
    justify-content: flex-end;
    gap: 10px;
    padding: 12px 18px;
    border-top: 1px solid var(--border-subtle);
    background: #101116;
    flex-shrink: 0;
  }

  .action-btn {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 8px;
    min-height: 42px;
    padding: 0 18px;
    border-radius: 11px;
    border: 1px solid transparent;
    font: inherit;
    font-size: 0.85rem;
    font-weight: 650;
    cursor: pointer;
    transition: transform 0.12s ease, background 0.14s ease, opacity 0.14s ease;
  }

  .action-btn:active:not(:disabled) {
    transform: scale(0.97);
  }

  .action-btn:disabled {
    opacity: 0.5;
    cursor: not-allowed;
  }

  .action-btn.secondary {
    background: var(--surface-subtle);
    border-color: rgba(255, 255, 255, 0.1);
    color: var(--text-primary);
  }

  .action-btn.secondary:hover:not(:disabled) {
    background: var(--surface-subtle-hover);
  }

  .action-btn.icon-only {
    width: 42px;
    padding: 0;
    background: var(--surface-subtle);
    border-color: rgba(255, 255, 255, 0.1);
    color: var(--text-primary);
  }

  .action-btn.icon-only:hover:not(:disabled) {
    background: var(--surface-subtle-hover);
  }

  .action-btn.primary {
    background: var(--accent-primary, #6C5CE7);
    color: var(--text-on-accent, #fff);
  }

  .action-btn.primary:hover:not(:disabled) {
    filter: brightness(1.08);
  }

  /* Focus ring for keyboard navigation */
  .share-modal button:focus-visible,
  .custom-swatch:focus-within {
    outline: 2px solid #fff;
    outline-offset: 2px;
  }

  /* ── Mobile Portrait Bottom Sheet ──────────────────────── */
  .share-overlay.mobile-menu-backdrop {
    align-items: flex-end;
    padding: 0;
    background: rgba(0, 0, 0, 0.68);
    backdrop-filter: none;
    -webkit-backdrop-filter: none;
  }

  .share-modal.mobile-menu-sheet {
    max-width: 100%;
    height: min(92dvh, 760px);
    max-height: 92dvh;
    border-radius: 22px 22px 0 0;
    border-bottom: none;
  }

  .share-modal.mobile-menu-sheet .share-header {
    padding: 8px 16px 10px;
  }

  .share-modal.mobile-menu-sheet .share-body {
    display: flex;
    flex-direction: column;
    overflow: hidden;
  }

  .share-modal.mobile-menu-sheet .preview-stage {
    flex: 0 0 auto;
    padding: 12px 16px 10px;
    gap: 10px;
    border-right: none;
    border-bottom: 1px solid var(--border-subtle);
  }

  .share-modal.mobile-menu-sheet .canvas-frame {
    height: clamp(160px, 28dvh, 240px);
    max-width: min(100%, 240px);
  }

  .share-modal.mobile-menu-sheet .canvas-frame.story {
    height: clamp(180px, 31dvh, 260px);
    max-width: min(100%, 146px);
  }

  .share-modal.mobile-menu-sheet .editor-dock {
    flex: 1 1 auto;
    min-height: 0;
  }

  .share-modal.mobile-menu-sheet .tab-bar {
    padding: 6px 14px 0;
  }

  .share-modal.mobile-menu-sheet .tab-btn {
    min-height: 40px;
  }

  .share-modal.mobile-menu-sheet .tab-content {
    padding: 12px 16px;
  }

  .share-modal.mobile-menu-sheet .share-actions {
    padding: 10px 14px calc(10px + var(--safe-area-bottom, 0px));
  }

  .share-modal.mobile-menu-sheet .action-btn {
    min-height: 44px;
  }

  .share-modal.mobile-menu-sheet .action-btn.secondary,
  .share-modal.mobile-menu-sheet .action-btn.primary {
    flex: 1 1 0;
  }

  /* ── Tablet centered floating sheet ────────────────────── */
  @media (min-width: 768px) and (min-height: 541px) {
    .share-overlay.mobile-menu-backdrop {
      align-items: center;
      padding: 20px;
    }

    .share-modal.mobile-menu-sheet {
      max-width: min(780px, 100%);
      height: min(82dvh, 620px);
      max-height: min(82dvh, 620px);
      border-radius: var(--radius-lg, 12px);
      border-bottom: 1px solid var(--border-subtle);
    }

    .share-modal.mobile-menu-sheet .share-body {
      display: grid;
      grid-template-columns: minmax(0, 1.05fr) minmax(0, 1fr);
    }

    .share-modal.mobile-menu-sheet .preview-stage {
      border-bottom: none;
      border-right: 1px solid var(--border-subtle);
      padding: 18px;
    }

    .share-modal.mobile-menu-sheet .canvas-frame {
      height: min(100%, 300px);
      max-width: min(100%, 300px);
    }

    .share-modal.mobile-menu-sheet .canvas-frame.story {
      height: min(100%, 330px);
      max-width: min(100%, 186px);
    }
  }

  /* ── Compact Landscape Phones ──────────────────────────── */
  @media (orientation: landscape) and (max-height: 540px) {
    .share-modal.mobile-menu-sheet {
      height: 94dvh;
      max-height: 94dvh;
    }

    .share-modal.mobile-menu-sheet .share-body {
      display: grid;
      grid-template-columns: minmax(0, 0.9fr) minmax(0, 1.1fr);
    }

    .share-modal.mobile-menu-sheet .preview-stage {
      border-bottom: none;
      border-right: 1px solid var(--border-subtle);
      padding: 10px 12px;
      gap: 8px;
    }

    .share-modal.mobile-menu-sheet .canvas-frame {
      height: min(100%, 190px);
      max-width: min(100%, 190px);
    }

    .share-modal.mobile-menu-sheet .canvas-frame.story {
      height: min(100%, 210px);
      max-width: min(100%, 118px);
    }

    .share-modal.mobile-menu-sheet .share-actions {
      padding: 8px 14px calc(8px + var(--safe-area-bottom, 0px));
    }

    .share-modal.mobile-menu-sheet .action-btn {
      min-height: 38px;
    }
  }
</style>
