import type { Track } from '$lib/api/tauri';
import type { StreamSourceResult } from '$lib/plugins/providers';
import { globalProviders } from '$lib/plugins/providers';
import { pluginStore } from '$lib/stores/plugin-store';
import { nativeAudioRegisterStreamHeaders } from '$lib/services/native-audio';

export const DEFAULT_STREAM_RESOLVE_TIMEOUT_MS = 15_000;

export interface ResolveStreamOptions {
    preferHttp: boolean;
    bypassCache?: boolean;
    failedUrl?: string;
    excludeClient?: string;
    signal?: AbortSignal;
    timeoutMs?: number;
    /** Optional raw path/URI (e.g. `youtube://abc`) when different from `track.path`. */
    audioPath?: string;
    /** When true (default), registers returned HTTP headers with the native Rust stream opener. */
    registerHeaders?: boolean;
    /** Optional runtime override for testing. */
    runtime?: {
        resolveStreamInfo?: (
            sourceType: string,
            externalId: string,
            opts?: Record<string, unknown>,
        ) => Promise<Partial<StreamSourceResult> | null>;
        resolveStreamUrl?: (
            sourceType: string,
            externalId: string,
            opts?: Record<string, unknown>,
        ) => Promise<string | null>;
    } | null;
    /** Optional providers override for testing. */
    providers?: {
        resolveStream: typeof globalProviders.resolveStream;
        getStreamProvider: typeof globalProviders.getStreamProvider;
        getAllStreamProviders: typeof globalProviders.getAllStreamProviders;
        resolveTrackStream: typeof globalProviders.resolveTrackStream;
    };
}

export interface ResolvedStream {
    url: string;
    headers?: Record<string, string>;
    meta: Partial<StreamSourceResult> | null;
    source: 'runtime-info' | 'runtime-url' | 'provider-stream' | 'query-handoff';
}

export function extractCustomSchemeIdentity(
    audioPath: string,
    track?: Track | null,
): { sourceType: string | null; externalId: string | null } {
    const schemeIdx = audioPath.indexOf('://');
    if (schemeIdx > 0) {
        const scheme = audioPath.slice(0, schemeIdx).trim();
        const rest = audioPath.slice(schemeIdx + 3).trim();
        if (scheme && rest && scheme !== 'http' && scheme !== 'https' && scheme !== 'blob' && scheme !== 'file') {
            return { sourceType: scheme, externalId: rest };
        }
    }
    return {
        sourceType: track?.source_type || null,
        externalId: track?.external_id || null,
    };
}

function isHttpUrl(url: string | undefined | null): boolean {
    return !!url && (url.startsWith('http://') || url.startsWith('https://'));
}

function selectPreferredUrl(
    info: Partial<StreamSourceResult>,
    preferHttp: boolean,
): string | null {
    if (preferHttp && isHttpUrl(info.url)) {
        return info.url!;
    }
    return info.rawBlobUrl || info.url || null;
}

function withTimeoutAndAbort<T>(
    promise: Promise<T>,
    timeoutMs: number,
    label: string,
    signal?: AbortSignal,
): Promise<T> {
    if (signal?.aborted) {
        return Promise.reject(new DOMException(`${label} aborted`, 'AbortError'));
    }
    return new Promise<T>((resolve, reject) => {
        let settled = false;
        const cleanup = () => {
            clearTimeout(timer);
            signal?.removeEventListener('abort', onAbort);
        };
        const onAbort = () => {
            if (settled) return;
            settled = true;
            cleanup();
            reject(new DOMException(`${label} aborted`, 'AbortError'));
        };
        const timer = setTimeout(() => {
            if (settled) return;
            settled = true;
            cleanup();
            reject(new Error(`${label} timed out after ${timeoutMs}ms`));
        }, timeoutMs);

        signal?.addEventListener('abort', onAbort, { once: true });

        Promise.resolve(promise).then(
            (val) => {
                if (settled) return;
                settled = true;
                cleanup();
                resolve(val);
            },
            (err) => {
                if (settled) return;
                settled = true;
                cleanup();
                reject(err);
            },
        );
    });
}

function isAbortError(err: unknown): boolean {
    return (
        (err instanceof DOMException && err.name === 'AbortError') ||
        (err instanceof Error && err.name === 'AbortError')
    );
}

/**
 * Unified plugin stream resolver.
 * Resolution priority:
 *   1. `runtime.resolveStreamInfo` -> fallback `runtime.resolveStreamUrl`
 *   2. `providers.resolveStream` (or `provider.getStream` when `bypassCache` is set)
 *   3. `providers.resolveTrackStream` (cross-provider query handoff)
 */
