<script lang="ts">
  import { _ } from "svelte-i18n";
  import { fade, fly } from "svelte/transition";
  import {
    modalBackdropTransition,
    responsiveModalInTransition,
    responsiveModalOutTransition,
    isReducedMotion,
  } from "$lib/motion";
  import { isMobile } from "$lib/stores/mobile";
  import { failedImageUrls, markImageFailed, clearImageFailed } from "$lib/utils/imageRetry";
  import { sheetDragDismiss } from "$lib/actions/sheetDrag";
  import {
    wsStore,
    type RemoteDevice,
    type RemotePlayerState,
    activeRemoteDevice,
  } from "$lib/stores/websocket";
  import {
    currentTrack,
    currentTime,
    duration,
    isPlaying,
    transferPlayback,
    sendRemoteCommand,
    activeBackend,
    resolveRemoteTrackObject,
    syncRemoteTicker,
    exitRemoteSession,
    volume,
  } from "$lib/stores/player";
  import { isLoggedIn } from "$lib/stores/sync";
  import { appSettings } from "$lib/stores/settings";
  import { resolveTrackCover } from "$lib/stores/library";
  import { createEventDispatcher, onDestroy, onMount } from "svelte";
  import Icon from "$lib/components/Icon.svelte";
  import FeatureHint from "$lib/components/FeatureHint.svelte";
  import { dismissHint } from "$lib/stores/onboarding";
  import { openLanTransferModal } from "$lib/stores/transfer";

  const dispatch = createEventDispatcher();

  let now = Date.now();
  let tickTimer: ReturnType<typeof setInterval> | null = null;

  onMount(() => {
    tickTimer = setInterval(() => {
      now = Date.now();
    }, 1000);
  });

  onDestroy(() => {
    if (tickTimer) {
      clearInterval(tickTimer);
      tickTimer = null;
    }
  });

  // Deduplication and sorting (active device first)
  $: devices = $wsStore.devices
    .filter(
      (device, index, self) =>
        index === self.findIndex((t) => t.deviceId === device.deviceId),
    )
    .sort((a, b) => {
      if (a.deviceId === $activeRemoteDevice) return -1;
      if (b.deviceId === $activeRemoteDevice) return 1;
      return 0;
    });

  $: controlledDevice = devices.find((d) => d.deviceId === $activeRemoteDevice) ?? null;

  function close() {
    dispatch("close");
  }

  function handleTransfer(device: RemoteDevice) {
    if (device.playerState) {
      transferPlayback(device.playerState);
      close();
    }
  }

  function handleRemoteCommand(deviceId: string, command: string) {
    sendRemoteCommand(deviceId, command);
  }

  function toggleControl(device: RemoteDevice) {
    if (
      $activeBackend === "remote" &&
      $activeRemoteDevice === device.deviceId
    ) {
      exitRemoteSession();
    } else {
      activeBackend.set("remote");
      activeRemoteDevice.set(device.deviceId);

      if (device.playerState?.volume !== undefined) {
        volume.set(device.playerState.volume);
      }

      if (device.playerState && device.playerState.track) {
        const nextTrack = resolveRemoteTrackObject(device.playerState.track);
        currentTrack.set(nextTrack as any);
        isPlaying.set(device.playerState.isPlaying);
        currentTime.set(getLivePosition(device.playerState, Date.now()));
        duration.set(device.playerState.duration || 0);
        syncRemoteTicker();
      }
    }
  }

  function getDeviceCover(device: RemoteDevice): string | null {
    const t = device.playerState?.track;
    if (!t) return null;
    return resolveTrackCover(resolveRemoteTrackObject(t));
  }

  function getLivePosition(state: RemotePlayerState | undefined, clockMs: number): number {
    if (!state) return 0;
    const base = Number.isFinite(state.currentTime) ? state.currentTime : 0;
    if (!state.isPlaying || !state.updatedAt) {
      return state.duration > 0 ? Math.min(base, state.duration) : base;
    }
    const elapsed = Math.max(0, (clockMs - state.updatedAt) / 1000);
    const next = base + elapsed;
    return state.duration > 0 ? Math.min(next, state.duration) : next;
  }

  function formatMinutes(seconds: number): string {
    if (!Number.isFinite(seconds) || seconds < 0) return "0:00";
    const total = Math.floor(seconds);
    const mins = Math.floor(total / 60);
    const secs = total % 60;
    return `${mins}:${String(secs).padStart(2, "0")}`;
  }

  function getProgressPct(pos: number, dur: number): number {
    if (!Number.isFinite(dur) || dur <= 0) return 0;
    return Math.min(Math.max((pos / dur) * 100, 0), 100);
  }
