<script lang="ts">
    import { modalLifecycle } from "$lib/actions/modalLifecycle";
  import { onDestroy } from "svelte";
  import { _ } from "svelte-i18n";
  import { open as openDialog } from "@tauri-apps/plugin-dialog";
  import Icon from "$lib/components/Icon.svelte";
  import QrScannerModal from "$lib/components/QrScannerModal.svelte";
  import { isMobile } from "$lib/stores/mobile";
  import { appSettings } from "$lib/stores/settings";
  import { addToast } from "$lib/stores/toast";
  import { sheetDragDismiss } from "$lib/actions/sheetDrag";
  import {
    modalBackdropTransition,
    responsiveModalInTransition,
    responsiveModalOutTransition,
  } from "$lib/motion";
  import {
    activeTransferJobs,
    cancelTransferJob,
    closeLanTransferModal,
    discoveredPeers,
    fetchPeerManifest,
    formatBytes,
    getDefaultTransferDestDir,
    incomingOffers,
    lanTransferModal,
    pairWithPeer,
    parseLanQrPayload,
    pullTracksFromPeer,
    refreshLanStatus,
    respondToOffer,
    sendTracksOffer,
    serverStatus,
    startLanServer,
    startPeerDiscovery,
    stopLanServer,
    stopPeerDiscovery,
    type PeerManifest,
    type TransferPeer,
  } from "$lib/stores/transfer";

  let activeTab: "receive" | "browse" | "send" = "receive";
  let destDir = "";
  let skipDuplicates = true;
  let serverBusy = false;

  // Manual pairing form
  let manualInput = "";
  let manualHost = "";
  let manualPort = "";
  let manualPin = "";
  let pairingPeerId: string | null = null;
  let pairingBusy = false;
  let showQrScanner = false;

  // Remote manifest browser
  let activePeer: TransferPeer | null = null;
  let manifest: PeerManifest | null = null;
  let manifestLoading = false;
  let manifestView: "albums" | "tracks" | "playlists" = "albums";
  let searchQuery = "";
  let hideExisting = true;
  let selectedTrackIds = new Set<number>();
  let showManualForm = false;

  interface RemoteAlbumGroup {
    key: string;
    album: string;
    artist: string;
    trackIds: number[];
    newTrackIds: number[];
    totalBytes: number;
    newBytes: number;
    formatLabel: string;
  }

  function formatDuration(sec: number | null): string {
    if (!sec || sec <= 0) return "";
    const m = Math.floor(sec / 60);
    const s = Math.floor(sec % 60);
    return `${m}:${String(s).padStart(2, "0")}`;
  }

  function formatTrackBadge(format: string | null, bitrate: number | null): string {
    const parts: string[] = [];
    if (format) parts.push(format.toUpperCase());
    if (bitrate && bitrate > 0) parts.push(`${bitrate}k`);
    return parts.join(" · ");
  }

  let discoveryActive = false;

  async function syncDiscoveryState(shouldRun: boolean) {
    if (shouldRun && !discoveryActive) {
      discoveryActive = true;
      try {
        await startPeerDiscovery();
      } catch (err) {
        discoveryActive = false;
        console.warn("[LanTransferModal] startPeerDiscovery error:", err);
      }
    } else if (!shouldRun && discoveryActive) {
      discoveryActive = false;
      stopPeerDiscovery().catch(() => {});
    }
  }

  async function initWhenOpened() {
    try {
      await refreshLanStatus();
      if (!destDir) {
        destDir = await getDefaultTransferDestDir();
      }
    } catch (err) {
      console.warn("[LanTransferModal] init error:", err);
    }
  }

  let wasOpen = false;
  $: {
    const isOpen = $lanTransferModal.open;
    if (isOpen && !wasOpen) {
      if ($lanTransferModal.preselectedTrackIds.length > 0) {
        activeTab = "send";
      } else if ($lanTransferModal.mode) {
        activeTab = $lanTransferModal.mode;
      }
      initWhenOpened();
    }
    wasOpen = isOpen;
  }

  $: jobs = Object.values($activeTransferJobs);
  $: filteredTracks = (manifest?.tracks ?? []).filter((t) => {
    if (hideExisting && t.alreadyExists) return false;
    if (!searchQuery.trim()) return true;
    const q = searchQuery.trim().toLowerCase();
    return (
      t.title.toLowerCase().includes(q) ||
      t.artist.toLowerCase().includes(q) ||
      t.album.toLowerCase().includes(q)
    );
  });

  $: selectedBytes = (manifest?.tracks ?? [])
    .filter((t) => selectedTrackIds.has(t.id))
    .reduce((acc, t) => acc + t.sizeBytes, 0);

  $: allRemoteTracks = manifest?.tracks ?? [];
  $: newRemoteTracks = allRemoteTracks.filter((t) => !t.alreadyExists);
  $: existingRemoteCount = allRemoteTracks.length - newRemoteTracks.length;
  $: newRemoteBytes = newRemoteTracks.reduce((acc, t) => acc + t.sizeBytes, 0);

  $: filteredAlbums = (() => {
    const groups = new Map<string, RemoteAlbumGroup>();
    const q = searchQuery.trim().toLowerCase();
    for (const t of allRemoteTracks) {
      const artist = t.albumArtist || t.artist || "Unknown Artist";
      const album = t.album || "Unknown Album";
      const key = `${artist}::${album}`;
      if (q && !album.toLowerCase().includes(q) && !artist.toLowerCase().includes(q) && !t.title.toLowerCase().includes(q)) {
        continue;
      }
      let g = groups.get(key);
      if (!g) {
        g = {
          key,
          album,
          artist,
          trackIds: [],
          newTrackIds: [],
          totalBytes: 0,
          newBytes: 0,
          formatLabel: t.format ? t.format.toUpperCase() : "",
        };
        groups.set(key, g);
      }
      g.trackIds.push(t.id);
      g.totalBytes += t.sizeBytes;
      if (!t.alreadyExists) {
        g.newTrackIds.push(t.id);
        g.newBytes += t.sizeBytes;
      }
    }
    return Array.from(groups.values())
      .filter((g) => !hideExisting || g.newTrackIds.length > 0)
      .sort((a, b) => a.artist.localeCompare(b.artist) || a.album.localeCompare(b.album));
  })();

  $: if (!$appSettings.remoteControlEnabled && $serverStatus?.isRunning) {
    stopLanServer().catch(() => {});
  }

  $: syncDiscoveryState($lanTransferModal.open && $appSettings.remoteControlEnabled);

  onDestroy(() => {
    discoveryActive = false;
    stopPeerDiscovery().catch(() => {});
  });

  function handleKeydown(e: KeyboardEvent) {
    if (e.key === "Escape") {
      closeLanTransferModal();
    }
  }

  async function enableRemoteControl() {
    appSettings.setRemoteControlEnabled(true);
    await syncDiscoveryState($lanTransferModal.open);
  }

  async function toggleServer() {
    if (!$appSettings.remoteControlEnabled) {
      addToast($_("connect.remoteControlDisabledHint"), "warning");
      return;
    }
    serverBusy = true;
    try {
      if ($serverStatus?.isRunning) {
        await stopLanServer();
      } else {
        await startLanServer();
      }
    } catch (err) {
      addToast(String(err), "error");
    } finally {
      serverBusy = false;
    }
  }

  async function pickDestFolder() {
    try {
      const selected = await openDialog({
        directory: true,
        multiple: false,
        title: "Select Music Transfer Folder",
      });
      if (typeof selected === "string" && selected.trim()) {
        if (selected.startsWith("content://")) {
          addToast($_("transfer.toastContentUri"), "warning");
          return;
        }
        destDir = selected;
      }
    } catch {
      // Fallback: user can edit the path field directly
    }
  }

  async function copyShareLink() {
    if (!$serverStatus?.qrPayload) return;
    try {
      await navigator.clipboard.writeText($serverStatus.qrPayload);
      addToast($_("transfer.toastLinkCopied"), "success");
    } catch {
      addToast($_("transfer.toastLinkCopyFailed"), "error");
    }
  }

  function handlePastePairingLink() {
    const parsed = parseLanQrPayload(manualInput);
    if (parsed) {
      manualHost = parsed.host;
      manualPort = String(parsed.port);
      manualPin = parsed.pin;
    }
  }

  async function handleQrScanned(e: CustomEvent<string>) {
    showQrScanner = false;
    const raw = e.detail;
    const parsed = parseLanQrPayload(raw);
    if (!parsed) {
      addToast($_("transfer.toastInvalidQr"), "warning");
      return;
    }
    manualInput = raw;
    manualHost = parsed.host;
    manualPort = String(parsed.port);
    manualPin = parsed.pin;
    await handleManualPair();
  }

  async function handleManualPair() {
    const parsed = parseLanQrPayload(manualInput);
    const host = parsed?.host ?? manualHost.trim();
    const port = parsed?.port ?? Number(manualPort);
    const pin = parsed?.pin ?? manualPin.trim();

    if (!host || !Number.isFinite(port) || port <= 0 || !pin) {
      addToast($_("transfer.toastEnterPairing"), "warning");
      return;
    }

    pairingBusy = true;
    try {
      const peer = await pairWithPeer(host, port, pin);
      addToast($_("transfer.toastPaired", { values: { name: peer.deviceName } }), "success");
      manualInput = "";
      manualPin = "";
      if (activeTab === "browse") {
        await openPeerLibrary(peer);
      }
    } catch (err) {
      addToast(String(err), "error");
    } finally {
      pairingBusy = false;
    }
  }

  async function handleDiscoveredPair(peer: TransferPeer) {
    if (!manualPin.trim()) {
      pairingPeerId = peer.deviceId;
      manualHost = peer.host;
      manualPort = String(peer.port);
      return;
    }
    pairingBusy = true;
    try {
      const paired = await pairWithPeer(peer.host, peer.port, manualPin.trim());
      addToast($_("transfer.toastPaired", { values: { name: paired.deviceName } }), "success");
      pairingPeerId = null;
      manualPin = "";
      if (activeTab === "browse") {
        await openPeerLibrary(paired);
      }
    } catch (err) {
      addToast(String(err), "error");
    } finally {
      pairingBusy = false;
    }
  }

  async function openPeerLibrary(peer: TransferPeer) {
    activePeer = peer;
    manifestLoading = true;
    selectedTrackIds = new Set();
    try {
      manifest = await fetchPeerManifest(peer.deviceId);
    } catch (err) {
      addToast(String(err), "error");
    } finally {
      manifestLoading = false;
    }
  }

  function toggleTrack(id: number) {
    const next = new Set(selectedTrackIds);
    if (next.has(id)) next.delete(id);
    else next.add(id);
    selectedTrackIds = next;
  }

  function selectAllFiltered() {
    selectedTrackIds = new Set(filteredTracks.map((t) => t.id));
  }

  function clearSelection() {
    selectedTrackIds = new Set();
  }

  async function startPullSelected(playlistTrackIds?: number[], playlistName?: string) {
    if (!activePeer) return;
    const ids = playlistTrackIds ?? Array.from(selectedTrackIds);
    if (ids.length === 0) {
      addToast($_("transfer.toastSelectTrack"), "warning");
      return;
    }
    const targetDir = destDir.trim() || (await getDefaultTransferDestDir());
    try {
      await pullTracksFromPeer(
        activePeer.deviceId,
        ids,
        targetDir,
        skipDuplicates,
        playlistName ?? null,
      );
      addToast($_("transfer.toastDownloadStarted", { values: { count: ids.length } }), "info");
    } catch (err) {
      addToast(String(err), "error");
    }
  }

  async function handleSendToPeer(peer: TransferPeer) {
    const ids = $lanTransferModal.preselectedTrackIds;
    if (ids.length === 0) return;

    try {
      if (!$serverStatus?.isRunning) {
        await startLanServer();
      }
      await sendTracksOffer(
        peer.deviceId,
        ids,
        $lanTransferModal.preselectedPlaylistName,
      );
      addToast($_("transfer.toastOfferSent", { values: { name: peer.deviceName } }), "success");
    } catch (err) {
      addToast(String(err), "error");
    }
  }

  async function handleOfferAction(offerId: string, accept: boolean) {
    try {
      await respondToOffer(offerId, accept, destDir.trim() || null, skipDuplicates);
      if (accept) {
        addToast($_("transfer.toastOfferAccepted"), "info");
      }
    } catch (err) {
      addToast(String(err), "error");
    }
  }
