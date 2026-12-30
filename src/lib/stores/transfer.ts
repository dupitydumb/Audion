import { writable } from "svelte/store";
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { refreshAll } from "$lib/stores/library";
import { addToast } from "$lib/stores/toast";

export interface TransferServerStatus {
  isRunning: boolean;
  deviceId: string;
  deviceName: string;
  lanIp: string | null;
  port: number;
  pin: string;
  qrPayload: string | null;
  qrSvg: string | null;
  lockedOut: boolean;
}

export interface TransferPeer {
  deviceId: string;
  deviceName: string;
  platform: string;
  host: string;
  port: number;
  isPaired: boolean;
  lastSeenMs: number;
}

export interface RemoteTrackItem {
  id: number;
  title: string;
  artist: string;
  album: string;
  albumArtist: string | null;
  trackNumber: number | null;
  duration: number | null;
  format: string | null;
  bitrate: number | null;
  sizeBytes: number;
  filename: string;
  contentHash: string | null;
  alreadyExists: boolean;
}

export interface RemotePlaylistItem {
  id: number;
  name: string;
  trackIds: number[];
}

export interface PeerManifest {
  deviceId: string;
  deviceName: string;
  platform: string;
  tracks: RemoteTrackItem[];
  playlists: RemotePlaylistItem[];
}

export interface TransferJobProgress {
  jobId: string;
  direction: "pull" | "push";
  peerName: string;
  status: "running" | "completed" | "cancelled" | "failed";
  completedTracks: number;
  totalTracks: number;
  skippedTracks: number;
  failedTracks: number;
  bytesTransferred: number;
  totalBytes: number;
  currentFile: string | null;
  error: string | null;
}

export interface IncomingTransferOffer {
  offerId: string;
  fromDeviceId: string;
  fromDeviceName: string;
  fromHost: string;
  fromPort: number;
  pullToken: string;
  trackIds: number[];
  trackCount: number;
  totalBytes: number;
  playlistName: string | null;
  previewTitles: string[];
}

export interface LanTransferModalState {
  open: boolean;
  mode: "receive" | "browse" | "send";
  preselectedTrackIds: number[];
  preselectedPlaylistName: string | null;
}

export const lanTransferModal = writable<LanTransferModalState>({
  open: false,
  mode: "receive",
  preselectedTrackIds: [],
  preselectedPlaylistName: null,
});

export const serverStatus = writable<TransferServerStatus | null>(null);
export const discoveredPeers = writable<TransferPeer[]>([]);
export const activeTransferJobs = writable<Record<string, TransferJobProgress>>({});
export const incomingOffers = writable<IncomingTransferOffer[]>([]);

export function openLanTransferModal(
  mode: "receive" | "browse" | "send" = "receive",
  preselectedTrackIds: number[] = [],
  preselectedPlaylistName: string | null = null,
) {
  lanTransferModal.set({
    open: true,
    mode,
    preselectedTrackIds,
    preselectedPlaylistName,
  });
}

export function closeLanTransferModal() {
  lanTransferModal.update((s) => ({
    ...s,
    open: false,
    preselectedTrackIds: [],
    preselectedPlaylistName: null,
  }));
}

let listenersInitialized = false;
const unlistenFns: UnlistenFn[] = [];

export async function initLanTransferListeners(): Promise<void> {
  if (listenersInitialized) return;
  listenersInitialized = true;

  try {
    unlistenFns.push(
      await listen<TransferPeer[]>("transfer:peers-updated", (event) => {
        discoveredPeers.set(event.payload);
      }),
    );

    unlistenFns.push(
      await listen<TransferJobProgress>("transfer:progress", (event) => {
        const job = event.payload;
        activeTransferJobs.update((map) => ({ ...map, [job.jobId]: job }));
        if (job.status === "completed") {
          const added = job.completedTracks - job.skippedTracks - job.failedTracks;
          addToast(
            `Wi-Fi transfer complete: ${added} added${job.skippedTracks ? `, ${job.skippedTracks} skipped` : ""}`,
            "success",
          );
        } else if (job.status === "failed") {
          addToast(`Wi-Fi transfer failed: ${job.error ?? "Unknown error"}`, "error");
        }
      }),
    );

    unlistenFns.push(
      await listen<IncomingTransferOffer>("transfer:incoming-offer", (event) => {
        const offer = event.payload;
        incomingOffers.update((list) => [...list, offer]);
        lanTransferModal.update((s) => ({ ...s, open: true }));
        addToast(
          `${offer.fromDeviceName} wants to send ${offer.trackCount} track${offer.trackCount === 1 ? "" : "s"}`,
          "info",
          5000,
        );
      }),
    );

    unlistenFns.push(
      await listen("transfer:library-updated", async () => {
        await refreshAll();
      }),
    );
  } catch (err) {
    console.warn("[LAN Transfer] Failed to register listeners:", err);
  }
}

export async function refreshLanStatus(): Promise<TransferServerStatus> {
  const status = await invoke<TransferServerStatus>("transfer_get_status");
  serverStatus.set(status);
  return status;
}

interface AndroidLanTransferBridge {
  hasNearbyWifiPermission(): boolean;
  requestNearbyWifiPermission(): void;
  hasCameraPermission(): boolean;
  requestCameraPermission(): void;
}

type AndroidPermissionKind = "nearbyWifi" | "camera";