</script>

<div
  class="connect-overlay"
  class:mobile-menu-backdrop={$isMobile}
  on:click|self={close}
  on:keydown|self={(e) => e.key === "Escape" && close()}
  transition:modalBackdropTransition
  role="presentation"
>
  <div
    class="connect-panel"
    class:mobile-menu-sheet={$isMobile}
    use:sheetDragDismiss={{ enabled: $isMobile, onClose: close }}
    in:responsiveModalInTransition
    out:responsiveModalOutTransition
  >
    {#if $isMobile}
      <div class="sheet-handle-zone" aria-hidden="true">
        <div class="sheet-handle"></div>
      </div>
    {/if}

    <header class="connect-header">
      <div class="title-wrap">
        <h2>{$_('connect.title')}</h2>
        <div class="cloud-status" class:online={$wsStore.connected}>
          <span class="status-dot" aria-hidden="true"></span>
          <span>{$wsStore.connected ? $_('connect.cloudActive') : $_('connect.offline')}</span>
        </div>
      </div>
      <button class="close-btn" on:click={close} aria-label="Close">
        <Icon name="x" size={18} />
      </button>
    </header>

    <div class="session-card" class:remote={$activeBackend === "remote"}>
      <div class="session-icon" aria-hidden="true">
        <Icon name={$activeBackend === "remote" ? "radio" : "monitor"} size={20} />
      </div>
      <div class="session-info">
        {#if $activeBackend === "remote"}
          <span class="session-label">{$_('connect.controllingRemote')}</span>
          <span class="session-value">{controlledDevice?.deviceName ?? $_('connect.activeSession')}</span>
        {:else}
          <span class="session-label">{$_('connect.localPlayback')}</span>
          <span class="session-value">{$_('connect.thisDevice')}</span>
        {/if}
      </div>
      {#if $isPlaying}
        <div class="playing-bars" aria-hidden="true">
          <span></span><span></span><span></span>
        </div>
      {/if}
    </div>

    {#if $appSettings.remoteControlEnabled}
      <div class="device-section">
        <div class="transfer-hint-wrap">
          <FeatureHint
            id="lan-transfer"
            icon="wifi"
            placement="inline"
            text={$_('onboarding.lanTransferHint', {
              default: 'Tip: Send tracks over local Wi-Fi or pair quickly with QR.',
            })}
          />
        </div>
        <button
          class="wifi-transfer-banner"
          type="button"
          on:click={() => {
            dismissHint("lan-transfer");
            close();
            openLanTransferModal("receive");
          }}
        >
          <Icon name="wifi" size={18} />
          <div class="wifi-banner-text">
            <strong>{$_('transfer.title')}</strong>
            <span>{$_('transfer.bannerDesc')}</span>
          </div>
          <Icon name="chevron-right" size={16} />
        </button>
      </div>
    {/if}

    <div class="device-section">
      <div class="section-header">
        <span>{$_('connect.availableToConnect')}</span>
        {#if devices.length > 0}
          <span class="device-count">{devices.length}</span>
        {/if}
      </div>

      <div class="device-list">
        {#if devices.length === 0}
          <div class="empty-state" in:fade>
            <div class="empty-icon">
              <Icon name="info" size={28} />
            </div>
            <p>{$_('connect.noDevicesFound')}</p>
            <span>{$_('connect.noDevicesHint')}</span>
          </div>
        {:else if !$appSettings.remoteControlEnabled}
          <div class="empty-state" in:fade>
            <div class="empty-icon">
              <Icon name="alert-triangle" size={28} />
            </div>
            <p>{$_('connect.remoteControlDisabled')}</p>
            <span>{$_('connect.remoteControlDisabledHint')}</span>
          </div>
        {:else}
          {#each devices as device (device.deviceId)}
            {@const state = device.playerState}
            {@const coverSrc = getDeviceCover(device)}
            {@const livePos = getLivePosition(state, now)}
            {@const totalDur = state?.duration ?? 0}
            {@const progressPct = getProgressPct(livePos, totalDur)}
            {@const isControlled = $activeBackend === "remote" && $activeRemoteDevice === device.deviceId}
            <div
              class="device-card"
              class:active={isControlled}
              in:fly={{ y: 12, duration: isReducedMotion() ? 0 : 220 }}
            >
              <div class="card-main">
                <div class="device-thumb" class:has-cover={Boolean(coverSrc && !$failedImageUrls.has(coverSrc))}>
                  {#if coverSrc && !$failedImageUrls.has(coverSrc)}
                    <img
                      src={coverSrc}
                      alt={state?.track?.title ?? device.deviceName}
                      on:load={() => clearImageFailed(coverSrc)}
                      on:error={() => markImageFailed(coverSrc)}
                    />
                  {:else}
                    <Icon name="disc" size={20} />
                  {/if}
                </div>

                <div class="card-details">
                  <div class="device-title-row">
                    <span class="device-name">{device.deviceName}</span>
                    {#if isControlled}
                      <span class="control-tag">{$_('connect.activeSession')}</span>
                    {/if}
                  </div>
                  {#if state?.track}
                    <div class="track-line">
                      <span class="track-title">{state.track.title}</span>
                      {#if state.track.artist}
                        <span class="track-sep">&middot;</span>
                        <span class="track-artist">{state.track.artist}</span>
                      {/if}
                    </div>
                  {:else}
                    <span class="idle-text">{$_('connect.readyToStream')}</span>
                  {/if}
                </div>

                {#if state?.track}
                  <div class="mini-controls">
                    <button
                      class="icon-btn"
                      on:click|stopPropagation={() => handleRemoteCommand(device.deviceId, "previous")}
                      aria-label="Previous"
                    >
                      <Icon name="skip-back" size={15} />
                    </button>
                    <button
                      class="icon-btn play-toggle"
                      class:playing={state.isPlaying}
                      on:click|stopPropagation={() =>
                        handleRemoteCommand(device.deviceId, state.isPlaying ? "pause" : "play")}
                      aria-label={state.isPlaying ? "Pause" : "Play"}
                    >
                      <Icon name={state.isPlaying ? "pause" : "play"} size={15} />
                    </button>
                    <button
                      class="icon-btn"
                      on:click|stopPropagation={() => handleRemoteCommand(device.deviceId, "next")}
                      aria-label="Next"
                    >
                      <Icon name="skip-forward" size={15} />
                    </button>
                  </div>
                {/if}
              </div>

              {#if state?.track}
                <div class="progress-row">
                  <div class="progress-track" aria-hidden="true">
                    <div class="progress-fill" style="width: {progressPct}%"></div>
                  </div>
                  <div class="time-readout">
                    <span>{formatMinutes(livePos)}</span>
                    <span>{formatMinutes(totalDur)}</span>
                  </div>
                </div>

                <div class="card-actions">
                  <button
                    class="btn secondary"
                    class:active={isControlled}
                    on:click={() => toggleControl(device)}
                  >
                    {isControlled ? $_('connect.stopControl') : $_('connect.remoteControl')}
                  </button>
                  <button
                    class="btn primary"
                    on:click={() => handleTransfer(device)}
                  >
                    {$_('connect.playHere')}
                  </button>
                </div>
              {/if}
            </div>
          {/each}
        {/if}
      </div>
    </div>

    <footer class="connect-footer">
      {#if !$isLoggedIn}
        <div class="warning-box">
          <Icon name="alert-circle" size={14} />
          <span>{$_('connect.guestModeWarning')}</span>
        </div>
      {/if}
      <div class="server-status">
        <span class="status-msg">{$wsStore.statusText}</span>
        {#if !$wsStore.connected}
          <button class="text-btn" on:click={() => wsStore.connect()}>
            {$_('connect.retryConnection')}
          </button>
        {/if}
      </div>
    </footer>
  </div>
</div>

<style>
  .connect-overlay {
    position: fixed;
    inset: 0;
    padding: calc(16px + var(--safe-area-top, 0px)) 16px calc(16px + var(--safe-area-bottom, 0px));
    background: var(--backdrop-modal, rgba(0, 0, 0, 0.6));
    display: flex;
    align-items: center;
    justify-content: center;
    z-index: var(--z-panel, 2100);
  }

  .connect-panel {
    width: 480px;
    max-width: 100%;
    background: var(--bg-elevated);
    border: 1px solid var(--border-color);
    border-radius: var(--radius-lg, 12px);
    padding: var(--spacing-lg, 24px);
    display: flex;
    flex-direction: column;
    gap: 16px;
    max-height: 85dvh;
    overflow: hidden;
    box-shadow: 0 16px 40px rgba(0, 0, 0, 0.45);
  }

  .wifi-transfer-banner {
    width: 100%;
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 10px 12px;
    border-radius: 10px;
    border: 1px solid rgba(255, 255, 255, 0.1);
    background: rgba(255, 255, 255, 0.04);
    color: inherit;
    text-align: left;
    cursor: pointer;
    margin-bottom: 12px;
  }

  .wifi-transfer-banner:hover {
    background: rgba(255, 255, 255, 0.08);
  }

  .wifi-banner-text {
    display: flex;
    flex-direction: column;
    flex: 1;
    min-width: 0;
    font-size: 0.85rem;
  }

  .wifi-banner-text span {
    font-size: 0.76rem;
    opacity: 0.7;
  }

  .connect-header {
    display: flex;
    justify-content: space-between;
    align-items: flex-start;
    gap: 12px;
  }

  .title-wrap {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }

  .title-wrap h2 {
    font-size: 1.25rem;
    font-weight: 700;
    margin: 0;
    letter-spacing: -0.015em;
    color: var(--text-primary);
  }

  .cloud-status {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    font-size: 0.75rem;
    font-weight: 500;
    color: var(--text-subdued);
  }

  .cloud-status.online {
    color: var(--text-secondary);
  }

  .status-dot {
    width: 7px;
    height: 7px;
    border-radius: 50%;
    background: var(--text-tertiary);
    flex-shrink: 0;
  }

  .cloud-status.online .status-dot {
    background: var(--accent-primary);
  }

  .close-btn {
    background: var(--surface-subtle);
    border: 1px solid var(--border-subtle);
    color: var(--text-secondary);
    width: 32px;
    height: 32px;
    border-radius: var(--radius-md, 8px);
    display: flex;
    align-items: center;
    justify-content: center;
    cursor: pointer;
    transition: background 0.15s ease, color 0.15s ease;
    flex-shrink: 0;
  }

  .close-btn:hover {
    background: var(--surface-subtle-hover);
    color: var(--text-primary);
  }

  .session-card {
    background: var(--bg-surface);
    border: 1px solid var(--border-color);
    border-radius: var(--radius-md, 8px);
    padding: 12px 14px;
    display: flex;
    align-items: center;
    gap: 12px;
  }

  .session-card.remote {
    border-color: color-mix(in srgb, var(--accent-primary) 45%, transparent);
    background: color-mix(in srgb, var(--accent-primary) 8%, var(--bg-surface));
  }

  .session-icon {
    width: 38px;
    height: 38px;
    border-radius: var(--radius-sm, 4px);
    background: var(--surface-subtle);
    color: var(--text-secondary);
    display: flex;
    align-items: center;
    justify-content: center;
    flex-shrink: 0;
  }

  .session-card.remote .session-icon {
    background: color-mix(in srgb, var(--accent-primary) 16%, transparent);
    color: var(--accent-primary);
  }

  .session-info {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
    flex: 1;
  }

  .session-label {
    font-size: 0.75rem;
    color: var(--text-subdued);
    font-weight: 500;
  }

  .session-card.remote .session-label {
    color: var(--accent-primary);
  }

  .session-value {
    font-size: 0.9375rem;
    font-weight: 600;
    color: var(--text-primary);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .playing-bars {
    display: flex;
    align-items: flex-end;
    gap: 2px;
    height: 16px;
    flex-shrink: 0;
  }

  .playing-bars span {
    width: 3px;
    background: var(--accent-primary);
    border-radius: 1px;
    animation: bar-up 0.6s infinite alternate;
  }

  @keyframes bar-up {
    from { height: 4px; }
    to { height: 16px; }
  }
  .playing-bars span:nth-child(2) { animation-delay: 0.2s; }
  .playing-bars span:nth-child(3) { animation-delay: 0.4s; }

  .device-section {
    display: flex;
    flex-direction: column;
    flex: 1;
    min-height: 0;
    gap: 10px;
  }

  .section-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding-bottom: 6px;
    border-bottom: 1px solid var(--border-subtle);
    font-size: 0.75rem;
    font-weight: 600;
    text-transform: uppercase;
    letter-spacing: 0.06em;
    color: var(--text-subdued);
  }

  .device-count {
    font-variant-numeric: tabular-nums;
    color: var(--text-secondary);
    display: inline-flex;
    align-items: center;
    justify-content: center;
    min-width: 20px;
    height: 20px;
    padding: 0 5px;
    border-radius: 9999px;
    background: var(--bg-highlight, rgba(255, 255, 255, 0.1));
    font-size: 0.72rem;
    font-weight: 600;
    line-height: 1;
    flex-shrink: 0;
    aspect-ratio: 1 / 1;
  }

  .device-list {
    display: flex;
    flex-direction: column;
    gap: 10px;
    overflow-y: auto;
    overscroll-behavior: contain;
    min-height: 0;
    flex: 1;
    padding-right: 2px;
  }

  .device-list::-webkit-scrollbar {
    width: 4px;
  }
  .device-list::-webkit-scrollbar-thumb {
    background: var(--border-color);
    border-radius: var(--radius-sm);
  }

  .device-card {
    background: var(--bg-surface);
    border: 1px solid var(--border-color);
    border-radius: var(--radius-md, 8px);
    padding: 12px;
    display: flex;
    flex-direction: column;
    gap: 10px;
    transition: border-color 0.15s ease, background 0.15s ease;
  }

  .device-card:hover {
    border-color: var(--text-tertiary);
  }

  .device-card.active {
    border-color: color-mix(in srgb, var(--accent-primary) 50%, transparent);
    background: color-mix(in srgb, var(--accent-primary) 6%, var(--bg-surface));
  }

  .card-main {
    display: flex;
    align-items: center;
    gap: 12px;
  }

  .device-thumb {
    width: 44px;
    height: 44px;
    border-radius: var(--radius-sm, 4px);
    background: var(--surface-subtle);
    border: 1px solid var(--border-subtle);
    display: flex;
    align-items: center;
    justify-content: center;
    color: var(--text-secondary);
    overflow: hidden;
    flex-shrink: 0;
  }

  .device-thumb img {
    width: 100%;
    height: 100%;
    object-fit: cover;
    display: block;
  }

  .card-details {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }

  .device-title-row {
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
  }

  .device-name {
    font-weight: 600;
    font-size: 0.9375rem;
    color: var(--text-primary);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .control-tag {
    font-size: 0.6875rem;
    font-weight: 700;
    letter-spacing: 0.04em;
    padding: 1px 6px;
    border-radius: var(--radius-sm, 4px);
    background: color-mix(in srgb, var(--accent-primary) 15%, transparent);
    color: var(--accent-primary);
    flex-shrink: 0;
  }

  .track-line {
    display: flex;
    align-items: center;
    gap: 5px;
    font-size: 0.8125rem;
    color: var(--text-secondary);
    min-width: 0;
  }

  .track-title {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--text-secondary);
  }

  .track-sep {
    color: var(--text-subdued);
    flex-shrink: 0;
  }

  .track-artist {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--text-subdued);
  }

  .idle-text {
    font-size: 0.75rem;
    color: var(--text-subdued);
  }

  .mini-controls {
    display: flex;
    align-items: center;
    gap: 4px;
    flex-shrink: 0;
  }

  .icon-btn {
    background: transparent;
    border: 1px solid transparent;
    color: var(--text-secondary);
    width: 30px;
    height: 30px;
    border-radius: var(--radius-sm, 4px);
    display: flex;
    align-items: center;
    justify-content: center;
    cursor: pointer;
    transition: background 0.15s ease, color 0.15s ease;
  }

  .icon-btn:hover {
    background: var(--surface-subtle-hover);
    color: var(--text-primary);
  }

  .icon-btn.play-toggle {
    background: var(--surface-subtle);
    border-color: var(--border-subtle);
    color: var(--text-primary);
  }

  .icon-btn.play-toggle.playing {
    background: var(--accent-primary);
    border-color: var(--accent-primary);
    color: var(--text-on-accent, #000);
  }

  .progress-row {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }

  .progress-track {
    width: 100%;
    height: 3px;
    border-radius: 2px;
    background: var(--bg-highlight);
    overflow: hidden;
  }

  .progress-fill {
    height: 100%;
    background: var(--accent-primary);
    transition: width 0.25s linear;
  }

  .time-readout {
    display: flex;
    justify-content: space-between;
    font-size: 0.6875rem;
    color: var(--text-subdued);
    font-variant-numeric: tabular-nums;
  }

  .card-actions {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 8px;
  }

  .btn {
    padding: 8px 12px;
    border-radius: var(--radius-md, 8px);
    font-size: 0.8125rem;
    font-weight: 600;
    cursor: pointer;
    transition: background 0.15s ease, border-color 0.15s ease, filter 0.15s ease;
    display: flex;
    align-items: center;
    justify-content: center;
    border: 1px solid transparent;
  }

  .btn.primary {
    background: var(--accent-primary);
    color: var(--text-on-accent, #000000);
  }

  .btn.primary:hover {
    filter: brightness(1.08);
  }

  .btn.secondary {
    background: var(--surface-subtle);
    color: var(--text-primary);
    border-color: var(--border-color);
  }

  .btn.secondary:hover {
    background: var(--surface-subtle-hover);
  }

  .btn.secondary.active {
    border-color: var(--accent-primary);
    color: var(--accent-primary);
  }

  .connect-footer {
    padding-top: 12px;
    border-top: 1px solid var(--border-subtle);
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .warning-box {
    background: color-mix(in srgb, var(--accent-warning, #ffae42) 10%, transparent);
    border: 1px solid color-mix(in srgb, var(--accent-warning, #ffae42) 28%, transparent);
    color: var(--accent-warning, #ffae42);
    padding: 8px 12px;
    border-radius: var(--radius-md, 8px);
    font-size: 0.75rem;
    font-weight: 500;
    display: flex;
    align-items: center;
    gap: 8px;
  }

  .server-status {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 8px;
    font-size: 0.75rem;
    color: var(--text-subdued);
  }

  .text-btn {
    background: transparent;
    border: none;
    color: var(--accent-primary);
    font-weight: 600;
    cursor: pointer;
    font-size: 0.75rem;
  }

  .empty-state {
    padding: 36px 16px;
    text-align: center;
    color: var(--text-subdued);
  }

  .empty-icon {
    margin-bottom: 10px;
    opacity: 0.4;
  }

  .empty-state p {
    margin: 0 0 4px 0;
    color: var(--text-secondary);
    font-weight: 600;
  }

  @media (max-width: 480px) {
    .card-main {
      flex-wrap: wrap;
    }
    .mini-controls {
      order: 3;
      width: 100%;
      justify-content: space-around;
      padding-top: 8px;
      border-top: 1px solid var(--border-subtle);
    }
    .card-actions {
      grid-template-columns: 1fr;
    }
  }

  /* Mobile: uses shared .mobile-menu-backdrop / .mobile-menu-sheet from app.css */
  :global(html.layout-mobile) .connect-panel.mobile-menu-sheet {
    padding: 0 var(--spacing-md, 16px) calc(var(--spacing-md, 16px) + var(--safe-area-bottom, 0px));
    gap: 12px;
  }

  :global(html.layout-mobile) .close-btn,
  :global(html.layout-mobile) .icon-btn {
    width: 44px;
    height: 44px;
    min-width: 44px;
    min-height: 44px;
  }

  :global(html.layout-mobile) .btn,
  :global(html.layout-mobile) .text-btn {
    min-height: 44px;
  }

  :global(html.layout-mobile) .text-btn {
    padding: 0 8px;
  }

  .transfer-hint-wrap {
    margin-bottom: 8px;
  }
</style>