export async function resolvePlayableStream(
    track: Track,
    opts: ResolveStreamOptions,
): Promise<ResolvedStream | null> {
    const {
        preferHttp,
        bypassCache = false,
        failedUrl,
        excludeClient,
        signal,
        timeoutMs = DEFAULT_STREAM_RESOLVE_TIMEOUT_MS,
        audioPath = track.path || '',
        registerHeaders = true,
    } = opts;

    if (signal?.aborted) return null;

    const runtime = opts.runtime !== undefined ? opts.runtime : (pluginStore.getRuntime() as ResolveStreamOptions['runtime']);
    const providers = opts.providers ?? globalProviders;
    const { sourceType, externalId } = extractCustomSchemeIdentity(audioPath, track);

    let derivedExcludeClient = excludeClient;
    if (!derivedExcludeClient && failedUrl) {
        try {
            derivedExcludeClient = new URL(failedUrl).searchParams.get('c') || undefined;
        } catch {
            // ignore malformed URL
        }
    }

    const resolverOpts: Record<string, unknown> = {
        track,
        preferHttp,
        ...(bypassCache ? { forceRefresh: true, bypassCache: true } : {}),
        ...(failedUrl ? { failedUrl } : {}),
        ...(derivedExcludeClient ? { excludeClient: derivedExcludeClient } : {}),
    };

    const finalize = async (result: ResolvedStream): Promise<ResolvedStream | null> => {
        if (signal?.aborted) return null;
        if (registerHeaders && result.headers && Object.keys(result.headers).length > 0 && isHttpUrl(result.url)) {
            await nativeAudioRegisterStreamHeaders(result.url, result.headers).catch(() => {});
        }
        if (signal?.aborted) return null;
        return result;
    };

    try {
        // 1. Plugin runtime (resolveStreamInfo -> resolveStreamUrl)
        if (runtime && sourceType && externalId) {
            if (typeof runtime.resolveStreamInfo === 'function') {
                const info = await withTimeoutAndAbort(
                    runtime.resolveStreamInfo(sourceType, externalId, resolverOpts),
                    timeoutMs,
                    `Stream resolver (${sourceType})`,
                    signal,
                );
                if (signal?.aborted) return null;
                if (info) {
                    const url = selectPreferredUrl(info, preferHttp);
                    if (url) {
                        return await finalize({
                            url,
                            headers: info.headers,
                            meta: info,
                            source: 'runtime-info',
                        });
                    }
                }
            } else if (typeof runtime.resolveStreamUrl === 'function') {
                const url = await withTimeoutAndAbort(
                    runtime.resolveStreamUrl(sourceType, externalId, resolverOpts),
                    timeoutMs,
                    `Stream resolver (${sourceType})`,
                    signal,
                );
                if (signal?.aborted) return null;
                if (url) {
                    return await finalize({
                        url,
                        meta: null,
                        source: 'runtime-url',
                    });
                }
            }
        }

        // 2. Direct stream provider (globalProviders.resolveStream / provider.getStream)
        if (sourceType && externalId) {
            if (bypassCache) {
                const provider = providers.getStreamProvider(sourceType);
                if (provider && typeof (provider as any).getStream === 'function') {
                    const res = await withTimeoutAndAbort(
                        (provider as any).getStream(externalId, undefined, resolverOpts) as Promise<
                            Partial<StreamSourceResult> | string | null
                        >,
                        timeoutMs,
                        `Provider stream (${sourceType})`,
                        signal,
                    );
                    if (signal?.aborted) return null;
                    if (res) {
                        const meta = typeof res === 'string' ? { url: res } : res;
                        const url = selectPreferredUrl(meta, preferHttp);
                        if (url) {
                            return await finalize({
                                url,
                                headers: meta.headers,
                                meta,
                                source: 'provider-stream',
                            });
                        }
                    }
                }
            }

            const streamRes = await withTimeoutAndAbort(
                providers.resolveStream(sourceType, externalId),
                timeoutMs,
                `Provider stream (${sourceType})`,
                signal,
            );
            if (signal?.aborted) return null;
            if (streamRes) {
                if (typeof streamRes === 'string') {
                    return await finalize({
                        url: streamRes,
                        meta: null,
                        source: 'provider-stream',
                    });
                }
                const url = selectPreferredUrl(streamRes, preferHttp);
                if (url) {
                    return await finalize({
                        url,
                        headers: streamRes.headers,
                        meta: streamRes,
                        source: 'provider-stream',
                    });
                }
            }
        }

        // 3. Cross-provider query handoff (globalProviders.resolveTrackStream)
        if (providers.getAllStreamProviders().length > 0) {
            const queryStream = await withTimeoutAndAbort(
                providers.resolveTrackStream(track as any, undefined, bypassCache ? resolverOpts : undefined),
                timeoutMs,
                'Query stream handoff',
                signal,
            );
            if (signal?.aborted) return null;
            if (queryStream && queryStream.isFullStream && queryStream.url) {
                const url = selectPreferredUrl(queryStream, preferHttp);
                if (url && (!failedUrl || !bypassCache || url !== failedUrl)) {
                    return await finalize({
                        url,
                        headers: queryStream.headers,
                        meta: queryStream,
                        source: 'query-handoff',
                    });
                }
            }
        }
    } catch (err) {
        if (isAbortError(err) || signal?.aborted) {
            return null;
        }
        throw err;
    }

    return null;
}
