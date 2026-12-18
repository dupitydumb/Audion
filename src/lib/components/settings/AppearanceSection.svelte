<script lang="ts">
  import { _ } from "svelte-i18n";
  import {
    theme,
    presetAccents,
    type ThemeMode,
    type CustomColors,
    type BackgroundType,
    type PageTransition,
    type VisualizationMode,
    type TransitionSpeed,
    type AnimationConfig,
  } from "$lib/stores/theme";
  import { darkDefaults, lightDefaults, isDarkMode } from "$lib/stores/theme";
  import { get } from "svelte/store";
  import { createEventDispatcher, onMount } from "svelte";
  import { layoutOverride, type LayoutOverride } from "$lib/stores/mobile";
  import { isMobile } from "$lib/stores/mobile";
  import { appSettings } from "$lib/stores/settings";
  import Icon from "$lib/components/Icon.svelte";
  import { isTauri, convertFileSrc } from "$lib/api/tauri";

  export let open: boolean = false;
  export let advancedOpen: boolean = false;
  const dispatch = createEventDispatcher();

  function handleModeChange(mode: ThemeMode) {
    theme.setMode(mode);
  }

  function handleLayoutOverrideChange(value: LayoutOverride) {
    layoutOverride.set(value);
  }

  function handleAccentChange(color: string) {
    theme.setAccentColor(color);
  }

  let customColorInput = "#1DB954";

  function handleCustomColorAdd() {
    if (customColorInput && /^#[0-9A-Fa-f]{6}$/.test(customColorInput)) {
      theme.addCustomColor(customColorInput);
      theme.setAccentColor(customColorInput);
    }
  }

  // ── Custom color token overrides ────────────────────────────────────────────

  type ColorSlot = { key: keyof CustomColors; label: string };
  type ColorCategory = { title: string; slots: ColorSlot[] };

  const colorCategories: ColorCategory[] = [
    {
      title: "Surfaces & Backgrounds",
      slots: [
        { key: "bgBase", label: "Base background" },
        { key: "bgElevated", label: "Elevated background" },
        { key: "bgSurface", label: "Cards & surfaces" },
        { key: "bgHighlight", label: "Hover highlight" },
      ],
    },
    {
      title: "Navigation & Player",
      slots: [
        { key: "sidebarBg", label: "Sidebar background" },
        { key: "playerBg", label: "Player bar background" },
      ],
    },
    {
      title: "Typography & Borders",
      slots: [
        { key: "textPrimary", label: "Primary text" },
        { key: "textSecondary", label: "Secondary text" },
        { key: "textSubdued", label: "Subdued text" },
        { key: "borderColor", label: "Hairline borders" },
      ],
    },
  ];

  const colorSlots: ColorSlot[] = colorCategories.flatMap(c => c.slots);

  // ── Color parsing helpers ────────────────────────────────────────────────────

  /** Extract 6-char hex (#RRGGBB) from a full value that may be 8-char (#RRGGBBAA) */
  function toHex6(val: string): string {
    if (/^#[0-9a-fA-F]{8}$/.test(val)) return val.slice(0, 7);
    if (/^#[0-9a-fA-F]{6}$/.test(val)) return val;
    return '#000000';
  }

  /** Extract 0–1 alpha from an #RRGGBBAA string; 1 if 6-char */
  function toAlpha(val: string): number {
    if (/^#[0-9a-fA-F]{8}$/.test(val)) {
      return parseInt(val.slice(7, 9), 16) / 255;
    }
    return 1;
  }

  /** Combine 6-char hex + 0-1 alpha → 6 or 8-char hex */
  function buildColor(hex6: string, alpha: number): string {
    if (alpha >= 1) return hex6;
    const aa = Math.round(alpha * 255).toString(16).padStart(2, '0');
    return hex6 + aa;
  }

  /** Validate that a string is a valid 6 or 8-char hex */
  function isValidHex(s: string): boolean {
    return /^#[0-9a-fA-F]{6}([0-9a-fA-F]{2})?$/.test(s);
  }

  // Per-slot local state: hex6 + alpha, kept in sync with the store
  let slotHex: Record<string, string> = {};
  let slotAlpha: Record<string, number> = {};
  let slotHexText: Record<string, string> = {};

  // Resolved default color per slot (what null actually renders as)
  $: resolvedDefaults = ($isDarkMode ? darkDefaults : lightDefaults);

  // Keep local state in sync when store changes externally (e.g. reset all, import theme).
  // Must reassign the objects (not just mutate) so Svelte propagates changes to the UI.
  $: {
    const h: Record<string, string> = {};
    const a: Record<string, number> = {};
    const t: Record<string, string> = {};
    colorSlots.forEach(({ key }) => {
      // When null, show the resolved default color so the swatch is meaningful
      const val = $theme.customColors[key] ?? resolvedDefaults[key];
      h[key] = toHex6(val);
      a[key] = toAlpha(val);
      t[key] = val;
    });
    slotHex = h;
    slotAlpha = a;
    slotHexText = t;
  }

  function onSlotColorPick(key: keyof CustomColors, hex6: string) {
    slotHex[key] = hex6;
    const built = buildColor(hex6, slotAlpha[key]);
    slotHexText[key] = built;
    handleColorTokenChange(key, built);
  }

  function onSlotAlpha(key: keyof CustomColors, alpha: number) {
    slotAlpha[key] = alpha;
    const built = buildColor(slotHex[key], alpha);
    slotHexText[key] = built;
    handleColorTokenChange(key, built);
  }

  function onSlotHexText(key: keyof CustomColors, text: string) {
    slotHexText[key] = text;
    if (!isValidHex(text)) return; // wait for valid input
    slotHex[key] = toHex6(text);
    slotAlpha[key] = toAlpha(text);
    handleColorTokenChange(key, text);
  }

  function handleColorTokenChange(key: keyof CustomColors, value: string) {
    theme.setCustomColor(key, value);
  }

  function resetColorToken(key: keyof CustomColors) {
    theme.setCustomColor(key, null);
  }

  function resetAllColors() {
    theme.resetColors();
  }

  $: customizedCount = colorSlots.filter(
    (s) => $theme.customColors[s.key] !== null && $theme.customColors[s.key] !== undefined
  ).length;

  // ── Background ──────────────────────────────────────────────────────────────

  let bgType: BackgroundType = $theme.background.type;
  let bgOpacity = $theme.background.opacity;
  let bgBlur = $theme.background.blur;
  let bgFixed = $theme.background.fixed;
  let bgColorValue = $theme.background.type === "color" ? $theme.background.value : "#000000";
  let bgGradientValue = $theme.background.type === "gradient" ? $theme.background.value : "linear-gradient(135deg, #1a1a2e, #16213e)";
  let bgFileName = "";

  $: {
    bgType    = $theme.background.type;
    bgOpacity = $theme.background.opacity;
    bgBlur    = $theme.background.blur;
    bgFixed   = $theme.background.fixed;
    // sync value fields on external change (e.g. theme import, reset)
    if ($theme.background.type === 'color')    bgColorValue    = $theme.background.value || '#000000';
    if ($theme.background.type === 'gradient') bgGradientValue = $theme.background.value || 'linear-gradient(135deg, #1a1a2e, #16213e)';
    if ($theme.background.type === 'none')     bgFileName      = '';
  }

  function setBgType(type: BackgroundType) {
    bgType = type;
    const val = type === "color" ? bgColorValue
              : type === "gradient" ? bgGradientValue
              : $theme.background.value;
    theme.setBackground({ type, value: val });
  }

  function setBgColor(value: string) {
    bgColorValue = value;
    theme.setBackground({ type: "color", value });
  }

  function setBgGradient(value: string) {
    bgGradientValue = value;
    // sanitize: only allow CSS gradient functions, no url() or other injection
    const trimmed = value.trim();
    if (trimmed && !/^(linear|radial|conic)-gradient\s*\(/i.test(trimmed)) return;
    theme.setBackground({ type: "gradient", value: trimmed });
  }

  function setBgOpacity(v: number) {
    bgOpacity = v;
    theme.setBackground({ opacity: v });
  }

  function setBgBlur(v: number) {
    bgBlur = v;
    theme.setBackground({ blur: v });
  }

  function toggleBgFixed() {
    bgFixed = !bgFixed;
    theme.setBackground({ fixed: bgFixed });
  }

  async function pickBgFile(mediaType: "image" | "video") {
    if (!isTauri()) return;
    try {
      const { open } = await import("@tauri-apps/plugin-dialog");
      const filters = mediaType === "image"
        ? [{ name: "Images", extensions: ["png","jpg","jpeg","webp","gif","avif"] }]
        : [{ name: "Videos", extensions: ["mp4","webm","mkv","mov"] }];
      const selected = await open({ filters, multiple: false });
      if (!selected) return;
      const filePath = typeof selected === "string" ? selected : selected[0];
      const assetUrl = convertFileSrc(filePath);
      bgFileName = filePath.split(/[\\/]/).pop() ?? filePath;
      theme.setBackground({ type: mediaType, value: assetUrl });
    } catch (e) {
      console.error("[Theme] File pick failed:", e);
    }
  }

  function resetBackground() {
    bgFileName = "";
    theme.resetBackground();
  }

  // gradient presets
  const gradientPresets = [
    "linear-gradient(135deg, #1a1a2e, #16213e)",
    "linear-gradient(135deg, #0f0c29, #302b63, #24243e)",
    "linear-gradient(135deg, #200122, #6f0000)",
    "linear-gradient(135deg, #0d0d0d, #1a1a1a)",
    "radial-gradient(ellipse at top, #1b2735 0%, #090a0f 100%)",
    "linear-gradient(to bottom, #1a0533, #0a0a1a)",
  ];

  // ── Animation ───────────────────────────────────────────────────────────────

  const pageTransitions: { value: PageTransition; label: string }[] = [
    { value: 'none',  label: 'None' },
    { value: 'fade',  label: 'Fade' },
    { value: 'slide', label: 'Slide' },
    { value: 'scale', label: 'Scale' },
  ];

  const vizModes: { value: VisualizationMode; label: string }[] = [
    { value: 'none',       label: 'None' },
    { value: 'bars',       label: 'Bars' },
    { value: 'wave',       label: 'Wave' },
    { value: 'blur-pulse', label: 'Pulse' },
  ];

  const speedOptions: { value: TransitionSpeed; label: string }[] = [
    { value: 'slow',   label: 'Slow' },
    { value: 'normal', label: 'Normal' },
    { value: 'fast',   label: 'Fast' },
  ];

  // Detect OS reduced-motion preference
  let osReducedMotion = false;
  onMount(() => {
    const mq = window.matchMedia('(prefers-reduced-motion: reduce)');
    osReducedMotion = mq.matches;
    mq.addEventListener('change', e => { osReducedMotion = e.matches; });
  });
</script>


<section class="settings-section" aria-labelledby="appearance-heading">
  <div class="section-body">
    <div class="settings-card">

        <!-- Layout mode (Developer Mode only) -->
        {#if $appSettings.developerMode}
          <div class="inner-section" id="setting-layout-mode">
            <span class="setting-title">{$_('settings.layoutMode')}</span>
            <span class="setting-description">{$_('settings.layoutModeDesc')}</span>
            <div class="segmented-pill" style="margin-top: 6px;">
              <button class="segment-btn" class:active={$layoutOverride === 'auto'} on:click={() => handleLayoutOverrideChange('auto')}><Icon name="sliders" size={14} />{$_('settings.layoutAuto')}</button>
              <button class="segment-btn" class:active={$layoutOverride === 'desktop'} on:click={() => handleLayoutOverrideChange('desktop')}><Icon name="monitor" size={14} />{$_('settings.layoutDesktop')}</button>
              <button class="segment-btn" class:active={$layoutOverride === 'mobile'} on:click={() => handleLayoutOverrideChange('mobile')}><Icon name="smartphone" size={14} />{$_('settings.layoutMobile')}</button>
              <button class="segment-btn" class:active={$layoutOverride === 'hybrid'} on:click={() => handleLayoutOverrideChange('hybrid')}>{$_('settings.layoutHybrid')}</button>
            </div>
          </div>

          <div class="divider"></div>
        {/if}

        <!-- Theme mode -->
        <div class="inner-section" id="setting-theme-mode">
          <span class="setting-title">{$_('settings.themeMode')}</span>
          <div class="segmented-pill" style="margin-top: 6px;">
            <button class="segment-btn" class:active={$theme.mode === 'dark'} on:click={() => handleModeChange('dark')}>{$_('settings.dark')}</button>
            <button class="segment-btn" class:active={$theme.mode === 'light'} on:click={() => handleModeChange('light')}>{$_('settings.light')}</button>
            <button class="segment-btn" class:active={$theme.mode === 'system'} on:click={() => handleModeChange('system')}>{$_('settings.system')}</button>
          </div>
        </div>

        <div class="divider"></div>

        <!-- Accent color -->
        <div class="inner-section" id="setting-accent-color">
          <span class="setting-title">{$_('settings.accentColor')}</span>
          <div class="color-grid-compact" style="margin-top: 6px;">
            {#each presetAccents as preset}
              <button
                class="color-swatch-sm"
                class:active={$theme.accentColor === preset.color}
                style="background-color: {preset.color}"
                on:click={() => handleAccentChange(preset.color)}
                title={preset.name}
              ></button>
            {/each}
            {#each $theme.customAccentColors as c}
              <button
                class="color-swatch-sm"
                class:active={$theme.accentColor === c}
                style="background-color: {c}"
                on:click={() => handleAccentChange(c)}
                title={c}
              ></button>
            {/each}
          </div>
          <div class="custom-color-row" style="margin-top: 8px;">
            <input type="color" bind:value={customColorInput} class="color-picker-input" title={$_('settings.pickCustomAccent')} />
            <input type="text" bind:value={customColorInput} class="color-hex-input" placeholder="#1DB954" maxlength="7" />
            <button class="btn-add-color" on:click={handleCustomColorAdd}>{$_('settings.add')}</button>
          </div>
        </div>

        <div class="divider"></div>

        <!-- ── Custom color tokens ── -->
        <div class="inner-section" id="setting-custom-colors">
          <div class="section-header-row custom-colors-header">
            <div class="custom-colors-title-wrap">
              <span class="setting-title">{$_('settings.customColors')}</span>
              {#if customizedCount > 0}
                <span class="custom-colors-count">{customizedCount}</span>
              {/if}
            </div>
            <button
              type="button"
              class="btn-reset-small"
              disabled={customizedCount === 0}
              on:click={resetAllColors}
              title={$_('settings.resetAllToDefaults')}
            >
              <Icon name="refresh-cw" size={12} />
              <span>{$_('settings.resetAll')}</span>
            </button>
          </div>
          <span class="setting-description">{$_('settings.customColorsDesc')}</span>

          <div class="color-token-categories">
            {#each colorCategories as category}
              <div class="color-category-group">
                <span class="color-category-title">{category.title}</span>
                <div class="color-token-grid">
                  {#each category.slots as slot}
                    {@const current = $theme.customColors[slot.key]}
                    {@const overridden = slot.key === 'playerBg' && $theme.matchPlayerToArt}
                    <div class="color-token-row" class:disabled={overridden} class:customized={current !== null}>
                      <div class="token-info">
                        <span class="token-label">{slot.label}</span>
                        {#if current !== null}
                          <span class="token-modified-dot" aria-hidden="true"></span>
                        {/if}
                      </div>
                      <div class="token-controls">
                        <!-- checkerboard-backed swatch + native color picker -->
                        <div
                          class="token-swatch-wrap"
                          style="--swatch-color: {slotHex[slot.key]}; --swatch-alpha: {slotAlpha[slot.key]}"
                          title={overridden ? $_('settings.matchPlayerToArt') : slot.label}
                        >
                          <input
                            type="color"
                            value={slotHex[slot.key]}
                            class="token-picker-native"
                            disabled={overridden}
                            on:input={e => onSlotColorPick(slot.key, (e.target as HTMLInputElement).value)}
                            aria-label={slot.label}
                          />
                        </div>
                        <!-- hex + alpha text input -->
                        <input
                          type="text"
                          value={slotHexText[slot.key]}
                          class="color-hex-input token-hex"
                          maxlength="9"
                          spellcheck="false"
                          placeholder={$_('settings.hexPlaceholder')}
                          disabled={overridden}
                          on:input={e => onSlotHexText(slot.key, (e.target as HTMLInputElement).value)}
                          aria-label={`${slot.label} hex`}
                        />
                        <!-- alpha slider -->
                        <div class="alpha-slider-wrap" title={$_('settings.opacity')}>
                          <div
                            class="alpha-track"
                            style="--color6: {slotHex[slot.key]}; --alpha-pct: {Math.round(slotAlpha[slot.key] * 100)}%"
                          >
                            <div class="alpha-thumb" aria-hidden="true"></div>
                            <input
                              type="range" min="0" max="1" step="0.01"
                              value={slotAlpha[slot.key]}
                              class="alpha-range"
                              disabled={overridden}
                              on:input={e => onSlotAlpha(slot.key, parseFloat((e.target as HTMLInputElement).value))}
                              aria-label={`${slot.label} opacity`}
                            />
                          </div>
                          <span class="slider-val">{Math.round(slotAlpha[slot.key] * 100)}%</span>
                        </div>
                        <div class="token-action-slot">
                          {#if current !== null}
                            <button
                              type="button"
                              class="btn-reset-token"
                              disabled={overridden}
                              on:click={() => resetColorToken(slot.key)}
                              title={$_('settings.resetToDefault')}
                              aria-label={$_('settings.resetToDefault')}
                            >
                              <Icon name="refresh-cw" size={12} />
                            </button>
                          {:else}
                            <span class="token-default-badge">{$_('settings.defaultBadge')}</span>
                          {/if}
                        </div>
                      </div>
                    </div>
                  {/each}
                </div>

                {#if category.title === "Navigation & Player"}
                  <div class="match-player-row">
                    <label class="checkbox-row">
                      <input
                        type="checkbox"
                        checked={$theme.matchPlayerToArt}
                        on:change={e => theme.setMatchPlayerToArt((e.target as HTMLInputElement).checked)}
                      />
                      <span class="token-label">{$_('settings.matchPlayerToArt')}</span>
                    </label>
                    <span class="setting-description match-player-desc">{$_('settings.matchPlayerToArtDesc')}</span>
                  </div>
                {/if}
              </div>
            {/each}
          </div>
        </div>

        <div class="divider"></div>

        <!-- ── Background ── -->
        <div class="inner-section" id="setting-background">
          <div class="section-header-row">
            <span class="setting-title">{$_('settings.background')}</span>
            {#if $theme.background.type !== 'none'}
              <button class="btn-reset-small" on:click={resetBackground}>{$_('settings.remove')}</button>
            {/if}
          </div>
          <span class="setting-description">{$_('settings.backgroundDesc')}</span>

          <!-- Type selector -->
          <div class="segmented-pill" style="margin-top: 8px;">
            <button class="segment-btn" class:active={bgType === 'none'}    on:click={() => setBgType('none')}>{$_('settings.bgNone')}</button>
            <button class="segment-btn" class:active={bgType === 'color'}   on:click={() => setBgType('color')}>{$_('settings.bgColor')}</button>
            <button class="segment-btn" class:active={bgType === 'gradient'} on:click={() => setBgType('gradient')}>{$_('settings.bgGradient')}</button>
            <button class="segment-btn" class:active={bgType === 'image'}   on:click={() => setBgType('image')}>{$_('settings.bgImage')}</button>
            {#if isTauri()}
              <button class="segment-btn" class:active={bgType === 'video'} on:click={() => setBgType('video')}>{$_('settings.bgVideo')}</button>
            {/if}
          </div>

          {#if bgType === 'color'}
            <div class="bg-control-row" style="margin-top: 10px;">
              <label class="token-label">{$_('settings.colorLabel')}</label>
              <input type="color" value={bgColorValue} class="color-picker-input" on:input={e => setBgColor((e.target as HTMLInputElement).value)} />
            </div>
          {/if}

          {#if bgType === 'gradient'}
            <div style="margin-top: 10px;">
              <label class="token-label">{$_('settings.gradientCss')}</label>
              <textarea
                class="gradient-input"
                rows="2"
                value={bgGradientValue}
                on:input={e => setBgGradient((e.target as HTMLTextAreaElement).value)}
                placeholder="linear-gradient(135deg, #1a1a2e, #16213e)"
                spellcheck="false"
              ></textarea>
              <div class="gradient-presets">
                {#each gradientPresets as g}
                  <button
                    class="gradient-preset-btn"
                    style="background: {g}"
                    on:click={() => { bgGradientValue = g; setBgGradient(g); }}
                    title={g}
                  ></button>
                {/each}
              </div>
            </div>
          {/if}

          {#if bgType === 'image'}
            <div style="margin-top: 10px;">
              {#if isTauri()}
                <button class="btn-pick-file" on:click={() => pickBgFile('image')}>
                  <Icon name="image" size={14} />
                  {bgFileName || "Choose image…"}
                </button>
              {:else}
                <span class="setting-description">{$_('settings.imageBgDesktopOnly')}</span>
              {/if}
            </div>
          {/if}

          {#if bgType === 'video'}
            <div style="margin-top: 10px;">
              <button class="btn-pick-file" on:click={() => pickBgFile('video')}>
                <Icon name="film" size={14} />
                {bgFileName || "Choose video…"}
              </button>
            </div>
          {/if}

          <!-- Shared controls for all active types -->
          {#if bgType !== 'none'}
            <div class="bg-sliders">
              <div class="slider-row">
                <span class="token-label">{$_('settings.opacity')}</span>
                <input type="range" min="0" max="1" step="0.01" value={bgOpacity}
                  on:input={e => setBgOpacity(parseFloat((e.target as HTMLInputElement).value))} />
                <span class="slider-val">{Math.round(bgOpacity * 100)}%</span>
              </div>
              <div class="slider-row">
                <span class="token-label">{$_('settings.blur')}</span>
                <input type="range" min="0" max="40" step="1" value={bgBlur}
                  on:input={e => setBgBlur(parseInt((e.target as HTMLInputElement).value))} />
                <span class="slider-val">{bgBlur}px</span>
              </div>
              {#if !$isMobile}
                <label class="checkbox-row">
                  <input type="checkbox" checked={bgFixed} on:change={toggleBgFixed} />
                  <span class="token-label">{$_('settings.fixedParallax')}</span>
                </label>
              {/if}
            </div>
          {/if}
        </div>

        <div class="divider"></div>

        <!-- ── Animations ── -->
        <div class="inner-section">
          <span class="setting-title">{$_('settings.animations')}</span>
          <span class="setting-description">{$_('settings.animationsDesc')}</span>

          <!-- Reduced motion override -->
          <label class="checkbox-row" style="margin-top: 10px;">
            <input type="checkbox"
              checked={$theme.animation.reducedMotion}
              on:change={e => theme.setAnimation({ reducedMotion: (e.target as HTMLInputElement).checked })}
            />
            <span class="token-label">{$_('settings.reduceMotion')}</span>
          </label>
          {#if osReducedMotion && !$theme.animation.reducedMotion}
            <span class="setting-description" style="margin-top: 4px; color: var(--text-subdued);">
              ℹ Your OS has reduced motion enabled — animations are already suppressed.
            </span>
          {/if}

          <!-- Page transition -->
          <div style="margin-top: 12px;">
            <span class="token-label">{$_('settings.pageTransition')}</span>
            <div class="segmented-pill" style="margin-top: 6px;">
              {#each pageTransitions as pt}
                <button class="segment-btn"
                  class:active={$theme.animation.pageTransition === pt.value}
                  on:click={() => theme.setAnimation({ pageTransition: pt.value })}
                >{pt.label}</button>
              {/each}
            </div>
          </div>

          <!-- Transition speed -->
          <div style="margin-top: 12px;">
            <span class="token-label">{$_('settings.transitionSpeed')}</span>
            <div class="segmented-pill" style="margin-top: 6px;">
              {#each speedOptions as sp}
                <button class="segment-btn"
                  class:active={$theme.animation.transitionSpeed === sp.value}
                  on:click={() => theme.setAnimation({ transitionSpeed: sp.value })}
                >{sp.label}</button>
              {/each}
            </div>
          </div>

          <!-- Visualizer -->
          <div style="margin-top: 12px;">
            <span class="token-label">{$_('settings.playerVisualizer')}</span>
            <div class="segmented-pill" style="margin-top: 6px;">
              {#each vizModes as vm}
                <button class="segment-btn"
                  class:active={$theme.animation.playerVisualization === vm.value}
                  on:click={() => theme.setAnimation({ playerVisualization: vm.value })}
                >{vm.label}</button>
              {/each}
            </div>
          </div>

          <!-- Toggles -->
          <div style="margin-top: 12px; display: flex; flex-direction: column; gap: 8px;">
            <label class="checkbox-row">
              <input type="checkbox"
                checked={$theme.animation.hoverScale}
                on:change={e => theme.setAnimation({ hoverScale: (e.target as HTMLInputElement).checked })}
              />
              <span class="token-label">{$_('settings.cardHoverScale')}</span>
            </label>
            <label class="checkbox-row">
              <input type="checkbox"
                checked={$theme.animation.accentPulse}
                on:change={e => theme.setAnimation({ accentPulse: (e.target as HTMLInputElement).checked })}
              />
              <span class="token-label">{$_('settings.accentPulse')}</span>
            </label>
            
          </div>
        </div>

        
        <!-- ── Skins & CSS Crosslink Card ── -->
        <div class="skins-crosslink-card">
          <div class="skins-crosslink-info">
            <span class="setting-title">Need full themes or custom CSS?</span>
            <span class="setting-description">Browse community skins, open the skins folder, or customize styles in the Skins tab.</span>
          </div>
          <button type="button" class="btn-goto-skins" on:click={() => dispatch('navigate', { tab: 'skins' })}>
            <span>Go to Skins</span>
            <Icon name="arrow-right" size={14} />
          </button>
        </div>

      </div>
    </div>
</section>

<style>
  /* ── Existing color-grid-compact & color-swatch-sm expected from settings/styles.css ── */

  .custom-color-row {
    display: flex;
    align-items: center;
    gap: 8px;
  }

  .color-picker-input {
    width: 36px;
    height: 36px;
    padding: 0;
    border: 1px solid var(--border-color);
    border-radius: var(--radius-sm);
    background: var(--bg-surface);
    cursor: pointer;
    flex-shrink: 0;
    overflow: hidden;
  }
  .color-picker-input::-webkit-color-swatch-wrapper {
    padding: 0;
  }
  .color-picker-input::-webkit-color-swatch {
    border: none;
    border-radius: calc(var(--radius-sm) - 1px);
  }

  .color-hex-input {
    width: 90px;
    padding: 6px 8px;
    border: 1px solid var(--border-color);
    border-radius: var(--radius-sm);
    background: var(--bg-surface);
    color: var(--text-primary);
    font-size: var(--font-size-sm);
    font-family: monospace;
    transition: border-color var(--transition-fast);
  }
  .color-hex-input:focus {
    outline: none;
    border-color: var(--accent-primary);
  }

  .btn-add-color {
    padding: 6px 12px;
    background: var(--accent-primary);
    color: var(--text-on-accent, #fff);
    border-radius: var(--radius-sm);
    font-size: var(--font-size-sm);
    font-weight: 600;
    cursor: pointer;
    transition: background var(--transition-fast);
  }
  .btn-add-color:hover { background: var(--accent-hover); }

  .section-header-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    margin: 0;
  }

  .custom-colors-title-wrap {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
  }

  .custom-colors-count {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    min-width: 20px;
    height: 20px;
    padding: 0 6px;
    border-radius: 999px;
    background: color-mix(in srgb, var(--accent-primary) 18%, transparent);
    color: var(--accent-primary);
    font-size: 11px;
    font-weight: 600;
    font-variant-numeric: tabular-nums;
  }

  .btn-reset-small {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    padding: 5px 10px;
    background: var(--bg-surface);
    color: var(--text-secondary);
    border: 1px solid var(--border-color);
    border-radius: var(--radius-sm, 6px);
    font-size: 12px;
    font-weight: 500;
    cursor: pointer;
    flex-shrink: 0;
    transition: color var(--transition-fast), border-color var(--transition-fast), background var(--transition-fast), opacity var(--transition-fast);
  }
  .btn-reset-small:hover:not(:disabled) {
    color: var(--text-primary);
    border-color: var(--text-secondary);
    background: var(--bg-highlight);
  }
  .btn-reset-small:disabled {
    opacity: 0.4;
    cursor: default;
  }

  /* ── Color token grid & categories ── */

  .color-token-categories {
    display: flex;
    flex-direction: column;
    gap: 14px;
    margin-top: 10px;
  }

  .color-category-group {
    background: var(--bg-surface);
    border: 1px solid var(--border-color);
    border-radius: var(--radius-md, 10px);
    padding: 14px 16px;
  }

  .color-category-title {
    font-size: 0.75rem;
    font-weight: 700;
    text-transform: uppercase;
    letter-spacing: 0.05em;
    color: var(--text-subdued);
    margin-bottom: 6px;
    display: block;
  }

  .color-token-grid {
    display: flex;
    flex-direction: column;
    gap: 0;
  }

  .color-token-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 14px;
    padding: 9px 0;
    border-bottom: 1px solid var(--border-subtle, var(--border-color));
    opacity: 1;
    transition: opacity 0.15s ease;
  }

  .color-token-row:last-child {
    border-bottom: none;
    padding-bottom: 2px;
  }

  .color-token-row.disabled {
    opacity: 0.45;
  }

  .token-info {
    display: flex;
    align-items: center;
    gap: 7px;
    flex: 1;
    min-width: 120px;
  }

  .token-label {
    font-size: var(--font-size-sm);
    color: var(--text-secondary);
    transition: color var(--transition-fast);
  }

  .color-token-row.customized .token-label {
    color: var(--text-primary);
    font-weight: 500;
  }

  .token-modified-dot {
    width: 6px;
    height: 6px;
    border-radius: 50%;
    background: var(--accent-primary);
    flex-shrink: 0;
  }

  .token-controls {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-shrink: 0;
  }

  .token-swatch-wrap {
    position: relative;
    width: 28px;
    height: 28px;
    border-radius: 6px;
    border: 1px solid var(--border-color);
    overflow: hidden;
    flex-shrink: 0;
    background-color: #fff;
    background-image:
      linear-gradient(45deg, #ccc 25%, transparent 25%),
      linear-gradient(-45deg, #ccc 25%, transparent 25%),
      linear-gradient(45deg, transparent 75%, #ccc 75%),
      linear-gradient(-45deg, transparent 75%, #ccc 75%);
    background-size: 8px 8px;
    background-position: 0 0, 0 4px, 4px -4px, -4px 0;
    transition: border-color var(--transition-fast), transform var(--transition-fast);
  }
  .token-swatch-wrap::before {
    content: '';
    position: absolute;
    inset: 0;
    background-color: var(--swatch-color, #000);
    opacity: var(--swatch-alpha, 1);
    pointer-events: none;
  }
  .token-swatch-wrap:hover {
    border-color: var(--text-secondary);
  }

  .token-picker-native {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    opacity: 0;
    cursor: pointer;
    border: none;
    padding: 0;
    margin: 0;
  }
  .token-picker-native:disabled {
    cursor: default;
  }

  /* narrower hex field inside token rows */
  .token-hex {
    width: 82px;
    height: 28px;
    font-size: 12px;
    padding: 0 6px;
    box-sizing: border-box;
    text-align: center;
    background: var(--bg-base);
  }

  /* alpha slider composite */
  .alpha-slider-wrap {
    display: flex;
    align-items: center;
    gap: 6px;
  }

  /* checkerboard + gradient track */
  .alpha-track {
    position: relative;
    width: 72px;
    height: 14px;
    border-radius: 999px;
    /* checkerboard underneath */
    background-image:
      linear-gradient(45deg, #888 25%, transparent 25%),
      linear-gradient(-45deg, #888 25%, transparent 25%),
      linear-gradient(45deg, transparent 75%, #888 75%),
      linear-gradient(-45deg, transparent 75%, #888 75%);
    background-size: 6px 6px;
    background-position: 0 0, 0 3px, 3px -3px, -3px 0;
    background-color: #fff;
    /* color-to-transparent gradient on top */
    border: 1px solid var(--border-color);
    overflow: visible;
  }

  .alpha-track::before {
    content: '';
    position: absolute;
    inset: 0;
    border-radius: 999px;
    background: linear-gradient(to right, transparent, var(--color6, #000));
    pointer-events: none;
  }

  .alpha-thumb {
    position: absolute;
    top: 50%;
    left: var(--alpha-pct, 100%);
    transform: translate(-50%, -50%);
    width: 12px;
    height: 12px;
    border-radius: 50%;
    background: #fff;
    border: 2px solid var(--accent-primary);
    box-shadow: 0 1px 3px rgba(0, 0, 0, 0.45);
    pointer-events: none;
    z-index: 1;
    transition: transform var(--transition-fast);
  }

  .alpha-track:hover .alpha-thumb {
    transform: translate(-50%, -50%) scale(1.12);
  }

  .alpha-range {
    position: absolute;
    inset: -6px -4px;
    width: calc(100% + 8px);
    height: calc(100% + 12px);
    opacity: 0;
    cursor: pointer;
    margin: 0;
    z-index: 2;
  }

  .slider-val {
    font-size: 11px;
    color: var(--text-subdued);
    font-family: monospace;
    font-variant-numeric: tabular-nums;
    min-width: 34px;
    text-align: right;
  }

  .token-action-slot {
    width: 52px;
    display: flex;
    align-items: center;
    justify-content: flex-end;
    flex-shrink: 0;
  }

  .btn-reset-token {
    width: 26px;
    height: 26px;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    color: var(--text-secondary);
    background: var(--bg-base);
    border: 1px solid var(--border-color);
    border-radius: 6px;
    cursor: pointer;
    transition: color var(--transition-fast), border-color var(--transition-fast), background var(--transition-fast);
  }
  .btn-reset-token:hover:not(:disabled) {
    color: var(--error-color, #ff4d4f);
    border-color: color-mix(in srgb, var(--error-color, #ff4d4f) 50%, transparent);
    background: color-mix(in srgb, var(--error-color, #ff4d4f) 10%, transparent);
  }

  .token-default-badge {
    font-size: 10px;
    color: var(--text-subdued);
    padding: 2px 7px;
    border-radius: 999px;
    background: var(--bg-base);
    border: 1px solid var(--border-color);
    opacity: 0.8;
    white-space: nowrap;
  }

  .match-player-row {
    margin-top: 10px;
    padding-top: 10px;
    border-top: 1px solid var(--border-color);
  }

  .match-player-desc {
    margin-left: 24px;
    margin-top: 2px;
  }

  :global(html.layout-mobile) .segmented-pill {
    flex-wrap: wrap;
  }
  :global(html.layout-mobile) .segment-btn {
    min-height: 44px;
    min-width: 72px;
  }
  :global(html.layout-mobile) .color-swatch-sm {
    width: 44px;
    height: 44px;
    min-width: 44px;
    min-height: 44px;
  }
  :global(html.layout-mobile) .btn-add-color,
  :global(html.layout-mobile) .btn-pick-file,
  :global(html.layout-mobile) .btn-goto-skins,
  :global(html.layout-mobile) .btn-reset-small {
    min-height: 40px;
    padding: 8px 14px;
  }
  :global(html.layout-mobile) .color-category-group {
    padding: 12px;
    border-radius: 12px;
  }
  :global(html.layout-mobile) .color-token-row {
    position: relative;
    flex-direction: column;
    align-items: stretch;
    gap: 10px;
    padding: 12px 0;
  }
  :global(html.layout-mobile) .token-info {
    min-height: 30px;
    padding-right: 68px;
  }
  :global(html.layout-mobile) .token-controls {
    width: 100%;
    gap: 10px;
  }
  :global(html.layout-mobile) .token-swatch-wrap {
    width: 38px;
    height: 38px;
    border-radius: 8px;
  }
  :global(html.layout-mobile) .token-hex {
    width: 90px;
    height: 38px;
    font-size: 13px;
    flex-shrink: 0;
  }
  :global(html.layout-mobile) .alpha-slider-wrap {
    flex: 1;
    min-width: 0;
    gap: 8px;
  }
  :global(html.layout-mobile) .alpha-track {
    flex: 1;
    width: auto;
    height: 18px;
  }
  :global(html.layout-mobile) .alpha-thumb {
    width: 16px;
    height: 16px;
  }
  :global(html.layout-mobile) .token-action-slot {
    position: absolute;
    top: 9px;
    right: 0;
    width: auto;
  }
  :global(html.layout-mobile) .btn-reset-token {
    min-width: 40px;
    min-height: 36px;
    border-radius: 8px;
  }
  :global(html.layout-mobile) .token-default-badge {
    font-size: 11px;
    padding: 4px 8px;
  }

  @media (max-width: 560px) {
    .color-token-row {
      position: relative;
      flex-direction: column;
      align-items: stretch;
      gap: 10px;
      padding: 12px 0;
    }
    .token-info {
      min-height: 28px;
      padding-right: 64px;
    }
    .token-controls {
      width: 100%;
      gap: 10px;
    }
    .token-swatch-wrap {
      width: 36px;
      height: 36px;
      border-radius: 8px;
    }
    .token-hex {
      width: 88px;
      height: 36px;
      font-size: 13px;
    }
    .alpha-slider-wrap {
      flex: 1;
      min-width: 0;
      gap: 8px;
    }
    .alpha-track {
      flex: 1;
      width: auto;
      height: 16px;
    }
    .token-action-slot {
      position: absolute;
      top: 9px;
      right: 0;
      width: auto;
    }
  }

  /* ── Background controls ── */

  .bg-control-row {
    display: flex;
    align-items: center;
    gap: 10px;
  }

  .gradient-input {
    width: 100%;
    margin-top: 6px;
    padding: 8px;
    background: var(--bg-surface);
    color: var(--text-primary);
    border: 1px solid var(--border-color);
    border-radius: var(--radius-sm);
    font-size: var(--font-size-sm);
    font-family: monospace;
    resize: vertical;
    user-select: text;
    -webkit-user-select: text;
  }

  .gradient-presets {
    display: flex;
    gap: 6px;
    margin-top: 8px;
    flex-wrap: wrap;
  }

  .gradient-preset-btn {
    width: 36px;
    height: 36px;
    border-radius: var(--radius-sm);
    border: 2px solid transparent;
    cursor: pointer;
    transition: border-color var(--transition-fast), transform var(--transition-fast);
  }
  .gradient-preset-btn:hover {
    border-color: var(--text-secondary);
    transform: scale(1.1);
  }

  .btn-pick-file {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    padding: 8px 14px;
    background: var(--bg-surface);
    border: 1px solid var(--border-color);
    border-radius: var(--radius-sm);
    color: var(--text-primary);
    font-size: var(--font-size-sm);
    cursor: pointer;
    max-width: 100%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    transition: background var(--transition-fast);
  }
  .btn-pick-file:hover { background: var(--bg-highlight); }

  .bg-sliders {
    display: flex;
    flex-direction: column;
    gap: 10px;
    margin-top: 12px;
  }

  .slider-row {
    display: flex;
    align-items: center;
    gap: 10px;
  }

  .slider-row input[type="range"] {
    flex: 1;
    accent-color: var(--accent-primary);
  }

  .slider-val {
    font-size: var(--font-size-xs);
    color: var(--text-secondary);
    min-width: 36px;
    text-align: right;
    font-variant-numeric: tabular-nums;
  }

  .checkbox-row {
    display: flex;
    align-items: center;
    gap: 8px;
    cursor: pointer;
  }

  .checkbox-row input[type="checkbox"] {
    accent-color: var(--accent-primary);
    width: 16px;
    height: 16px;
    cursor: pointer;
  }

  .setting-description {
    font-size: var(--font-size-xs);
    color: var(--text-subdued);
    margin-top: 2px;
    display: block;
  }

  /* ── Skins crosslink card ── */
  .skins-crosslink-card {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 16px;
    padding: 16px;
    margin-top: var(--spacing-lg);
    background: var(--bg-surface);
    border: 1px solid var(--border-color);
    border-radius: var(--radius-md, 8px);
    flex-wrap: wrap;
  }

  .skins-crosslink-info {
    display: flex;
    flex-direction: column;
    gap: 2px;
    flex: 1;
    min-width: 200px;
  }

  .btn-goto-skins {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    padding: 7px 14px;
    background: var(--bg-base);
    color: var(--text-primary);
    border: 1px solid var(--border-color);
    border-radius: var(--radius-full);
    font-size: 0.8125rem;
    font-weight: 500;
    cursor: pointer;
    transition: background-color var(--transition-fast), border-color var(--transition-fast);
  }

  .btn-goto-skins:hover {
    background: var(--bg-highlight);
    border-color: var(--text-secondary);
  }
</style>
