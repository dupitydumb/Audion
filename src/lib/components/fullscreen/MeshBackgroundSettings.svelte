<script lang="ts">
    import { scaleDuration, appleSheetEase } from "$lib/motion";
  import { fly } from "svelte/transition";
  import { onDestroy } from "svelte";
  import { meshSettings } from "$lib/stores/meshSettings";
  import { lyricsRenderMode } from "$lib/stores/lyrics";
  import { isMobile, registerBackHandler } from "$lib/stores/mobile";
  import {
    fullscreenLayout,
    FULLSCREEN_BLOCK_META,
    applyFullscreenPreset,
    resetFullscreenLayout,
    setDesktopPaneOrder,
    setDesktopAlignment,
    setMobileAlignment,
    setArtworkSize,
    setMobileDockPlacement,
    reorderFullscreenBlock,
    toggleFullscreenBlock,
    type FullscreenPresetId,
  } from "$lib/stores/fullscreenLayout";
  import Icon from "$lib/components/Icon.svelte";

  export let onClose: () => void = () => {};
  export let initialTab: "background" | "layout" = "background";

  let activeTab: "background" | "layout" = initialTab;
  $: activeTab = initialTab;
  $: targetMode = ($isMobile ? "mobile" : "desktop") as "desktop" | "mobile";
  $: activeBlocks =
    targetMode === "mobile"
      ? $fullscreenLayout.mobileBlocks
      : $fullscreenLayout.desktopBlocks;

  const presets: { id: Exclude<FullscreenPresetId, "custom">; label: string }[] = [
    { id: "default", label: "Default" },
    { id: "artwork-focus", label: "Artwork" },
    { id: "lyrics-focus", label: "Lyrics" },
    { id: "thumb-first", label: "Thumb" },
  ];

  let unregisterBack: (() => void) | null = null;
  if ($isMobile) {
    unregisterBack = registerBackHandler(() => {
      onClose();
      return true;
    });
  }

  onDestroy(() => {
    if (unregisterBack) {
      unregisterBack();
      unregisterBack = null;
    }
  });
</script>

<div
  class="mesh-settings-panel"
  class:mobile-sheet={$isMobile}
  transition:fly={{ y: $isMobile ? 48 : -10, duration: scaleDuration(180), easing: appleSheetEase }}
