<script lang="ts">
  import { onMount } from "svelte";
  import { get } from "svelte/store";
  import { _ } from "svelte-i18n";
  import { slide } from "svelte/transition";
  import Icon from "$lib/components/Icon.svelte";
  import { confirm } from "$lib/stores/dialogs";
  import { isTauri } from "$lib/api/tauri";
  import {
    theme,
    openSkinStudio,
    exportSkinPackage,
  } from "$lib/stores/theme";
  import {
    localSkins,
    skinsLoading,
    refreshLocalSkins,
    openSkinsFolder,
    applyLocalSkin,
    removeLocalSkin,
    importSkinToFolder,
  } from "$lib/stores/skins";
  import ThemeBrowserSection from "$lib/components/settings/ThemeBrowserSection.svelte";
  import AdvancedGroup from "$lib/components/settings/AdvancedGroup.svelte";
  import type { LocalSkinInfo } from "$lib/api/tauri";

  export let open: boolean = true;
  export let advancedOpen: boolean = false;

  let activeTab: "installed" | "community" = "installed";

  let customCssInput = $theme.customCss || "";
  $: {
    customCssInput = $theme.customCss || "";
  }

  function handleCustomCssBlur() {
    if (customCssInput !== $theme.customCss) {
      theme.setCustomCss(customCssInput);
    }
  }

  let pkgName = "";
  let pkgAuthor = "";
  let pkgDescription = "";
  let pkgExportError = "";
  let pkgExportSuccess = "";

  async function handleExport() {
    const state = get(theme);
    const name = pkgName.trim() || state.skinName || "My Skin";
    const pkg = exportSkinPackage(state, name, pkgAuthor || state.skinAuthor, pkgDescription || state.skinDescription);
    const json = JSON.stringify(pkg, null, 2);
    const fileName = name.replace(/[^a-z0-9_-]/gi, "_").toLowerCase() + ".audionskin";

    if (isTauri()) {
      try {
        const { save } = await import("@tauri-apps/plugin-dialog");
        const { writeTextFile } = await import("@tauri-apps/plugin-fs");
        const path = await save({
          defaultPath: fileName,
          filters: [
            { name: "Audion Skin", extensions: ["audionskin", "audiotheme"] },
            { name: "JSON", extensions: ["json"] },
          ],
        });
        if (!path) return;
        await writeTextFile(path, json);
        pkgExportSuccess = "Skin exported successfully!";
        setTimeout(() => { pkgExportSuccess = ""; }, 3000);
      } catch (e) {
        pkgExportError = String(e);
        setTimeout(() => { pkgExportError = ""; }, 5000);
      }
    } else {
      const blob = new Blob([json], { type: "application/json" });
      const url = URL.createObjectURL(blob);
      const a = document.createElement("a");
      a.href = url;
      a.download = fileName;
      a.click();
      setTimeout(() => URL.revokeObjectURL(url), 1000);
      pkgExportSuccess = "Skin exported successfully!";
      setTimeout(() => { pkgExportSuccess = ""; }, 3000);
    }
  }

  onMount(() => {
    refreshLocalSkins();
  });

  function handleApplySkin(skin: LocalSkinInfo) {
    const chosenScheme = skin.schemes[0];
    applyLocalSkin(skin, chosenScheme);
  }

  function handleSelectScheme(schemeName: string) {
    theme.selectScheme(schemeName);
  }

  function resetToDefault() {
    theme.applyPackage({
      skinName: undefined,
      skinAuthor: undefined,
      skinDescription: undefined,
      customCss: "",
      customJs: "",
      schemes: undefined,
      activeScheme: undefined,
    });
    theme.resetColors();
    theme.setAccentColor("#1DB954");
    theme.setMode("dark");
  }

  async function handleDelete(skin: LocalSkinInfo) {
    const msg = $_("settings.deleteSkinConfirm", {
      default: `Are you sure you want to delete "${skin.name}" from your skins folder?`,
    });
    const ok = await confirm(msg, {
      title: $_("settings.deleteSkin", { default: "Delete Skin" }),
      confirmLabel: $_("common.delete", { default: "Delete" }),
      danger: true,
    });
    if (ok) {
      await removeLocalSkin(skin);
    }
  }

  function handleEditInStudio(skin: LocalSkinInfo) {
    try {
      const raw = JSON.parse(skin.raw_package);
      theme.applyPackage(raw);
      openSkinStudio();
    } catch (e) {
      console.error("Failed to open skin in studio:", e);
    }
  }