</script>

<svelte:window on:keydown={handleKeydown} />

{#if $lanTransferModal.open}
  <div
    class="transfer-backdrop"
    class:mobile={$isMobile}
    role="presentation"
    transition:modalBackdropTransition
    on:click|self={closeLanTransferModal}
  >
    <div
      class="transfer-modal"
      class:mobile={$isMobile}
      role="dialog" use:modalLifecycle={{ trapFocus: true, restoreFocus: true }}
      aria-modal="true"
      aria-label={$_("transfer.title")}
      in:responsiveModalInTransition
      out:responsiveModalOutTransition
      use:sheetDragDismiss={{ enabled: $isMobile, onClose: closeLanTransferModal }}
    >
      {#if $isMobile}
        <div class="sheet-handle-zone" aria-hidden="true"><div class="sheet-handle"></div></div>
      {/if}

      <header class="modal-header">
        <div class="title-wrap">
          <Icon name="wifi" size={18} />
          <div>
            <h2>{$_("transfer.title")}</h2>
            <p class="subtitle">{$_("transfer.subtitle")}</p>
          </div>
        </div>
        <button class="icon-btn" on:click={closeLanTransferModal} aria-label={$_("transfer.close")}>
          <Icon name="x" size={18} />
        </button>
      </header>

      <nav class="tab-bar" role="tablist">
        <button
          role="tab"
          aria-selected={activeTab === "receive"}
          class:active={activeTab === "receive"}
          on:click={() => (activeTab = "receive")}
        >
          {$_("transfer.tabThisDevice")}
        </button>
        <button
          role="tab"
          aria-selected={activeTab === "browse"}
          class:active={activeTab === "browse"}
          on:click={() => (activeTab = "browse")}
        >
          {$_("transfer.tabBrowse")}
        </button>
        {#if $lanTransferModal.preselectedTrackIds.length > 0}
          <button
            role="tab"
            aria-selected={activeTab === "send"}
            class:active={activeTab === "send"}
            on:click={() => (activeTab = "send")}
          >
            {$_("transfer.tabSend", { values: { count: $lanTransferModal.preselectedTrackIds.length } })}
          </button>
        {/if}
      </nav>

      <div class="modal-body">
        {#if !$appSettings.remoteControlEnabled}
          <section class="panel-card" style="text-align: center; padding: 24px 18px;">
            <h3>{$_("connect.remoteControlDisabled")}</h3>
            <p class="muted" style="margin: 6px 0 14px;">{$_("connect.remoteControlDisabledHint")}</p>
            <button type="button" class="btn-primary" on:click={enableRemoteControl}>
              {$_("settings.remoteControl")}
            </button>
          </section>
        {:else}
        {#if $incomingOffers.length > 0}
          <section class="offer-stack">
            {#each $incomingOffers as offer (offer.offerId)}
              <div class="offer-card">
                <div class="offer-info">
                  <strong>{offer.fromDeviceName}</strong> {$_("transfer.offerWantsToSend")}
                  <span>
                    {offer.trackCount === 1
                      ? $_("transfer.offerTracks", { values: { count: offer.trackCount } })
                      : $_("transfer.offerTracksPlural", { values: { count: offer.trackCount } })}
                    ({formatBytes(offer.totalBytes)})
                  </span>
                  {#if offer.playlistName}
                    <span class="pill">{$_("transfer.offerPlaylist", { values: { name: offer.playlistName } })}</span>
                  {/if}
                </div>
                <div class="offer-actions">
                  <button class="btn-secondary" on:click={() => handleOfferAction(offer.offerId, false)}>
                    {$_("transfer.decline")}
                  </button>
                  <button class="btn-primary" on:click={() => handleOfferAction(offer.offerId, true)}>
                    {$_("transfer.acceptSave")}
                  </button>
                </div>
              </div>
            {/each}
          </section>
        {/if}

        {#if jobs.length > 0}
          <section class="jobs-section">
            {#each jobs as job (job.jobId)}
              {@const pct = job.totalBytes > 0 ? Math.min(100, Math.round((job.bytesTransferred / job.totalBytes) * 100)) : 0}
              <div class="job-card">
                <div class="job-top">
                  <span>
                    {job.status === "running" ? $_("transfer.downloadingFrom") : job.status.toUpperCase() + ":"}
                    <strong>{job.peerName}</strong>
                    ({job.completedTracks}/{job.totalTracks})
                  </span>
                  <span>{formatBytes(job.bytesTransferred)} / {formatBytes(job.totalBytes)} ({pct}%)</span>
                </div>
                <div class="progress-track" role="progressbar" aria-valuenow={pct} aria-valuemin={0} aria-valuemax={100}>
                  <div class="progress-fill" style="width: {pct}%"></div>
                </div>
                <div class="job-bottom">
                  <span class="truncate">{job.currentFile ?? (job.skippedTracks ? $_("transfer.duplicatesSkipped", { values: { count: job.skippedTracks } }) : $_("transfer.ready"))}</span>
                  {#if job.status === "running"}
                    <button class="link-btn danger" on:click={() => cancelTransferJob(job.jobId)}>
                      {$_("transfer.cancel")}
                    </button>
                  {/if}
                </div>
              </div>
            {/each}
          </section>
        {/if}

        {#if activeTab === "receive"}
          <section class="panel-card">
            <div class="row-between">
              <div>
                <h3>{$_("transfer.shareTitle")}</h3>
                <p class="muted">{$_("transfer.shareDesc")}</p>
              </div>
              <button
                class:btn-primary={!$serverStatus?.isRunning}
                class:btn-secondary={$serverStatus?.isRunning}
                disabled={serverBusy}
                on:click={toggleServer}
              >
                {$serverStatus?.isRunning ? $_("transfer.stopSharing") : $_("transfer.startSharing")}
              </button>
            </div>

            {#if $serverStatus?.isRunning}
              <div class="pairing-grid">
                {#if $serverStatus.qrSvg}
                  <div class="qr-box" aria-label={$_("transfer.qrAriaLabel")}>
                    {@html $serverStatus.qrSvg}
                  </div>
                {/if}
                <div class="pairing-details">
                  <div class="detail-item">
                    <span class="label">{$_("transfer.deviceName")}</span>
                    <span class="val">{$serverStatus.deviceName}</span>
                  </div>
                  <div class="detail-item">
                    <span class="label">{$_("transfer.address")}</span>
                    <span class="val mono">{$serverStatus.lanIp ?? "Local IP"}:{$serverStatus.port}</span>
                  </div>
                  <div class="detail-item">
                    <span class="label">{$_("transfer.pinLabel")}</span>
                    <span class="pin-badge">{$serverStatus.pin}</span>
                  </div>
                  {#if $serverStatus.qrPayload}
                    <button class="btn-secondary small" on:click={copyShareLink}>
                      {$_("transfer.copyPairingLink")}
                    </button>
                  {/if}
                </div>
              </div>
            {/if}
          </section>

          <section class="panel-card">
            <h3>{$_("transfer.destFolder")}</h3>
            <p class="muted">{$_("transfer.destFolderDesc")}</p>
            <div class="dest-row">
              <input class="input" type="text" bind:value={destDir} placeholder="Music/Audion Transfers" />
              <button class="btn-secondary" on:click={pickDestFolder}>{$_("transfer.browse")}</button>
            </div>
            <label class="checkbox-row">
              <input type="checkbox" bind:checked={skipDuplicates} />
              <span>{$_("transfer.skipDuplicates")}</span>
            </label>
          </section>

        {:else if activeTab === "browse"}
          {#if !manifest}
            <section class="panel-card">
              <h3>{$_("transfer.nearbyTitle")}</h3>
              {#if $discoveredPeers.length === 0}
                <p class="muted">{$_("transfer.searchingPeers")}</p>
              {:else}
                <div class="peer-list">
                  {#each $discoveredPeers as peer (peer.deviceId)}
                    <div class="peer-row">
                      <div>
                        <strong>{peer.deviceName}</strong>
                        <div class="muted small">{peer.platform} · {peer.host}:{peer.port}</div>
                      </div>
                      <div class="peer-actions">
                        {#if peer.isPaired}
                          <button class="btn-primary small" on:click={() => openPeerLibrary(peer)}>
                            {$_("transfer.browseLibrary")}
                          </button>
                        {:else}
                          <button class="btn-secondary small" on:click={() => handleDiscoveredPair(peer)}>
                            {$_("transfer.pairWithPin")}
                          </button>
                        {/if}
                      </div>
                    </div>
                  {/each}
                </div>
              {/if}

              {#if pairingPeerId}
                <div class="inline-pin-box">
                  <span>{$_("transfer.enterPinOn", { values: { host: manualHost, port: manualPort } })}</span>
                  <div class="dest-row">
                    <input class="input" type="text" bind:value={manualPin} placeholder={$_("transfer.pinPlaceholder")} maxlength="6" />
                    <button class="btn-primary" disabled={pairingBusy} on:click={handleManualPair}>{$_("transfer.connect")}</button>
                  </div>
                </div>
              {/if}
            </section>

            <section class="panel-card">
              <div class="row-between">
                <div>
                  <h3>{$_("transfer.manualTitle")}</h3>
                  <p class="muted">{$_("transfer.manualDesc")}</p>
                </div>
                <div class="manual-header-actions">
                  <button type="button" class="btn-secondary small qr-scan-btn" on:click={() => (showQrScanner = true)}>
                    <Icon name="qr-code" size={14} />
                    <span>{$_("transfer.scanQr")}</span>
                  </button>
                  <button type="button" class="btn-secondary small" on:click={() => (showManualForm = !showManualForm)}>
                    {showManualForm ? "Hide" : "IP / PIN"}
                  </button>
                </div>
              </div>
              {#if showManualForm}
                <div class="dest-row">
                  <input
                    class="input"
                    type="text"
                    bind:value={manualInput}
                    on:input={handlePastePairingLink}
                    placeholder={$_("transfer.pasteLinkPlaceholder")}
                  />
                </div>
                <div class="manual-grid">
                  <input class="input" type="text" bind:value={manualHost} placeholder={$_("transfer.ipPlaceholder")} />
                  <input class="input" type="number" bind:value={manualPort} placeholder={$_("transfer.portPlaceholder")} />
                  <input class="input" type="text" bind:value={manualPin} placeholder={$_("transfer.pinPlaceholder")} maxlength="6" />
                  <button class="btn-primary" disabled={pairingBusy} on:click={handleManualPair}>
                    {pairingBusy ? $_("transfer.pairing") : $_("transfer.pair")}
                  </button>
                </div>
              {/if}
            </section>
          {:else}
            <section class="browser-toolbar">
              <div class="toolbar-left">
                <button class="btn-secondary small" on:click={() => { manifest = null; activePeer = null; }}>
                  {$_("transfer.backToDevices")}
                </button>
                <strong class="truncate">{manifest.deviceName}</strong>
              </div>
              <div class="toolbar-right">
                <button
                  type="button"
                  class="icon-btn"
                  title="Refresh remote library"
                  aria-label="Refresh remote library"
                  disabled={manifestLoading}
                  on:click={() => activePeer && openPeerLibrary(activePeer)}
                >
                  <Icon name="refresh" size={15} />
                </button>
                <div class="subtabs">
                  <button class:active={manifestView === "albums"} on:click={() => (manifestView = "albums")}>
                    Albums ({filteredAlbums.length})
                  </button>
                  <button class:active={manifestView === "tracks"} on:click={() => (manifestView = "tracks")}>
                    {$_("transfer.tracksCount", { values: { count: manifest.tracks.length } })}
                  </button>
                  <button class:active={manifestView === "playlists"} on:click={() => (manifestView = "playlists")}>
                    {$_("transfer.playlistsCount", { values: { count: manifest.playlists.length } })}
                  </button>
                </div>
              </div>
            </section>

            <div class="summary-strip">
              <span class="muted small">
                <strong>{newRemoteTracks.length}</strong> new · {existingRemoteCount} {$_("transfer.onDevice").toLowerCase()}
                {#if newRemoteTracks.length > 0}
                  · {formatBytes(newRemoteBytes)}
                {/if}
              </span>
              {#if newRemoteTracks.length > 0}
                <button
                  type="button"
                  class="btn-primary small"
                  on:click={() => startPullSelected(newRemoteTracks.map((t) => t.id))}
                >
                  Download All New ({newRemoteTracks.length})
                </button>
              {/if}
            </div>

            {#if manifestLoading}
              <p class="muted">{$_("transfer.loadingRemote")}</p>
            {:else if manifestView === "albums"}
              <div class="filter-bar">
                <input class="input" type="search" bind:value={searchQuery} placeholder={$_("transfer.searchRemotePlaceholder")} />
                <label class="checkbox-row compact">
                  <input type="checkbox" bind:checked={hideExisting} />
                  <span>{$_("transfer.hideExisting")}</span>
                </label>
              </div>

              <div class="remote-list">
                {#each filteredAlbums.slice(0, 200) as alb, i (`${alb.key}-${i}`)}
                  <div class="peer-row album-row">
                    <div class="track-meta">
                      <span class="truncate"><strong>{alb.album}</strong></span>
                      <span class="muted small truncate">
                        {alb.artist} · {alb.trackIds.length} tracks
                        {#if alb.formatLabel} · <span class="fmt-tag">{alb.formatLabel}</span>{/if}
                      </span>
                    </div>
                    <div class="album-actions">
                      {#if alb.newTrackIds.length === 0}
                        <span class="pill">{$_("transfer.onDevice")}</span>
                      {:else}
                        <span class="muted small">{formatBytes(alb.newBytes)}</span>
                        <button
                          type="button"
                          class="btn-primary small"
                          on:click={() => startPullSelected(alb.newTrackIds)}
                        >
                          {alb.newTrackIds.length === alb.trackIds.length ? "Download" : `Get ${alb.newTrackIds.length} New`}
                        </button>
                      {/if}
                    </div>
                  </div>
                {/each}
              </div>
            {:else if manifestView === "tracks"}
              <div class="filter-bar">
                <input class="input" type="search" bind:value={searchQuery} placeholder={$_("transfer.searchRemotePlaceholder")} />
                <label class="checkbox-row compact">
                  <input type="checkbox" bind:checked={hideExisting} />
                  <span>{$_("transfer.hideExisting")}</span>
                </label>
              </div>

              <div class="selection-bar">
                <div class="sel-btns">
                  <button class="link-btn" on:click={selectAllFiltered}>{$_("transfer.selectAll", { values: { count: filteredTracks.length } })}</button>
                  <button class="link-btn" on:click={clearSelection}>{$_("transfer.clear")}</button>
                </div>
                <button
                  class="btn-primary small"
                  disabled={selectedTrackIds.size === 0}
                  on:click={() => startPullSelected()}
                >
                  {$_("transfer.downloadSelected", { values: { count: selectedTrackIds.size, size: formatBytes(selectedBytes) } })}
                </button>
              </div>

              <div class="remote-list">
                {#each filteredTracks.slice(0, 300) as track, i (`${track.id}-${i}`)}
                  {@const badge = formatTrackBadge(track.format, track.bitrate)}
                  {@const dur = formatDuration(track.duration)}
                  <label
                    class="track-row"
                    class:selected={selectedTrackIds.has(track.id)}
                    class:disabled={track.alreadyExists}
                  >
                    <input
                      type="checkbox"
                      checked={selectedTrackIds.has(track.id)}
                      on:change={() => toggleTrack(track.id)}
                    />
                    <div class="track-meta">
                      <span class="truncate">{track.title}</span>
                      <span class="muted small truncate">
                        {track.artist} · {track.album}
                        {#if badge} · <span class="fmt-tag">{badge}</span>{/if}
                      </span>
                    </div>
                    <div class="track-right">
                      {#if dur}
                        <span class="muted small mono">{dur}</span>
                      {/if}
                      {#if track.alreadyExists}
                        <span class="pill">{$_("transfer.onDevice")}</span>
                      {:else}
                        <span class="muted small">{formatBytes(track.sizeBytes)}</span>
                      {/if}
                    </div>
                  </label>
                {/each}
                {#if filteredTracks.length > 300}
                  <p class="muted small" style="padding: 6px 4px;">
                    {$_("transfer.showingCap", { values: { count: filteredTracks.length } })}
                  </p>
                {/if}
              </div>
            {:else}
              <div class="remote-list">
                {#each manifest.playlists as pl, i (`${pl.id}-${i}`)}
                  <div class="peer-row">
                    <div>
                      <strong>{pl.name}</strong>
                      <div class="muted small">{$_("transfer.tracksMeta", { values: { count: pl.trackIds.length } })}</div>
                    </div>
                    <button
                      class="btn-primary small"
                      on:click={() => startPullSelected(pl.trackIds, pl.name)}
                    >
                      {$_("transfer.syncPlaylist")}
                    </button>
                  </div>
                {/each}
              </div>
            {/if}
          {/if}

        {:else if activeTab === "send"}
          <section class="panel-card">
            <h3>
              {$lanTransferModal.preselectedTrackIds.length === 1
                ? $_("transfer.sendHeader", { values: { count: $lanTransferModal.preselectedTrackIds.length } })
                : $_("transfer.sendHeaderPlural", { values: { count: $lanTransferModal.preselectedTrackIds.length } })}
              {#if $lanTransferModal.preselectedPlaylistName}
                ({$lanTransferModal.preselectedPlaylistName})
              {/if}
            </h3>
            <p class="muted">{$_("transfer.sendDesc")}</p>

            {#if $discoveredPeers.length > 0}
              <div class="peer-list">
                {#each $discoveredPeers as peer (peer.deviceId)}
                  <div class="peer-row">
                    <div>
                      <strong>{peer.deviceName}</strong>
                      <div class="muted small">{peer.platform} · {peer.host}:{peer.port}</div>
                    </div>
                    {#if peer.isPaired}
                      <button class="btn-primary small" on:click={() => handleSendToPeer(peer)}>
                        {$_("transfer.sendNow")}
                      </button>
                    {:else}
                      <button class="btn-secondary small" on:click={() => handleDiscoveredPair(peer)}>
                        {$_("transfer.pairFirst")}
                      </button>
                    {/if}
                  </div>
                {/each}
              </div>
            {/if}

            <div class="row-between" style="margin-top: 12px;">
              <span class="muted small">{$_("transfer.manualTitle")}</span>
              <button type="button" class="btn-secondary small qr-scan-btn" on:click={() => (showQrScanner = true)}>
                <Icon name="qr-code" size={14} />
                <span>{$_("transfer.scanQr")}</span>
              </button>
            </div>
            <div class="manual-grid">
              <input class="input" type="text" bind:value={manualHost} placeholder={$_("transfer.ipPlaceholder")} />
              <input class="input" type="number" bind:value={manualPort} placeholder={$_("transfer.portPlaceholder")} />
              <input class="input" type="text" bind:value={manualPin} placeholder={$_("transfer.pinPlaceholder")} maxlength="6" />
              <button class="btn-primary" disabled={pairingBusy} on:click={handleManualPair}>
                {pairingBusy ? $_("transfer.pairing") : $_("transfer.pair")}
              </button>
            </div>
          </section>
        {/if}
        {/if}
      </div>
    </div>
  </div>
{/if}

{#if showQrScanner}
  <QrScannerModal
    on:scan={handleQrScanned}
    on:close={() => (showQrScanner = false)}
  />
{/if}

<style>
  .transfer-backdrop {
    position: fixed;
    inset: 0;
    background: var(--backdrop-modal);
    backdrop-filter: var(--modal-backdrop-blur, blur(6px));
    display: flex;
    align-items: center;
    justify-content: center;
    z-index: var(--z-modal, 4000);
    padding: 16px;
  }

  .transfer-backdrop.mobile {
    padding: 0;
    align-items: flex-end;
  }

  .transfer-modal {
    width: min(720px, 100%);
    max-height: 86vh;
    background: var(--bg-elevated, #18181b);
    color: var(--text-primary, #f4f4f5);
    border: 1px solid var(--border-color, rgba(255, 255, 255, 0.12));
    border-radius: var(--radius-lg, 12px);
    display: flex;
    flex-direction: column;
    overflow: hidden;
    box-shadow: 0 20px 50px rgba(0, 0, 0, 0.45);
  }

  .transfer-modal.mobile {
    width: 100%;
    max-height: 92dvh;
    border-radius: 24px 24px 0 0;
    padding-bottom: var(--safe-area-bottom, env(safe-area-inset-bottom, 12px));
  }

  .sheet-handle-zone {
    display: flex;
    justify-content: center;
    padding: 10px 0 2px;
  }

  .sheet-handle {
    width: 36px;
    height: 4px;
    border-radius: 999px;
    background: rgba(255, 255, 255, 0.25);
  }

  .modal-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 14px 18px;
    border-bottom: 1px solid var(--border-color, rgba(255, 255, 255, 0.08));
  }

  .title-wrap {
    display: flex;
    align-items: center;
    gap: 10px;
  }

  h2 {
    margin: 0;
    font-size: 1rem;
    font-weight: 650;
  }

  h3 {
    margin: 0 0 4px;
    font-size: 0.94rem;
    font-weight: 600;
  }

  .subtitle, .muted {
    margin: 0;
    font-size: 0.82rem;
    color: var(--text-secondary, #a1a1aa);
  }

  .small {
    font-size: 0.78rem;
  }

  .icon-btn {
    background: transparent;
    border: none;
    color: var(--text-secondary, #a1a1aa);
    cursor: pointer;
    padding: 6px;
    border-radius: 8px;
  }

  .icon-btn:hover {
    background: rgba(255, 255, 255, 0.08);
    color: var(--text-primary, #fff);
  }

  .tab-bar {
    display: flex;
    gap: 6px;
    padding: 10px 18px;
    border-bottom: 1px solid var(--border-color, rgba(255, 255, 255, 0.08));
    overflow-x: auto;
    scrollbar-width: none;
    -webkit-overflow-scrolling: touch;
  }

  .tab-bar::-webkit-scrollbar {
    display: none;
  }

  .tab-bar button {
    background: transparent;
    border: 1px solid transparent;
    color: var(--text-secondary, #a1a1aa);
    padding: 6px 12px;
    border-radius: 999px;
    font-size: 0.85rem;
    font-weight: 500;
    cursor: pointer;
    white-space: nowrap;
    flex-shrink: 0;
  }

  .tab-bar button.active {
    background: var(--bg-surface, rgba(255, 255, 255, 0.1));
    color: var(--text-primary, #fff);
    border-color: var(--border-color, rgba(255, 255, 255, 0.12));
  }

  .modal-body {
    padding: 16px 18px;
    overflow-y: auto;
    display: flex;
    flex-direction: column;
    gap: 14px;
  }

  .panel-card, .job-card, .offer-card {
    background: var(--bg-surface, rgba(255, 255, 255, 0.04));
    border: 1px solid var(--border-color, rgba(255, 255, 255, 0.08));
    border-radius: 12px;
    padding: 14px;
  }

  .row-between {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    flex-wrap: wrap;
  }

  .pairing-grid {
    display: flex;
    gap: 16px;
    margin-top: 14px;
    align-items: center;
    flex-wrap: wrap;
  }

  .qr-box {
    background: #fff;
    padding: 8px;
    border-radius: 10px;
    width: 156px;
    height: 156px;
    display: flex;
    align-items: center;
    justify-content: center;
  }

  .qr-box :global(svg) {
    width: 100%;
    height: 100%;
  }

  .pairing-details {
    display: flex;
    flex-direction: column;
    gap: 8px;
    flex: 1;
    min-width: 0;
  }

  .detail-item {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }

  .detail-item .label {
    font-size: 0.75rem;
    color: var(--text-secondary, #a1a1aa);
  }

  .detail-item .val {
    font-size: 0.9rem;
    font-weight: 500;
  }

  .mono {
    font-family: var(--font-mono);
  }

  .pin-badge {
    display: inline-block;
    width: fit-content;
    font-family: var(--font-mono);
    font-size: 1.25rem;
    font-weight: 700;
    letter-spacing: 0.16em;
    padding: 4px 10px;
    border-radius: 8px;
    background: rgba(var(--accent-primary-rgb, 108, 92, 231), 0.16);
    color: var(--accent-primary, #6C5CE7);
  }

  .dest-row {
    display: flex;
    gap: 8px;
    margin-top: 10px;
  }

  .manual-grid {
    display: grid;
    grid-template-columns: 1.4fr 0.7fr 0.9fr auto;
    gap: 8px;
    margin-top: 10px;
  }

  @media (max-width: 600px) {
    .manual-grid {
      grid-template-columns: 1fr 1fr;
    }
  }

  .input {
    width: 100%;
    min-width: 0;
    background: rgba(0, 0, 0, 0.25);
    border: 1px solid var(--border-color, rgba(255, 255, 255, 0.14));
    border-radius: 8px;
    color: var(--text-primary, #fff);
    padding: 8px 10px;
    font-size: 0.85rem;
  }

  .checkbox-row {
    display: flex;
    align-items: center;
    gap: 8px;
    margin-top: 10px;
    font-size: 0.84rem;
    color: var(--text-secondary, #d4d4d8);
    cursor: pointer;
  }

  .checkbox-row.compact {
    margin-top: 0;
    white-space: nowrap;
  }

  .btn-primary, .btn-secondary {
    border: none;
    border-radius: 8px;
    padding: 8px 14px;
    font-size: 0.84rem;
    font-weight: 600;
    cursor: pointer;
    white-space: nowrap;
  }

  .btn-primary {
    background: var(--accent-primary, #6C5CE7);
    color: #000;
  }

  .btn-primary:disabled {
    opacity: 0.5;
    cursor: not-allowed;
  }

  .btn-secondary {
    background: rgba(255, 255, 255, 0.1);
    color: var(--text-primary, #fff);
  }

  .btn-primary.small, .btn-secondary.small {
    padding: 6px 10px;
    font-size: 0.8rem;
  }

  .qr-scan-btn {
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }

  .peer-list, .remote-list {
    display: flex;
    flex-direction: column;
    gap: 8px;
    margin-top: 10px;
  }

  .remote-list {
    max-height: 300px;
    overflow-y: auto;
  }

  .peer-row, .track-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    padding: 8px 10px;
    border-radius: 8px;
    background: rgba(255, 255, 255, 0.03);
    flex-wrap: wrap;
  }

  .track-row {
    justify-content: flex-start;
    flex-wrap: nowrap;
    cursor: pointer;
    border: 1px solid transparent;
    transition: background 120ms ease, border-color 120ms ease;
  }

  .track-row:hover {
    background: rgba(255, 255, 255, 0.06);
  }

  .track-row.selected {
    background: rgba(var(--accent-primary-rgb, 108, 92, 231), 0.12);
    border-color: rgba(var(--accent-primary-rgb, 108, 92, 231), 0.35);
  }

  .track-right {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-shrink: 0;
  }

  .fmt-tag {
    font-family: var(--font-mono);
    font-size: 0.7rem;
    padding: 1px 5px;
    border-radius: 4px;
    background: rgba(255, 255, 255, 0.08);
    color: var(--text-primary, #e4e4e7);
  }

  .manual-header-actions,
  .toolbar-left,
  .toolbar-right,
  .album-actions {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
  }

  .summary-strip {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    flex-wrap: wrap;
    padding: 8px 12px;
    border-radius: 10px;
    background: rgba(255, 255, 255, 0.04);
    border: 1px solid var(--border-color, rgba(255, 255, 255, 0.08));
  }

  .track-meta {
    display: flex;
    flex-direction: column;
    min-width: 0;
    flex: 1;
  }

  .truncate {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .pill {
    font-size: 0.72rem;
    padding: 2px 8px;
    border-radius: 999px;
    background: rgba(255, 255, 255, 0.12);
    color: var(--text-secondary, #d4d4d8);
  }

  .browser-toolbar, .filter-bar, .selection-bar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    flex-wrap: wrap;
  }

  .subtabs {
    display: flex;
    gap: 4px;
  }

  .subtabs button {
    background: transparent;
    border: none;
    color: var(--text-secondary, #a1a1aa);
    padding: 4px 10px;
    border-radius: 6px;
    cursor: pointer;
    font-size: 0.82rem;
  }

  .subtabs button.active {
    background: rgba(255, 255, 255, 0.12);
    color: var(--text-primary, #fff);
  }

  .link-btn {
    background: transparent;
    border: none;
    color: var(--accent-primary, #6C5CE7);
    cursor: pointer;
    font-size: 0.82rem;
    padding: 2px 4px;
  }

  .link-btn.danger {
    color: #f87171;
  }

  .progress-track {
    height: 6px;
    border-radius: 999px;
    background: rgba(255, 255, 255, 0.12);
    overflow: hidden;
    margin: 8px 0 6px;
  }

  .progress-fill {
    height: 100%;
    background: var(--accent-primary, #6C5CE7);
    transition: width 150ms ease;
  }

  .job-top, .job-bottom {
    display: flex;
    justify-content: space-between;
    gap: 8px;
    font-size: 0.8rem;
    flex-wrap: wrap;
  }

  .offer-card {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    flex-wrap: wrap;
    border-color: rgba(var(--accent-primary-rgb, 108, 92, 231), 0.4);
  }

  .offer-actions {
    display: flex;
    gap: 8px;
    flex-wrap: wrap;
  }

  .inline-pin-box {
    margin-top: 12px;
    padding-top: 12px;
    border-top: 1px solid var(--border-color, rgba(255, 255, 255, 0.08));
    font-size: 0.84rem;
  }

  /* Responsive tweaks across phones, small tablets, and short landscape screens */
  @media (max-width: 520px) {
    .modal-header {
      padding: 12px 14px;
    }

    .tab-bar {
      padding: 8px 14px;
    }

    .modal-body {
      padding: 12px 14px;
      gap: 12px;
    }

    .panel-card, .job-card, .offer-card {
      padding: 12px;
    }

    .pairing-grid {
      flex-direction: column;
      align-items: center;
      text-align: center;
    }

    .pairing-details {
      width: 100%;
      align-items: center;
    }

    .detail-item {
      align-items: center;
    }

    .dest-row {
      flex-direction: column;
    }

    .manual-grid {
      grid-template-columns: 1fr 1fr;
    }

    .manual-grid input:first-child,
    .manual-grid button {
      grid-column: 1 / -1;
    }

    .offer-actions {
      width: 100%;
    }

    .offer-actions button {
      flex: 1;
      min-height: 40px;
    }

    .transfer-modal.mobile .btn-primary,
    .transfer-modal.mobile .btn-secondary,
    .transfer-modal.mobile .tab-bar button {
      min-height: 40px;
    }

    .transfer-modal.mobile .icon-btn {
      min-width: 44px;
      min-height: 44px;
      display: inline-flex;
      align-items: center;
      justify-content: center;
    }

    .remote-list {
      max-height: 46dvh;
    }
  }

  @media (max-height: 520px) {
    .transfer-modal,
    .transfer-modal.mobile {
      max-height: 94dvh;
    }

    .remote-list {
      max-height: 180px;
    }
  }
</style>
