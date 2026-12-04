<script lang="ts">
  import { _ } from "svelte-i18n";
  import { fade, fly, slide } from "svelte/transition";
  import {
    modalBackdropTransition,
    responsiveModalInTransition,
    responsiveModalOutTransition,
    isReducedMotion,
  } from "$lib/motion";
  import { isMobile } from "$lib/stores/mobile";
  import { sheetDragDismiss } from "$lib/actions/sheetDrag";
  import {
    wsStore,
    type RemoteDevice,
    activeRemoteDevice,
  } from "$lib/stores/websocket";
  import {
    currentTrack,
    isPlaying,
    transferPlayback,
    sendRemoteCommand,
    activeBackend,
  } from "$lib/stores/player";
  import { isLoggedIn } from "$lib/stores/sync";
  import { appSettings } from "$lib/stores/settings";
  import {
    tracks as libraryTracks,
    getTrackByIdSync,
  } from "$lib/stores/library";
  import { getTrackCoverSrc } from "$lib/api/tauri";
  import { get } from "svelte/store";
  import { createEventDispatcher } from "svelte";
  import Icon from "$lib/components/Icon.svelte";

  const dispatch = createEventDispatcher();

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
      activeBackend.set("none");
      activeRemoteDevice.set(null);
    } else {
      activeBackend.set("remote");
      activeRemoteDevice.set(device.deviceId);

      if (device.playerState && device.playerState.track) {
        const remoteTrack = device.playerState.track;
        const remotePlaying = device.playerState.isPlaying;
        const remoteTrackId = Number(remoteTrack.id);

        let localTrack: any = getTrackByIdSync(remoteTrackId);
        if (!localTrack) {
          const $library = get(libraryTracks);
          localTrack = $library.find(
            (t) =>
              t.title === remoteTrack.title && t.artist === remoteTrack.artist,
          );
        }

        currentTrack.set({
          ...remoteTrack,
          ...(localTrack || {}),
          id: remoteTrackId,
          track_cover: localTrack
            ? getTrackCoverSrc(localTrack)
            : remoteTrack.coverUrl,
        } as any);

        isPlaying.set(remotePlaying);
      }
    }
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
    class="connect-panel glass"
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
    <header>
      <div class="title-wrap">
        <h2>{$_('connect.title')}</h2>
        <div class="sync-pill" class:online={$wsStore.connected}>
          <div class="dot"></div>
          <span>{$wsStore.connected ? $_('connect.cloudActive') : $_('connect.offline')}</span>
        </div>
      </div>
      <button class="close-btn" on:click={close} aria-label="Close">
        <Icon name="x" size={20} />
      </button>
    </header>

    <div class="session-section">
      <div class="status-card" class:remote={$activeBackend === "remote"}>
        <div class="device-icon-glow">
          <Icon name="monitor" size={24} />
        </div>
        <div class="status-info">
          {#if $activeBackend === "remote"}
            <span class="label">{$_('connect.controllingRemote')}</span>
            <span class="value">{$_('connect.activeSession')}</span>
          {:else}
            <span class="label">{$_('connect.localPlayback')}</span>
            <span class="value">{$_('connect.thisDevice')}</span>
          {/if}
        </div>
        {#if $isPlaying || $activeBackend === "remote"}
          <div class="playing-indicator">
            <span></span><span></span><span></span>
          </div>
        {/if}
      </div>
    </div>

    <div class="device-section">
      <div class="section-header">
        <span>{$_('connect.availableToConnect')}</span>
        <div class="line"></div>
      </div>

      <div class="device-grid">
        {#if devices.length === 0}
          <div class="empty-state" in:fade>
            <div class="empty-icon">
              <Icon name="info" size={32} />
            </div>
            <p>{$_('connect.noDevicesFound')}</p>
            <span>{$_('connect.noDevicesHint')}</span>
          </div>
        {:else if !$appSettings.remoteControlEnabled}
          <div class="empty-state" in:fade>
            <div class="empty-icon">
              <Icon name="alert-triangle" size={32} />
            </div>
            <p>{$_('connect.remoteControlDisabled')}</p>
            <span
              >{$_('connect.remoteControlDisabledHint')}</span
            >
          </div>
        {:else}
          {#each devices as device (device.deviceId)}
            <div
              class="device-card"
              class:active={$activeRemoteDevice === device.deviceId}
              in:fly={{ y: 20, duration: isReducedMotion() ? 0 : 300 }}
            >
              <div class="card-main">
                <div class="platform-icon">
                  <Icon name="monitor" size={20} />
                </div>
                <div class="card-details">
                  <span class="device-name">{device.deviceName}</span>
                  {#if device.playerState?.track}
                    <div class="track-info">
                      <span
                        class="dot"
                        class:playing={device.playerState.isPlaying}
                      ></span>
                      <span class="track-text"
                        >{device.playerState.track.title}</span
                      >
                    </div>
                  {:else}
                    <span class="idle-text">{$_('connect.readyToStream')}</span>
                  {/if}
                </div>

                {#if device.playerState?.track}
                  <div class="mini-controls">
                    <button
                      class="icon-btn"
                      on:click|stopPropagation={() =>
                        handleRemoteCommand(device.deviceId, "previous")}
                      aria-label="Previous"
                    >
                      <Icon name="skip-back" size={14} />
                    </button>
                    <button
                      class="icon-btn highlight"
                      on:click|stopPropagation={() =>
                        handleRemoteCommand(
                          device.deviceId,
                          device.playerState?.isPlaying ? "pause" : "play",
                        )}
                      aria-label={device.playerState?.isPlaying ? "Pause" : "Play"}
                    >
                      {#if device.playerState?.isPlaying}
                        <Icon name="pause" size={16} />
                      {:else}
                        <Icon name="play" size={16} />
                      {/if}
                    </button>
                    <button
                      class="icon-btn"
                      on:click|stopPropagation={() =>
                        handleRemoteCommand(device.deviceId, "next")}
                      aria-label="Next"
                    >
                      <Icon name="skip-forward" size={14} />
                    </button>
                  </div>
                {/if}
              </div>

              {#if device.playerState?.track}
                <div class="card-actions">
                  <button
                    class="btn secondary"
                    class:active={$activeRemoteDevice === device.deviceId}
                    on:click={() => toggleControl(device)}
                  >
                    {$activeRemoteDevice === device.deviceId
                      ? $_('connect.stopControl')
                      : $_('connect.remoteControl')}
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

    <footer class="glass-footer">
      <div class="footer-content">
        {#if !$isLoggedIn}
          <div class="warning-box">
            <Icon name="alert-circle" size={14} />
            <span>{$_('connect.guestModeWarning')}</span>
          </div>
        {/if}
        <div class="server-status">
          <span class="status-msg">{$wsStore.statusText}</span>
          {#if !$wsStore.connected}
            <button class="text-btn" on:click={() => wsStore.connect()}
              >{$_('connect.retryConnection')}</button
            >
          {/if}
        </div>
      </div>
    </footer>
  </div>
</div>

<style>
  .connect-overlay {
    position: fixed;
    inset: 0;
    padding: calc(16px + var(--safe-area-top, 0px)) 16px calc(16px + var(--safe-area-bottom, 0px));
    background: rgba(0, 0, 0, 0.4);
    backdrop-filter: blur(12px);
    display: flex;
    align-items: center;
    justify-content: center;
    z-index: var(--z-panel, 2100);
  }

  .glass {
    background: var(--bg-elevated);
    backdrop-filter: blur(20px);
    border: 1px solid var(--border-color);
    box-shadow: var(--shadow-lg);
  }

  :global(html.platform-android) .connect-overlay,
  :global(html.platform-android) .glass {
    backdrop-filter: none;
  }

  .connect-panel {
    width: 480px;
    max-width: 100%;
    border-radius: var(--radius-lg);
    padding: var(--spacing-lg);
    display: flex;
    flex-direction: column;
    gap: var(--spacing-lg);
    max-height: 85dvh;
    overflow: hidden;
  }

  header {
    display: flex;
    justify-content: space-between;
    align-items: flex-start;
  }

  .title-wrap h2 {
    font-size: 1.5rem;
    font-weight: 850;
    margin: 0 0 8px 0;
    letter-spacing: -0.02em;
    color: var(--text-primary);
  }

  .sync-pill {
    display: inline-flex;
    align-items: center;
    gap: var(--spacing-xs);
    padding: var(--spacing-xs) 10px;
    background: var(--bg-surface);
    border-radius: var(--radius-full);
    font-size: 0.7rem;
    font-weight: var(--font-weight-bold);
    text-transform: uppercase;
    letter-spacing: 0.03em;
    color: var(--text-secondary);
  }

  .sync-pill.online {
    color: var(--accent-primary);
    background: color-mix(in srgb, var(--accent-primary), transparent 90%);
  }

  .sync-pill .dot {
    width: 6px;
    height: 6px;
    background: currentColor;
    border-radius: 50%;
  }

  .close-btn {
    background: var(--bg-surface);
    border: none;
    color: var(--text-secondary);
    width: 36px;
    height: 36px;
    border-radius: 50%;
    display: flex;
    align-items: center;
    justify-content: center;
    cursor: pointer;
    transition: 0.2s;
  }

  .close-btn:hover {
    background: var(--surface-subtle-hover, var(--bg-highlight));
    color: var(--text-primary);
    transform: rotate(90deg);
  }

  .status-card {
    background: var(--bg-surface);
    border: 1px solid var(--border-color);
    border-radius: var(--radius-lg);
    padding: var(--spacing-md);
    display: flex;
    align-items: center;
    gap: var(--spacing-md);
    position: relative;
    overflow: hidden;
  }

  .status-card.remote {
    background: color-mix(in srgb, var(--accent-primary), transparent 92%);
    border-color: color-mix(in srgb, var(--accent-primary), transparent 80%);
  }

  .device-icon-glow {
    width: 48px;
    height: 48px;
    background: var(--bg-surface);
    color: var(--text-primary);
    border-radius: var(--radius-md);
    display: flex;
    align-items: center;
    justify-content: center;
  }

  .remote .device-icon-glow {
    background: var(--accent-primary);
    color: var(--text-on-accent, #000000);
    box-shadow: 0 0 20px color-mix(in srgb, var(--accent-primary), transparent 70%);
  }

  .status-info {
    display: flex;
    flex-direction: column;
  }

  .status-info .label {
    font-size: var(--font-size-xs);
    color: var(--text-subdued);
    font-weight: var(--font-weight-semibold);
  }

  .remote .status-info .label {
    color: var(--accent-primary);
  }

  .status-info .value {
    font-size: 1.1rem;
    font-weight: var(--font-weight-bold);
    color: var(--text-primary);
  }

  .playing-indicator {
    margin-left: auto;
    display: flex;
    align-items: flex-end;
    gap: 2px;
    height: 18px;
  }

  .playing-indicator span {
    width: 3px;
    background: var(--accent-primary);
    animation: bar-up 0.6s infinite alternate;
  }

  @keyframes bar-up {
    from {
      height: 4px;
    }
    to {
      height: 18px;
    }
  }
  .playing-indicator span:nth-child(2) {
    animation-delay: 0.2s;
  }
  .playing-indicator span:nth-child(3) {
    animation-delay: 0.4s;
  }

  .section-header {
    display: flex;
    align-items: center;
    gap: var(--spacing-sm);
    margin-bottom: 16px;
  }

  .section-header span {
    font-size: var(--font-size-xs);
    font-weight: 800;
    text-transform: uppercase;
    color: var(--text-subdued);
    letter-spacing: 0.08em;
  }

  .section-header .line {
    flex: 1;
    height: 1px;
    background: linear-gradient(to right, var(--border-color), transparent);
  }

  .device-section {
    display: flex;
    flex-direction: column;
    flex: 1;
    min-height: 0;
  }

  .device-grid {
    display: flex;
    flex-direction: column;
    gap: var(--spacing-sm);
    overflow-y: auto;
    overscroll-behavior: contain;
    min-height: 0;
    flex: 1;
    padding-right: 4px;
  }

  .device-grid::-webkit-scrollbar {
    width: 4px;
  }
  .device-grid::-webkit-scrollbar-thumb {
    background: var(--border-color);
    border-radius: var(--radius-sm);
  }

  .device-card {
    background: var(--bg-surface);
    border: 1px solid var(--border-color);
    border-radius: var(--radius-lg);
    padding: var(--spacing-md);
    transition: 0.3s;
  }

  .device-card:hover {
    background: var(--surface-subtle-hover, var(--bg-highlight));
    transform: translateY(-2px);
  }

  .device-card.active {
    background: color-mix(in srgb, var(--accent-primary), transparent 95%);
    border-color: color-mix(in srgb, var(--accent-primary), transparent 70%);
  }

  .card-main {
    display: flex;
    align-items: center;
    gap: var(--spacing-md);
    margin-bottom: 16px;
  }

  .platform-icon {
    width: 40px;
    height: 40px;
    border-radius: var(--radius-lg);
    background: var(--bg-surface);
    display: flex;
    align-items: center;
    justify-content: center;
    color: var(--text-secondary);
  }

  .active .platform-icon {
    color: var(--accent-primary);
    background: color-mix(in srgb, var(--accent-primary), transparent 90%);
  }

  .card-details {
    flex: 1;
    min-width: 0;
  }

  .device-name {
    display: block;
    font-weight: var(--font-weight-bold);
    font-size: var(--font-size-md);
    color: var(--text-primary);
    margin-bottom: 2px;
  }

  .track-info {
    display: flex;
    align-items: center;
    gap: 6px;
    font-size: 0.8rem;
    color: var(--text-secondary);
  }

  .track-info .dot {
    width: 6px;
    height: 6px;
    border-radius: 50%;
    background: var(--text-subdued);
  }

  .track-info .dot.playing {
    background: var(--accent-primary);
    box-shadow: 0 0 8px var(--accent-primary);
  }

  .track-text {
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .idle-text {
    font-size: var(--font-size-xs);
    color: var(--text-subdued);
  }

  .mini-controls {
    display: flex;
    align-items: center;
    gap: var(--spacing-xs);
  }

  .icon-btn {
    background: transparent;
    border: none;
    color: var(--text-secondary);
    width: 28px;
    height: 28px;
    border-radius: var(--radius-md);
    display: flex;
    align-items: center;
    justify-content: center;
    cursor: pointer;
    transition: 0.2s;
  }

  .icon-btn:hover {
    background: var(--surface-subtle-hover, var(--bg-highlight));
    color: var(--text-primary);
  }
  .icon-btn.highlight {
    border: 1px solid var(--border-color);
  }

  .card-actions {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: var(--spacing-xs);
  }

  .btn {
    padding: var(--spacing-sm);
    border-radius: var(--radius-lg);
    font-size: 0.85rem;
    font-weight: var(--font-weight-bold);
    cursor: pointer;
    transition: 0.2s;
    display: flex;
    align-items: center;
    justify-content: center;
    border: none;
  }

  .btn.primary {
    background: var(--accent-primary);
    color: var(--text-on-accent, #000000);
  }
  .btn.primary:hover {
    transform: scale(1.02);
    filter: brightness(1.1);
  }

  .btn.secondary {
    background: var(--bg-surface);
    color: var(--text-primary);
    border: 1px solid var(--border-color);
  }
  .btn.secondary:hover {
    background: var(--surface-subtle-hover, var(--bg-highlight));
  }
  .btn.secondary.active {
    background: var(--surface-subtle-hover, var(--bg-highlight));
    border-color: var(--text-primary);
  }

  footer {
    margin-top: auto;
    padding-top: 16px;
    border-top: 1px solid var(--border-color);
  }

  .warning-box {
    background: rgba(255, 215, 0, 0.05);
    border: 1px solid rgba(255, 215, 0, 0.15);
    color: #daa520;
    padding: var(--spacing-sm) var(--spacing-md);
    border-radius: var(--radius-lg);
    font-size: 0.7rem;
    font-weight: var(--font-weight-semibold);
    display: flex;
    align-items: center;
    gap: var(--spacing-sm);
    margin-bottom: 12px;
  }

  .server-status {
    display: flex;
    justify-content: space-between;
    align-items: center;
    font-size: 0.7rem;
    color: var(--text-subdued);
  }

  .text-btn {
    background: transparent;
    border: none;
    color: var(--accent-primary);
    font-weight: var(--font-weight-bold);
    cursor: pointer;
    font-size: 0.7rem;
  }

  .empty-state {
    padding: 40px 20px;
    text-align: center;
    color: var(--text-subdued);
  }

  .empty-icon {
    margin-bottom: 12px;
    opacity: 0.3;
  }

  .empty-state p {
    margin: 0 0 4px 0;
    color: var(--text-secondary);
    font-weight: var(--font-weight-bold);
  }

  @media (max-width: 480px) {
    .card-actions {
      grid-template-columns: 1fr;
    }
    .card-main {
      flex-wrap: wrap;
    }
    .mini-controls {
      order: 3;
      width: 100%;
      justify-content: space-around;
      padding-top: 8px;
      border-top: 1px solid var(--border-color);
    }
  }

  /* Mobile: uses shared .mobile-menu-backdrop / .mobile-menu-sheet from app.css */
  :global(html.layout-mobile) .connect-panel.mobile-menu-sheet {
    padding: 0 var(--spacing-md) calc(var(--spacing-md) + var(--safe-area-bottom, 0px));
    gap: var(--spacing-md);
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
</style>