</script>

<section class="settings-section skins-section" aria-labelledby="skins-heading">
  <div class="section-header-row skins-header-row">
    <div>
      <h2 class="settings-section-title" id="skins-heading">
        {$_("settings.skins", { default: "Skins & Themes" })}
      </h2>
      <p class="settings-section-desc">
        {$_("settings.skinsSubtitle", {
          default: "Manage custom skins, browse community themes, and style your player",
        })}
      </p>
    </div>

    <div class="header-actions">
      <button
        type="button"
        class="btn-tool"
        id="setting-skins-folder"
        on:click={openSkinsFolder}
        title={$_("settings.openSkinsFolderTitle", {
          default: "Open skins directory in system file explorer",
        })}
      >
        <Icon name="folder" size={14} />
        <span>{$_("settings.openSkinsFolder", { default: "Open Skins Folder" })}</span>
      </button>

      <button
        type="button"
        class="btn-tool"
        on:click={importSkinToFolder}
        title={$_("settings.importSkinFile", { default: "Import skin file into folder" })}
      >
        <Icon name="upload" size={14} />
        <span>{$_("settings.importSkin", { default: "Import" })}</span>
      </button>

      <button
        type="button"
        class="btn-tool btn-studio"
        id="setting-skin-studio"
        on:click={openSkinStudio}
        title={$_("settings.openSkinStudio", { default: "Open Skin Studio" })}
      >
        <Icon name="sparkles" size={14} />
        <span>Skin Studio</span>
      </button>
    </div>
  </div>

  <div class="section-body skins-stack">
    <!-- ── ACTIVE SKIN CARD ── -->
    <div class="settings-card active-card">
      <div class="active-status-row">
        <div class="active-meta-col">
          <span class="active-swatch-dot" style="background-color: {$theme.accentColor};"></span>
          <span class="active-label">{$_("settings.activeSkin", { default: "Active" })}:</span>
          <span class="active-name">{$theme.skinName || "Default Audion (Dark)"}</span>
          {#if $theme.skinAuthor}
            <span class="active-author">by {$theme.skinAuthor}</span>
          {/if}
        </div>

        {#if $theme.skinName}
          <button
            type="button"
            class="btn-reset-skin"
            on:click={resetToDefault}
            title="Reset to default Audion theme"
          >
            Reset
          </button>
        {/if}
      </div>

      {#if $theme.schemes && Object.keys($theme.schemes).length > 1}
        <div class="scheme-inline-selector">
          <span class="scheme-inline-label">{$_("settings.colorScheme", { default: "Scheme" })}:</span>
          <div class="scheme-pill-group">
            {#each Object.keys($theme.schemes) as schemeName}
              {@const isCurrent = ($theme.activeScheme || "Default") === schemeName}
              <button
                type="button"
                class="scheme-pill"
                class:selected={isCurrent}
                on:click={() => handleSelectScheme(schemeName)}
              >
                {#if isCurrent}
                  <Icon name="check" size={11} />
                {/if}
                <span>{schemeName}</span>
              </button>
            {/each}
          </div>
        </div>
      {/if}
    </div>

    <!-- ── SKINS BROWSER CARD (Installed | Community) ── -->
    <div class="settings-card library-card">
      <div class="skins-tabs-bar">
        <div class="skins-segmented" role="tablist" aria-label="Skins view">
          <button
            type="button"
            role="tab"
            class="seg-tab"
            class:active={activeTab === "installed"}
            aria-selected={activeTab === "installed"}
            on:click={() => (activeTab = "installed")}
          >
            <span>{$_("settings.installedSkins", { default: "Installed" })}</span>
            <span class="seg-count">{$localSkins.length}</span>
          </button>
          <button
            type="button"
            role="tab"
            id="setting-community-skins"
            class="seg-tab"
            class:active={activeTab === "community"}
            aria-selected={activeTab === "community"}
            on:click={() => (activeTab = "community")}
          >
            <span>{$_("settings.themeBrowser", { default: "Community" })}</span>
          </button>
        </div>

        {#if activeTab === "installed"}
          <button
            type="button"
            class="btn-refresh-subtle"
            on:click={refreshLocalSkins}
            disabled={$skinsLoading}
            title={$_("settings.refreshSkins", { default: "Refresh installed skins" })}
          >
            <Icon name="refresh" size={14} className={$skinsLoading ? "spinning" : ""} />
            <span>{$_("settings.refresh", { default: "Refresh" })}</span>
          </button>
        {/if}
      </div>

      {#if activeTab === "installed"}
        <div class="skins-tab-panel" id="setting-installed-skins">
          {#if $skinsLoading && $localSkins.length === 0}
            <div class="skins-loading">
              <div class="spinner"></div>
              <span>Loading skins from folder...</span>
            </div>
          {:else if $localSkins.length === 0}
            <div class="skins-empty-state">
              <div class="empty-icon-wrap">
                <Icon name="palette" size={24} />
              </div>
              <h3>{$_("settings.noSkinsFound", { default: "No custom skins installed" })}</h3>
              <p>
                {$_("settings.noSkinsFoundDesc", {
                  default: "Add .audionskin files to your skins folder or install one from Community.",
                })}
              </p>
              <div class="empty-actions">
                <button type="button" class="btn-tool" on:click={openSkinsFolder}>
                  <Icon name="folder" size={14} />
                  <span>{$_("settings.openSkinsFolder", { default: "Open Skins Folder" })}</span>
                </button>
                <button type="button" class="btn-tool btn-studio" on:click={() => (activeTab = "community")}>
                  <Icon name="globe" size={14} />
                  <span>Browse Community</span>
                </button>
              </div>
            </div>
          {:else}
            <div class="skins-grid">
              {#each $localSkins as skin, i (`${skin.path || skin.id}-${i}`)}
                {@const isActive = $theme.skinName === skin.name}
                <div
                  class="skin-card"
                  class:active={isActive}
                  on:click={() => !isActive && handleApplySkin(skin)}
                  role="button"
                  tabindex="0"
                  on:keydown={(e) => {
                    if (e.key === "Enter" || e.key === " ") {
                      e.preventDefault();
                      if (!isActive) handleApplySkin(skin);
                    }
                  }}
                >
                  <div class="skin-palette-bar">
                    {#if skin.preview_colors && skin.preview_colors.length > 0}
                      {#each skin.preview_colors as color}
                        <span class="palette-swatch" style="background-color: {color};"></span>
                      {/each}
                    {:else}
                      <span class="palette-swatch" style="background-color: {skin.accent_color};"></span>
                    {/if}
                  </div>

                  <div class="skin-card-body">
                    <div class="skin-card-top">
                      <div class="skin-card-title-wrap">
                        <span class="skin-card-title">{skin.name}</span>
                        {#if isActive}
                          <span class="active-badge">
                            <Icon name="check" size={11} />
                            Active
                          </span>
                        {/if}
                      </div>

                      <div class="action-icons" on:click|stopPropagation>
                        <button
                          type="button"
                          class="btn-icon-subtle"
                          title="Edit in Skin Studio"
                          on:click={() => handleEditInStudio(skin)}
                          aria-label="Edit in Skin Studio"
                        >
                          <Icon name="sparkles" size={13} />
                        </button>
                        <button
                          type="button"
                          class="btn-icon-subtle danger"
                          title="Delete Skin"
                          on:click={() => handleDelete(skin)}
                          aria-label="Delete Skin"
                        >
                          <Icon name="trash" size={13} />
                        </button>
                      </div>
                    </div>

                    <span class="skin-card-sub">
                      {skin.schemes_count > 1 ? `${skin.schemes_count} schemes` : "Default scheme"}
                      {#if skin.author} · by {skin.author}{/if}
                    </span>
                  </div>
                </div>
              {/each}
            </div>
          {/if}
        </div>
      {:else}
        <div class="skins-tab-panel">
          <ThemeBrowserSection open={true} embedded={true} />
        </div>
      {/if}
    </div>

    <!-- ── ADVANCED & CUSTOM STYLES (Separate collapsible group) ── -->
    <div id="setting-advanced-skins">
      <AdvancedGroup
        bind:open={advancedOpen}
        title={$_("settings.advancedSettings", { default: "Advanced & Custom Styles" })}
      >
        <div class="settings-card">
          <div class="inner-section" id="setting-custom-css">
            <span class="setting-title">{$_("settings.customCss", { default: "Custom CSS (user.css)" })}</span>
            <span class="setting-description">{$_("settings.customCssDesc", { default: "Live stylesheet injection to style any player element (.player-bar, .sidebar, etc.)" })}</span>
            <textarea
              class="quick-css-input"
              bind:value={customCssInput}
              on:blur={handleCustomCssBlur}
              placeholder="/* Enter custom CSS rules to style any element across Audion (e.g. .player-bar, .sidebar) */"
              rows="4"
              spellcheck="false"
            ></textarea>
          </div>

          <div class="divider"></div>

          <div class="inner-section" id="setting-theme-package">
            <span class="setting-title">{$_("settings.themePackage", { default: "Export Skin Package" })}</span>
            <span class="setting-description">{$_("settings.themePackageDesc", { default: "Save your current theme styling and custom CSS as a shareable .audionskin file" })}</span>

            <div class="pkg-fields">
              <div class="pkg-row-2">
                <input class="pkg-input" type="text" bind:value={pkgName} placeholder={$_("settings.themeNamePlaceholder", { default: "Skin name" })} maxlength="64" />
                <input class="pkg-input" type="text" bind:value={pkgAuthor} placeholder={$_("settings.authorPlaceholder", { default: "Author name" })} maxlength="64" />
              </div>
              <input class="pkg-input" type="text" bind:value={pkgDescription} placeholder={$_("settings.descriptionPlaceholder", { default: "Short description" })} maxlength="120" />
            </div>

            <div class="pkg-actions">
              <button type="button" class="btn-pkg btn-pkg-export" on:click={handleExport}>
                <Icon name="download" size={14} />
                <span>{$_("settings.export", { default: "Export .audionskin" })}</span>
              </button>
            </div>

            {#if pkgExportSuccess}
              <span class="pkg-msg pkg-msg-ok">{pkgExportSuccess}</span>
            {/if}
            {#if pkgExportError}
              <span class="pkg-msg pkg-msg-err">{pkgExportError}</span>
            {/if}
          </div>

          <div class="divider"></div>

          <div class="inner-section" id="setting-custom-js">
            <div class="toggle-container">
              <div class="toggle-info">
                <span class="setting-title">{$_("settings.enableCustomJs", { default: "Enable Custom JavaScript" })}</span>
                <span class="setting-description">{$_("settings.customJsDesc", { default: "Execute custom scripts bundled with installed skins" })}</span>
              </div>
              <button
                type="button"
                class="toggle-btn"
                class:active={$theme.allowCustomJs}
                on:click={() => theme.setAllowCustomJs(!$theme.allowCustomJs)}
                role="switch"
                aria-checked={$theme.allowCustomJs}
                aria-label={$_("settings.enableCustomJs", { default: "Enable Custom JavaScript" })}
              >
                <div class="toggle-handle"></div>
              </button>
            </div>

            <div class="security-warning-card" style="margin-top: 10px;">
              <Icon name="alert-triangle" size={15} className="warning-icon" />
              <span class="warning-text">
                {$_("settings.customJsWarning", { default: "Security Warning: Custom JavaScript allows arbitrary code execution in your app. Only enable if you trust the source." })}
              </span>
            </div>
          </div>
        </div>
      </AdvancedGroup>
    </div>
  </div>
</section>

<style>
  .skins-header-row {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    gap: 16px;
    flex-wrap: wrap;
  }

  .header-actions {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
  }

  .skins-stack {
    display: flex;
    flex-direction: column;
    gap: 16px;
  }

  .btn-tool {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    background-color: var(--bg-surface);
    color: var(--text-primary);
    font-size: 0.8125rem;
    font-weight: 500;
    padding: 7px 12px;
    border-radius: var(--radius-sm, 6px);
    border: 1px solid rgba(255, 255, 255, 0.08);
    cursor: pointer;
    transition: background-color var(--transition-fast), border-color var(--transition-fast);
  }

  .btn-tool:hover {
    background-color: var(--bg-highlight);
    border-color: rgba(255, 255, 255, 0.16);
  }

  .btn-studio {
    color: var(--accent-primary);
    border-color: rgba(var(--accent-primary-rgb, 29, 185, 84), 0.35);
    background-color: rgba(var(--accent-primary-rgb, 29, 185, 84), 0.08);
  }

  .btn-studio:hover {
    background-color: rgba(var(--accent-primary-rgb, 29, 185, 84), 0.14);
    border-color: var(--accent-primary);
  }

  /* Active Skin Card */
  .active-card {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }

  .active-status-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    flex-wrap: wrap;
  }

  .active-meta-col {
    display: flex;
    align-items: center;
    gap: 10px;
    flex-wrap: wrap;
    min-width: 0;
  }

  .active-swatch-dot {
    width: 11px;
    height: 11px;
    border-radius: 50%;
    flex-shrink: 0;
    box-shadow: 0 0 0 2px rgba(255, 255, 255, 0.1);
  }

  .active-label {
    font-size: 0.8125rem;
    color: var(--text-subdued);
  }

  .active-name {
    font-size: 0.875rem;
    font-weight: 600;
    color: var(--text-primary);
  }

  .active-author {
    font-size: 0.8125rem;
    color: var(--text-secondary);
  }

  .scheme-inline-selector {
    display: flex;
    align-items: center;
    gap: 10px;
    flex-wrap: wrap;
    padding-top: 10px;
    border-top: 1px solid rgba(255, 255, 255, 0.06);
  }

  .scheme-inline-label {
    font-size: 0.8125rem;
    color: var(--text-secondary);
  }

  .scheme-pill-group {
    display: flex;
    align-items: center;
    gap: 6px;
    flex-wrap: wrap;
  }

  .scheme-pill {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    font-size: 0.75rem;
    padding: 4px 10px;
    border-radius: var(--radius-full);
    border: 1px solid rgba(255, 255, 255, 0.1);
    background: transparent;
    color: var(--text-secondary);
    cursor: pointer;
    transition: background-color var(--transition-fast), border-color var(--transition-fast), color var(--transition-fast);
  }

  .scheme-pill:hover {
    border-color: var(--text-primary);
    color: var(--text-primary);
  }

  .scheme-pill.selected {
    background: rgba(var(--accent-primary-rgb, 29, 185, 84), 0.14);
    border-color: var(--accent-primary);
    color: var(--accent-primary);
    font-weight: 600;
  }

  .btn-reset-skin {
    font-size: 0.75rem;
    padding: 5px 12px;
    border-radius: var(--radius-sm, 6px);
    background: transparent;
    border: 1px solid rgba(255, 255, 255, 0.1);
    color: var(--text-secondary);
    cursor: pointer;
    transition: background-color var(--transition-fast), color var(--transition-fast);
  }

  .btn-reset-skin:hover {
    background: var(--bg-highlight);
    color: var(--text-primary);
  }

  /* Library Card + Segmented Tabs */
  .library-card {
    display: flex;
    flex-direction: column;
    gap: 16px;
  }

  .skins-tabs-bar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    flex-wrap: wrap;
  }

  .skins-segmented {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    padding: 3px;
    border-radius: var(--radius-sm, 6px);
    background: rgba(255, 255, 255, 0.04);
    border: 1px solid rgba(255, 255, 255, 0.06);
  }

  .seg-tab {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    padding: 6px 12px;
    border-radius: 5px;
    border: none;
    background: transparent;
    color: var(--text-secondary);
    font-size: 0.8125rem;
    font-weight: 500;
    cursor: pointer;
    transition: background-color var(--transition-fast), color var(--transition-fast);
  }

  .seg-tab:hover {
    color: var(--text-primary);
  }

  .seg-tab.active {
    background: var(--bg-highlight);
    color: var(--text-primary);
    font-weight: 600;
  }

  .seg-count {
    font-size: 0.75rem;
    color: var(--text-subdued);
    font-weight: 500;
  }

  .btn-refresh-subtle {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    padding: 6px 10px;
    border-radius: var(--radius-sm, 6px);
    border: none;
    background: transparent;
    color: var(--text-subdued);
    font-size: 0.8125rem;
    cursor: pointer;
    transition: background-color var(--transition-fast), color var(--transition-fast);
  }

  .btn-refresh-subtle:hover:not(:disabled) {
    background: var(--bg-highlight);
    color: var(--text-primary);
  }

  .btn-refresh-subtle:disabled {
    opacity: 0.5;
    cursor: not-allowed;
  }

  .skins-loading {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 10px;
    padding: 32px 16px;
    color: var(--text-subdued);
    font-size: 0.875rem;
  }

  .spinner {
    width: 18px;
    height: 18px;
    border: 2px solid var(--border-color);
    border-top-color: var(--accent-primary);
    border-radius: 50%;
    animation: spin 0.7s linear infinite;
  }

  /* Skins Grid */
  .skins-grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(240px, 1fr));
    gap: 12px;
  }

  .skin-card {
    background: rgba(255, 255, 255, 0.025);
    border: 1px solid rgba(255, 255, 255, 0.06);
    border-radius: var(--radius-md, 10px);
    overflow: hidden;
    display: flex;
    flex-direction: column;
    cursor: pointer;
    transition: background-color var(--transition-fast), border-color var(--transition-fast);
  }

  .skin-card:hover {
    background: var(--bg-highlight);
    border-color: rgba(255, 255, 255, 0.14);
  }

  .skin-card.active {
    border-color: var(--accent-primary);
    background: rgba(var(--accent-primary-rgb, 29, 185, 84), 0.08);
    cursor: default;
  }

  .skin-palette-bar {
    display: flex;
    height: 4px;
    width: 100%;
    background: rgba(0, 0, 0, 0.2);
  }

  .palette-swatch {
    flex: 1;
    height: 100%;
  }

  .skin-card-body {
    padding: 12px 14px;
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  .skin-card-top {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
  }

  .skin-card-title-wrap {
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
  }

  .skin-card-title {
    font-size: 0.9375rem;
    font-weight: 600;
    color: var(--text-primary);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .active-badge {
    display: inline-flex;
    align-items: center;
    gap: 3px;
    font-size: 0.6875rem;
    font-weight: 600;
    color: var(--accent-primary);
    flex-shrink: 0;
  }

  .skin-card-sub {
    font-size: 0.75rem;
    color: var(--text-subdued);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .action-icons {
    display: flex;
    align-items: center;
    gap: 2px;
    flex-shrink: 0;
  }

  .btn-icon-subtle {
    width: 28px;
    height: 28px;
    display: flex;
    align-items: center;
    justify-content: center;
    border-radius: var(--radius-sm, 6px);
    background: transparent;
    border: none;
    color: var(--text-subdued);
    cursor: pointer;
    transition: background-color var(--transition-fast), color var(--transition-fast);
  }

  .btn-icon-subtle:hover {
    background: rgba(255, 255, 255, 0.08);
    color: var(--text-primary);
  }

  .btn-icon-subtle.danger:hover {
    color: var(--error-color, #ff4d4f);
    background: rgba(255, 77, 79, 0.12);
  }

  /* Empty state */
  .skins-empty-state {
    display: flex;
    flex-direction: column;
    align-items: center;
    text-align: center;
    padding: 32px 16px;
  }

  .empty-icon-wrap {
    width: 44px;
    height: 44px;
    border-radius: 50%;
    background: var(--bg-highlight);
    display: flex;
    align-items: center;
    justify-content: center;
    color: var(--accent-primary);
    margin-bottom: 12px;
  }

  .skins-empty-state h3 {
    font-size: 0.9375rem;
    font-weight: 600;
    color: var(--text-primary);
    margin-bottom: 6px;
  }

  .skins-empty-state p {
    font-size: 0.8125rem;
    color: var(--text-secondary);
    max-width: 420px;
    margin-bottom: 16px;
  }

  .empty-actions {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
    justify-content: center;
  }

  :global(.spinning) {
    animation: spin 1s linear infinite;
  }

  @keyframes spin {
    from { transform: rotate(0deg); }
    to { transform: rotate(360deg); }
  }

  /* Advanced controls */
  .quick-css-input {
    width: 100%;
    margin-top: 10px;
    background: var(--bg-base, #0d0d0d);
    border: 1px solid rgba(255, 255, 255, 0.08);
    border-radius: var(--radius-sm, 6px);
    padding: 10px 12px;
    color: var(--text-primary, #e0e0e0);
    font-family: ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace;
    font-size: 0.8125rem;
    line-height: 1.5;
    resize: vertical;
    outline: none;
    box-sizing: border-box;
  }

  .quick-css-input:focus {
    border-color: var(--accent-primary);
  }

  .pkg-fields {
    display: flex;
    flex-direction: column;
    gap: 8px;
    margin-top: 10px;
  }

  .pkg-row-2 {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 8px;
  }

  .pkg-input {
    padding: 8px 10px;
    background: var(--bg-base);
    border: 1px solid rgba(255, 255, 255, 0.08);
    border-radius: var(--radius-sm, 6px);
    color: var(--text-primary);
    font-size: var(--font-size-sm);
    width: 100%;
    box-sizing: border-box;
    transition: border-color var(--transition-fast);
  }

  .pkg-input:focus {
    outline: none;
    border-color: var(--accent-primary);
  }

  .pkg-input::placeholder {
    color: var(--text-subdued);
  }

  .pkg-actions {
    display: flex;
    gap: 8px;
    margin-top: 10px;
  }

  .btn-pkg {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    padding: 7px 14px;
    border-radius: var(--radius-full);
    font-size: 0.8125rem;
    font-weight: 600;
    cursor: pointer;
    border: none;
    transition: background var(--transition-fast), opacity var(--transition-fast);
  }

  .btn-pkg-export {
    background: var(--accent-primary);
    color: var(--text-on-accent, #fff);
  }

  .btn-pkg-export:hover {
    background: var(--accent-hover);
  }

  .pkg-msg {
    display: block;
    margin-top: 8px;
    font-size: var(--font-size-xs);
    border-radius: var(--radius-sm);
    padding: 5px 8px;
  }

  .pkg-msg-ok {
    background: rgba(29, 185, 84, 0.15);
    color: var(--accent-primary);
  }

  .pkg-msg-err {
    background: rgba(231, 76, 60, 0.12);
    color: var(--error-color, #e74c3c);
  }

  .security-warning-card {
    display: flex;
    align-items: flex-start;
    gap: 8px;
    padding: 10px 12px;
    background: rgba(234, 179, 8, 0.08);
    border: 1px solid rgba(234, 179, 8, 0.24);
    border-radius: var(--radius-sm, 6px);
  }

  :global(.warning-icon) {
    color: #eab308;
    flex-shrink: 0;
    margin-top: 2px;
  }

  .warning-text {
    font-size: 0.78125rem;
    color: var(--text-secondary);
    line-height: 1.4;
  }

  :global(html.layout-mobile) .header-actions {
    width: 100%;
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
  }

  :global(html.layout-mobile) .header-actions > button {
    justify-content: center;
    min-height: 44px;
    padding: 8px;
  }

  :global(html.layout-mobile) .pkg-row-2 {
    grid-template-columns: 1fr;
  }

  :global(html.layout-mobile) .btn-tool,
  :global(html.layout-mobile) .scheme-pill,
  :global(html.layout-mobile) .btn-reset-skin,
  :global(html.layout-mobile) .seg-tab,
  :global(html.layout-mobile) .btn-pkg {
    min-height: 40px;
  }

  :global(html.layout-mobile) .btn-icon-subtle {
    width: 40px;
    height: 40px;
  }
</style>
