import { writable, get } from 'svelte/store';
import { invoke } from '@tauri-apps/api/core';
import { authState, triggerRealtimeSync, isLoggedIn, customServerStatus } from '$lib/stores/sync';
import { appSettings } from '$lib/stores/settings';
import { isMobilePlatform } from '$lib/stores/mobile';

export interface RemoteDevice {
    deviceId: string;
    deviceName: string;
    lastSeen: number;
    playerState?: RemotePlayerState;
}

export interface RemotePlayerState {
    track: {
        id: string;
        title: string;
        artist: string;
        album: string;
        coverUrl: string | null;
    } | null;
    isPlaying: boolean;
    currentTime: number;
    duration: number;
    volume: number;
    shuffle: boolean;
    repeat: 'none' | 'one' | 'all';
    updatedAt?: number;
}

export const activeRemoteDevice = writable<string | null>(null);

const INITIAL_RECONNECT_DELAY = 1000;
const MAX_RECONNECT_DELAY = 30000;

function createWebsocketStore() {
    const { subscribe, set, update } = writable<{
        connected: boolean;
        devices: RemoteDevice[];
        statusText: string;
    }>({
        connected: false,
        devices: [],
        statusText: 'Connecting...'
    });

    let socket: WebSocket | null = null;
    let reconnectTimeout: ReturnType<typeof setTimeout> | null = null;
    let reconnectDelay = INITIAL_RECONNECT_DELAY;
    let deviceId: string | null = null;
    let hasConnectedOnce = false;

    async function connect() {
        if (socket || !get(isLoggedIn) || get(customServerStatus).connected || get(appSettings).offlineMode) return;

        try {
            update(s => ({ ...s, statusText: 'Authenticating...' }));
            const serverUrl = await invoke<string>('sync_get_server_url');
            const token = await invoke<string | null>('sync_get_access_token');
            deviceId = await invoke<string>('sync_get_device_id');

            if (!token) {
                console.log('[WS] Cannot connect: No access token available');
                update(s => ({ ...s, statusText: 'No access token available' }));
                scheduleReconnect(); // We should retry just in case it's loading
                return;
            }

            // Convert http/https to ws/wss and pass auth via subprotocol (avoiding JWT in URLs/logs)
            const wsUrl = serverUrl.replace(/^http/, 'ws');
            console.log(`[WS] Connecting to ${wsUrl}...`);
            update(s => ({ ...s, statusText: 'Establishing real-time connection...' }));

            socket = new WebSocket(wsUrl, ['audion-auth', `bearer.${token}`]);

            socket.onopen = () => {
                console.log('[WS] Connected successfully');
                update(s => ({ ...s, connected: true, statusText: 'Real-time sync active' }));
                reconnectDelay = INITIAL_RECONNECT_DELAY;
                
                let deviceName = "Unknown Device";
                if (typeof window !== 'undefined') {
                    deviceName = get(isMobilePlatform) ? "Mobile Player" : "Desktop Player";
                }
                
                send('identify', { deviceId, deviceName });

                if (hasConnectedOnce) {
                    console.log('[WS] Reconnected — triggering catch-up sync');
                    void triggerRealtimeSync();
                }
                hasConnectedOnce = true;
            };

            socket.onmessage = (event) => {
                try {
                    const message = JSON.parse(event.data);
                    handleMessage(message);
                } catch (err) {
                    console.error('[WS] Failed to parse message:', err);
                }
            };

            socket.onclose = (event) => {
                const wasClean = event.wasClean;
                const code = event.code;
                const reason = event.reason;
                console.log(`[WS] Closed. Clean: ${wasClean}, Code: ${code}, Reason: ${reason}`);
                
                update(s => ({ ...s, connected: false, statusText: 'Connection closed' }));
                socket = null;
                scheduleReconnect();
            };

            socket.onerror = (err) => {
                console.error('[WS] Connection error event:', err);
            };

        } catch (err) {
            console.error('[WS] Connection failed:', err);
            update(s => ({ ...s, statusText: `Connection failed: ${err}` }));
            scheduleReconnect();
        }
    }

    const messageHandlers: Set<(type: string, payload: any) => void> = new Set();

    function handleMessage(message: any) {
        const { type, payload } = message;

        switch (type) {
            case 'sync_notify':
                console.log('[WS] Sync notification received');
                void triggerRealtimeSync();
                break;
            
            case 'devices_update':
                update(s => {
                    // Filter out own device and ensure unique IDs
                    const uniqueDevices = payload.devices.reduce((acc: RemoteDevice[], current: RemoteDevice) => {
                        if (current.deviceId === deviceId) return acc;
                        if (!acc.find(item => item.deviceId === current.deviceId)) {
                            acc.push(current);
                        }
                        return acc;
                    }, []);
                    
                    return { ...s, devices: uniqueDevices };
                });
                break;

            case 'player_state':
                update(s => {
                    const now = Date.now();
                    const devices = s.devices.map(d => {
                        if (d.deviceId === payload.deviceId) {
                            return { ...d, playerState: { ...payload, updatedAt: now } };
                        }
                        return d;
                    });
                    return { ...s, devices };
                });
                break;
            
            case 'pong':
                // Heartbeat handled by browser automatically
                break;
        }

        // Notify registered handlers
        for (const handler of messageHandlers) {
            handler(type, payload);
        }
    }

    function onMessage(handler: (type: string, payload: any) => void) {
        messageHandlers.add(handler);
        return () => messageHandlers.delete(handler);
    }

    let deferredReconnectListener: (() => void) | null = null;

    function clearDeferredReconnect() {
        if (deferredReconnectListener && typeof window !== 'undefined') {
            document.removeEventListener('visibilitychange', deferredReconnectListener);
            window.removeEventListener('online', deferredReconnectListener);
            deferredReconnectListener = null;
        }
    }

    function scheduleReconnect() {
        if (reconnectTimeout) clearTimeout(reconnectTimeout);
        clearDeferredReconnect();
        if (!get(isLoggedIn)) return;

        // Defer reconnects while the app is hidden/backgrounded or offline
        if (typeof document !== 'undefined' && (document.hidden || !navigator.onLine)) {
            deferredReconnectListener = () => {
                if (!document.hidden && navigator.onLine) {
                    clearDeferredReconnect();
                    scheduleReconnect();
                }
            };
            document.addEventListener('visibilitychange', deferredReconnectListener);
            window.addEventListener('online', deferredReconnectListener);
            update(s => ({ ...s, statusText: 'Paused in background' }));
            return;
        }

        const jitteredDelay = Math.round(reconnectDelay * (0.8 + Math.random() * 0.4));
        reconnectTimeout = setTimeout(() => {
            console.log(`[WS] Attempting reconnect in ${jitteredDelay}ms...`);
            connect();
            reconnectDelay = Math.min(reconnectDelay * 2, MAX_RECONNECT_DELAY);
        }, jitteredDelay);
        update(s => ({ ...s, statusText: `Reconnecting in ${Math.ceil(jitteredDelay / 1000)}s...` }));
    }

    function send(type: string, payload: any) {
        if (socket && socket.readyState === WebSocket.OPEN) {
            socket.send(JSON.stringify({ type, payload }));
        }
    }

    function disconnect() {
        if (reconnectTimeout) clearTimeout(reconnectTimeout);
        clearDeferredReconnect();
        if (socket) {
            socket.close();
            socket = null;
        }
        set({ connected: false, devices: [], statusText: 'Disconnected' });
    }

    // Defer cross-store subscriptions to a microtask to avoid circular-import TDZ
    // when sync.ts -> plugin-store.ts -> player/playback.ts -> websocket.ts loads.
    queueMicrotask(() => {
        if (!authState || !customServerStatus || !appSettings) return;

        authState.subscribe($auth => {
            const settings = get(appSettings);
            if ($auth.is_logged_in && !get(customServerStatus).connected && settings.remoteControlEnabled && !settings.offlineMode) {
                connect();
            } else {
                disconnect();
            }
        });

        customServerStatus.subscribe($server => {
            const settings = get(appSettings);
            if ($server.connected) {
                disconnect();
            } else if (get(authState).is_logged_in && settings.remoteControlEnabled && !settings.offlineMode) {
                connect();
            }
        });

        appSettings.subscribe($settings => {
            if ($settings.remoteControlEnabled && !$settings.offlineMode && get(authState).is_logged_in && !get(customServerStatus).connected) {
                connect();
            } else if (!$settings.remoteControlEnabled || $settings.offlineMode) {
                disconnect();
            }
        });
    });

    return {
        subscribe,
        send,
        connect,
        disconnect,
        onMessage,
        getDeviceId: () => deviceId
    };
}

export const wsStore = createWebsocketStore();