const pendingPermissionResolvers = new Map<AndroidPermissionKind, Array<(granted: boolean) => void>>();

function getAndroidLanTransferBridge(): AndroidLanTransferBridge | undefined {
  if (typeof window === "undefined") return undefined;
  return (window as unknown as { AndroidLanTransfer?: AndroidLanTransferBridge }).AndroidLanTransfer;
}

function registerPermissionCallback() {
  if (typeof window === "undefined") return;
  const w = window as unknown as {
    __onAndroidPermissionResult?: (kind: AndroidPermissionKind, granted: boolean) => void;
  };
  if (w.__onAndroidPermissionResult) return;
  w.__onAndroidPermissionResult = (kind, granted) => {
    const resolvers = pendingPermissionResolvers.get(kind);
    if (!resolvers) return;
    pendingPermissionResolvers.delete(kind);
    for (const resolve of resolvers) resolve(Boolean(granted));
  };
}

/**
 * Ensures the required Android runtime permission is granted before Wi-Fi transfer or QR scanning.
 * On desktop, iOS (where Info.plist triggers native prompts automatically), and older Android versions,
 * this resolves to true immediately.
 */
export function ensureAndroidLanPermission(kind: AndroidPermissionKind): Promise<boolean> {
  const bridge = getAndroidLanTransferBridge();
  if (!bridge) return Promise.resolve(true);

  const alreadyGranted =
    kind === "nearbyWifi" ? bridge.hasNearbyWifiPermission() : bridge.hasCameraPermission();
  if (alreadyGranted) return Promise.resolve(true);

  registerPermissionCallback();

  return new Promise<boolean>((resolve) => {
    let settled = false;
    const finish = (granted: boolean) => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      resolve(granted);
    };

    const timer = setTimeout(() => finish(false), 30_000);
    const list = pendingPermissionResolvers.get(kind) ?? [];
    list.push(finish);
    pendingPermissionResolvers.set(kind, list);

    if (kind === "nearbyWifi") {
      bridge.requestNearbyWifiPermission();
    } else {
      bridge.requestCameraPermission();
    }
  });
}

export async function startLanServer(): Promise<TransferServerStatus> {
  await ensureAndroidLanPermission("nearbyWifi");
  const status = await invoke<TransferServerStatus>("transfer_start_server");
  serverStatus.set(status);
  return status;
}

export async function stopLanServer(): Promise<TransferServerStatus> {
  const status = await invoke<TransferServerStatus>("transfer_stop_server");
  serverStatus.set(status);
  return status;
}

export async function startPeerDiscovery(): Promise<void> {
  await ensureAndroidLanPermission("nearbyWifi");
  await invoke("transfer_start_discovery");
  const peers = await invoke<TransferPeer[]>("transfer_get_peers");
  discoveredPeers.set(peers);
}

export async function stopPeerDiscovery(): Promise<void> {
  await invoke("transfer_stop_discovery");
}

export async function pairWithPeer(
  host: string,
  port: number,
  pin: string,
): Promise<TransferPeer> {
  const peer = await invoke<TransferPeer>("transfer_pair_peer", {
    host,
    port,
    pin,
  });
  const peers = await invoke<TransferPeer[]>("transfer_get_peers");
  discoveredPeers.set(peers);
  return peer;
}

export async function fetchPeerManifest(peerDeviceId: string): Promise<PeerManifest> {
  return invoke<PeerManifest>("transfer_get_peer_manifest", { peerDeviceId });
}

export async function pullTracksFromPeer(
  peerDeviceId: string,
  trackIds: number[],
  destDir: string,
  skipDuplicates: boolean = true,
  playlistName: string | null = null,
): Promise<string> {
  return invoke<string>("transfer_pull_tracks", {
    peerDeviceId,
    trackIds,
    destDir,
    skipDuplicates,
    playlistName,
  });
}

export async function sendTracksOffer(
  peerDeviceId: string,
  trackIds: number[],
  playlistName: string | null = null,
): Promise<string> {
  return invoke<string>("transfer_send_offer", {
    peerDeviceId,
    trackIds,
    playlistName,
  });
}

export async function respondToOffer(
  offerId: string,
  accept: boolean,
  destDir: string | null = null,
  skipDuplicates: boolean = true,
): Promise<string | null> {
  const jobId = await invoke<string | null>("transfer_respond_offer", {
    offerId,
    accept,
    destDir,
    skipDuplicates,
  });
  incomingOffers.update((list) => list.filter((o) => o.offerId !== offerId));
  return jobId;
}

export async function cancelTransferJob(jobId: string): Promise<void> {
  await invoke("transfer_cancel_job", { jobId });
}

export async function getDefaultTransferDestDir(): Promise<string> {
  return invoke<string>("transfer_get_default_dest_dir");
}

export function parseLanQrPayload(
  raw: string,
): { host: string; port: number; pin: string } | null {
  try {
    const trimmed = raw.trim();
    if (!trimmed.startsWith("audion-lan://")) return null;
    const url = new URL(trimmed.replace("audion-lan://", "http://"));
    const host = url.searchParams.get("host");
    const port = Number(url.searchParams.get("port"));
    const pin = url.searchParams.get("pin");
    if (!host || !Number.isFinite(port) || port <= 0 || !pin) return null;
    return { host, port, pin };
  } catch {
    return null;
  }
}

export function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  if (bytes < 1024 * 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
  return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} GB`;
}