>
  <div class="panel-header">
    <div class="tab-pills" role="tablist" aria-label="Fullscreen settings">
      <button
        type="button"
        role="tab"
        aria-selected={activeTab === "background"}
        class="tab-pill"
        class:active={activeTab === "background"}
        on:click={() => (activeTab = "background")}
      >
        Background
      </button>
      <button
        type="button"
        role="tab"
        aria-selected={activeTab === "layout"}
        class="tab-pill"
        class:active={activeTab === "layout"}
        on:click={() => (activeTab = "layout")}
      >
        Layout
      </button>
    </div>
    <button type="button" class="close-btn" on:click={onClose} aria-label="Close">
      <Icon name="x" size={14} />
    </button>
  </div>

  <div class="panel-scroll">
    {#if activeTab === "background"}
      <label class="row toggle-row">
        <span>Animated mesh</span>
        <span class="switch">
          <input type="checkbox" bind:checked={$meshSettings.enabled} />
          <span class="switch-track"><span class="switch-thumb"></span></span>
        </span>
      </label>

      <div class="row" class:disabled={!$meshSettings.enabled}>
        <span>Speed</span>
        <input
          type="range"
          min="0.25"
          max="2.5"
          step="0.05"
          bind:value={$meshSettings.speed}
          disabled={!$meshSettings.enabled}
        />
      </div>

      <div class="row" class:disabled={!$meshSettings.enabled}>
        <span>Blur</span>
        <input
          type="range"
          min="0"
          max="100"
          step="1"
          bind:value={$meshSettings.blur}
          disabled={!$meshSettings.enabled}
        />
      </div>

      <div class="row" class:disabled={!$meshSettings.enabled}>
        <span>Opacity</span>
        <input
          type="range"
          min="0.1"
          max="1"
          step="0.05"
          bind:value={$meshSettings.opacity}
          disabled={!$meshSettings.enabled}
        />
      </div>

      <div class="row" class:disabled={!$meshSettings.enabled}>
        <span>Saturation</span>
        <input
          type="range"
          min="0.5"
          max="4"
          step="0.05"
          bind:value={$meshSettings.saturation}
          disabled={!$meshSettings.enabled}
        />
      </div>

      <div class="row" class:disabled={!$meshSettings.enabled}>
        <span>Quality <em class:warn={$meshSettings.quality > 160}>{$meshSettings.quality}px</em></span>
        <input
          type="range"
          min="16"
          max="256"
          step="8"
          bind:value={$meshSettings.quality}
          disabled={!$meshSettings.enabled}
        />
      </div>

      <div class="row" class:disabled={!$meshSettings.enabled}>
        <span>Spread</span>
        <input
          type="range"
          min="0.05"
          max="0.4"
          step="0.01"
          bind:value={$meshSettings.spread}
          disabled={!$meshSettings.enabled}
        />
      </div>

      <div class="row" class:disabled={!$meshSettings.enabled}>
        <span>Sharpness</span>
        <input
          type="range"
          min="1.5"
          max="8"
          step="0.1"
          bind:value={$meshSettings.sharpness}
          disabled={!$meshSettings.enabled}
        />
      </div>

      <div class="row" class:disabled={!$meshSettings.enabled}>
        <span>Colors</span>
        <div class="segmented">
          <button
            type="button"
            class:active={$meshSettings.colorMode === "true"}
            disabled={!$meshSettings.enabled}
            on:click={() => ($meshSettings.colorMode = "true")}
          >
            True top
          </button>
          <button
            type="button"
            class:active={$meshSettings.colorMode === "dark"}
            disabled={!$meshSettings.enabled}
            on:click={() => ($meshSettings.colorMode = "dark")}
          >
            Dark only
          </button>
        </div>
      </div>

      <button type="button" class="reset-btn" on:click={() => meshSettings.reset()}>
        Reset background
      </button>

      <div class="divider"></div>

      <label class="row toggle-row">
        <span>Dynamic lyrics layout</span>
        <span class="switch">
          <input
            type="checkbox"
            checked={$lyricsRenderMode === "dynamic"}
            on:change={(e) =>
              lyricsRenderMode.set(e.currentTarget.checked ? "dynamic" : "legacy")}
          />
          <span class="switch-track"><span class="switch-thumb"></span></span>
        </span>
      </label>
    {:else}
      <!-- Layout Customization Tab -->
      <div class="layout-group">
        <span class="group-label">Presets</span>
        <div class="segmented segmented-4">
          {#each presets as p}
            <button
              type="button"
              class:active={$fullscreenLayout.preset === p.id}
              on:click={() => applyFullscreenPreset(p.id)}
            >
              {p.label}
            </button>
          {/each}
        </div>
      </div>

      {#if targetMode === "desktop"}
        <div class="row">
          <span>Panes</span>
          <div class="segmented">
            <button
              type="button"
              class:active={$fullscreenLayout.desktopPaneOrder === "player-left"}
              on:click={() => setDesktopPaneOrder("player-left")}
            >
              Left
            </button>
            <button
              type="button"
              class:active={$fullscreenLayout.desktopPaneOrder === "player-right"}
              on:click={() => setDesktopPaneOrder("player-right")}
            >
              Right
            </button>
            <button
              type="button"
              class:active={$fullscreenLayout.desktopPaneOrder === "centered"}
              on:click={() => setDesktopPaneOrder("centered")}
            >
              Center
            </button>
          </div>
        </div>
      {:else}
        <div class="row">
          <span>Action bar</span>
          <div class="segmented">
            <button
              type="button"
              class:active={$fullscreenLayout.mobileDockPlacement === "bottom"}
              on:click={() => setMobileDockPlacement("bottom")}
            >
              Bottom
            </button>
            <button
              type="button"
              class:active={$fullscreenLayout.mobileDockPlacement === "header"}
              on:click={() => setMobileDockPlacement("header")}
            >
              Header
            </button>
          </div>
        </div>
      {/if}

      <div class="row">
        <span>Alignment</span>
        <div class="segmented">
          <button
            type="button"
            class:active={(targetMode === "mobile"
              ? $fullscreenLayout.mobileAlignment
              : $fullscreenLayout.desktopAlignment) === "left"}
            on:click={() =>
              targetMode === "mobile"
                ? setMobileAlignment("left")
                : setDesktopAlignment("left")}
          >
            Left
          </button>
          <button
            type="button"
            class:active={(targetMode === "mobile"
              ? $fullscreenLayout.mobileAlignment
              : $fullscreenLayout.desktopAlignment) === "center"}
            on:click={() =>
              targetMode === "mobile"
                ? setMobileAlignment("center")
                : setDesktopAlignment("center")}
          >
            Center
          </button>
        </div>
      </div>

      <div class="row">
        <span>Artwork</span>
        <div class="segmented">
          <button
            type="button"
            class:active={(targetMode === "mobile"
              ? $fullscreenLayout.mobileArtworkSize
              : $fullscreenLayout.desktopArtworkSize) === "small"}
            on:click={() => setArtworkSize(targetMode, "small")}
          >
            S
          </button>
          <button
            type="button"
            class:active={(targetMode === "mobile"
              ? $fullscreenLayout.mobileArtworkSize
              : $fullscreenLayout.desktopArtworkSize) === "medium"}
            on:click={() => setArtworkSize(targetMode, "medium")}
          >
            M
          </button>
          <button
            type="button"
            class:active={(targetMode === "mobile"
              ? $fullscreenLayout.mobileArtworkSize
              : $fullscreenLayout.desktopArtworkSize) === "large"}
            on:click={() => setArtworkSize(targetMode, "large")}
          >
            L
          </button>
        </div>
      </div>

      <div class="divider"></div>
      <span class="group-label">Component order ({targetMode})</span>

      <div class="block-list">
        {#each activeBlocks as block, idx (block.id)}
          <div class="block-row" class:dim={!block.visible}>
            <span class="block-name">{FULLSCREEN_BLOCK_META[block.id].label}</span>
            <div class="block-actions">
              <button
                type="button"
                class="mini-btn"
                disabled={idx === 0}
                on:click={() => reorderFullscreenBlock(targetMode, idx, idx - 1)}
                aria-label="Move {FULLSCREEN_BLOCK_META[block.id].label} up"
              >
                <Icon name="arrow-up" size={12} />
              </button>
              <button
                type="button"
                class="mini-btn"
                disabled={idx === activeBlocks.length - 1}
                on:click={() => reorderFullscreenBlock(targetMode, idx, idx + 1)}
                aria-label="Move {FULLSCREEN_BLOCK_META[block.id].label} down"
              >
                <Icon name="arrow-down" size={12} />
              </button>
              <label class="switch small-switch">
                <input
                  type="checkbox"
                  checked={block.visible}
                  disabled={block.id === "controls"}
                  on:change={() => toggleFullscreenBlock(targetMode, block.id)}
                  aria-label="Toggle {FULLSCREEN_BLOCK_META[block.id].label}"
                />
                <span class="switch-track"><span class="switch-thumb"></span></span>
              </label>
            </div>
          </div>
        {/each}
      </div>

      <button type="button" class="reset-btn" on:click={resetFullscreenLayout}>
        Reset layout
      </button>
    {/if}
  </div>
</div>

<style>
  .mesh-settings-panel {
    position: absolute;
    top: 72px;
    right: 20px;
    bottom: auto;
    width: 288px;
    max-height: min(76dvh, 540px);
    display: flex;
    flex-direction: column;
    padding: 12px 14px 14px;
    border-radius: 14px;
    background: rgba(20, 20, 22, 0.84);
    backdrop-filter: var(--chrome-blur, blur(18px));
    -webkit-backdrop-filter: var(--chrome-blur, blur(18px));
    border: 1px solid rgba(255, 255, 255, 0.12);
    box-shadow: 0 16px 44px rgba(0, 0, 0, 0.52);
    color: #fff;
    z-index: 120;
    font-size: 12px;
  }

  .mesh-settings-panel.mobile-sheet {
    top: auto;
    left: calc(12px + var(--safe-area-left, 0px));
    right: calc(12px + var(--safe-area-right, 0px));
    bottom: calc(12px + var(--safe-area-bottom, 0px));
    width: auto;
    max-height: 70dvh;
    border-radius: 18px;
  }

  .panel-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    margin-bottom: 10px;
    flex-shrink: 0;
  }

  .tab-pills {
    display: inline-flex;
    background: rgba(255, 255, 255, 0.08);
    padding: 2px;
    border-radius: 8px;
    gap: 2px;
  }

  .tab-pill {
    border: none;
    background: transparent;
    color: rgba(255, 255, 255, 0.65);
    font-size: 11.5px;
    font-weight: 600;
    padding: 5px 10px;
    border-radius: 6px;
    cursor: pointer;
    transition: background 0.15s ease, color 0.15s ease;
  }

  .tab-pill.active {
    background: rgba(255, 255, 255, 0.2);
    color: #fff;
  }

  .panel-scroll {
    overflow-y: auto;
    padding-right: 2px;
  }

  .close-btn {
    background: none;
    border: none;
    color: rgba(255, 255, 255, 0.65);
    cursor: pointer;
    display: flex;
    align-items: center;
    justify-content: center;
    width: 28px;
    height: 28px;
    border-radius: 7px;
  }

  .mesh-settings-panel.mobile-sheet .close-btn {
    min-width: 44px;
    min-height: 44px;
    width: 36px;
    height: 36px;
  }

  .close-btn:hover {
    color: #fff;
    background: rgba(255, 255, 255, 0.1);
  }

  .layout-group {
    display: flex;
    flex-direction: column;
    gap: 5px;
    margin-bottom: 8px;
  }

  .group-label {
    display: block;
    font-size: 10.5px;
    font-weight: 600;
    text-transform: uppercase;
    letter-spacing: 0.05em;
    color: rgba(255, 255, 255, 0.5);
    margin: 4px 0 4px;
  }

  .row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    padding: 5px 0;
    opacity: 1;
    transition: opacity 0.15s ease;
  }

  .row.disabled {
    opacity: 0.4;
  }

  .divider {
    height: 1px;
    margin: 10px 0 6px;
    background: rgba(255, 255, 255, 0.09);
  }

  .row span {
    flex: 0 0 auto;
    color: rgba(255, 255, 255, 0.78);
  }

  .row span em {
    font-style: normal;
    color: rgba(255, 255, 255, 0.4);
    font-size: 10.5px;
    margin-left: 2px;
  }

  .row span em.warn {
    color: rgba(255, 176, 90, 0.9);
  }

  .row input[type="range"] {
    flex: 1;
    accent-color: #fff;
    width: 110px;
  }

  .switch {
    position: relative;
    display: inline-flex;
    width: 34px;
    height: 20px;
    flex: 0 0 auto;
  }

  .switch.small-switch {
    width: 30px;
    height: 17px;
  }

  .switch input {
    position: absolute;
    inset: 0;
    margin: 0;
    opacity: 0;
    cursor: pointer;
    z-index: 1;
  }

  .switch input:disabled {
    cursor: not-allowed;
  }

  .switch-track {
    position: absolute;
    inset: 0;
    border-radius: 999px;
    background: rgba(255, 255, 255, 0.18);
    transition: background 0.18s ease;
  }

  .switch input:checked + .switch-track {
    background: var(--accent-primary, #6C5CE7);
  }

  .switch input:disabled + .switch-track {
    opacity: 0.5;
  }

  .switch-thumb {
    position: absolute;
    top: 2px;
    left: 2px;
    width: 16px;
    height: 16px;
    border-radius: 50%;
    background: #fff;
    transition: transform 0.18s ease;
  }

  .small-switch .switch-thumb {
    width: 13px;
    height: 13px;
  }

  .switch input:checked + .switch-track .switch-thumb {
    transform: translateX(14px);
  }

  .small-switch input:checked + .switch-track .switch-thumb {
    transform: translateX(13px);
  }

  .segmented {
    display: inline-flex;
    background: rgba(255, 255, 255, 0.08);
    border-radius: 7px;
    padding: 2px;
    gap: 2px;
  }

  .segmented-4 {
    display: grid;
    grid-template-columns: repeat(4, 1fr);
    width: 100%;
  }

  .segmented button {
    border: none;
    background: transparent;
    color: rgba(255, 255, 255, 0.68);
    font-size: 11px;
    font-weight: 500;
    padding: 4px 7px;
    border-radius: 5px;
    cursor: pointer;
    transition: background 0.15s ease, color 0.15s ease;
  }

  .segmented button.active {
    background: rgba(255, 255, 255, 0.22);
    color: #fff;
  }

  .block-list {
    display: flex;
    flex-direction: column;
    gap: 5px;
    margin-bottom: 8px;
  }

  .block-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    padding: 5px 8px;
    border-radius: 8px;
    background: rgba(255, 255, 255, 0.06);
  }

  .block-row.dim .block-name {
    opacity: 0.45;
  }

  .block-name {
    font-size: 12px;
    color: rgba(255, 255, 255, 0.9);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .block-actions {
    display: flex;
    align-items: center;
    gap: 4px;
    flex-shrink: 0;
  }

  .mini-btn {
    width: 26px;
    height: 26px;
    border-radius: 6px;
    border: 1px solid rgba(255, 255, 255, 0.12);
    background: rgba(255, 255, 255, 0.06);
    color: rgba(255, 255, 255, 0.85);
    display: inline-flex;
    align-items: center;
    justify-content: center;
    cursor: pointer;
    padding: 0;
  }

  .mesh-settings-panel.mobile-sheet .mini-btn {
    min-width: 44px;
    min-height: 44px;
    width: 34px;
    height: 34px;
  }

  .mini-btn:disabled {
    opacity: 0.28;
    cursor: not-allowed;
  }

  .mini-btn:hover:not(:disabled) {
    background: rgba(255, 255, 255, 0.18);
  }

  .reset-btn {
    margin-top: 6px;
    width: 100%;
    padding: 7px;
    border-radius: 8px;
    border: 1px solid rgba(255, 255, 255, 0.12);
    background: rgba(255, 255, 255, 0.06);
    color: rgba(255, 255, 255, 0.82);
    font-size: 11.5px;
    font-weight: 500;
    cursor: pointer;
    transition: background 0.15s ease;
  }

  .reset-btn:hover {
    background: rgba(255, 255, 255, 0.14);
    color: #fff;
  }
</style>
