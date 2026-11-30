// forwards webview console calls into the same tracing pipeline as the backend 
// (see commands/logs.rs::log_from_frontend),
// so a single exported log file covers both sides
// see the "Export logs" button in Settings > About

import { invoke } from '@tauri-apps/api/core';
import { get } from 'svelte/store';
import { isTauri } from '$lib/api/tauri';
import { appSettings } from '$lib/stores/settings';

let initialized = false;

const SENSITIVE_PARAM_RE =
    /([?&](?:token|access_token|refresh_token|auth|authorization|sig|signature|key|api_key|apikey|password|secret)=)[^&\s"']+/gi;
const BEARER_RE = /(Bearer\s+)[A-Za-z0-9\-._~+/]+=*/gi;

export function redactSensitive(text: string): string {
    return text
        .replace(SENSITIVE_PARAM_RE, '$1[REDACTED]')
        .replace(BEARER_RE, '$1[REDACTED]');
}

// keep references to the real console methods before patching,
// so our own forwarding calls (and anything invoke() itself logs on failure)
// never re-enter the patched methods and loop
const original = {
    log: console.log.bind(console),
    info: console.info.bind(console),
    warn: console.warn.bind(console),
    error: console.error.bind(console),
    debug: console.debug.bind(console),
};

export function formatArgs(args: unknown[]): string {
    const raw = args
        .map((arg) => {
            if (typeof arg === 'string') return arg;
            if (arg instanceof Error) return `${arg.name}: ${arg.message}\n${arg.stack ?? ''}`;
            try {
                return JSON.stringify(arg);
            } catch {
                return String(arg);
            }
        })
        .join(' ');
    return redactSensitive(raw);
}

function shouldForwardVerbose(): boolean {
    if (typeof import.meta !== 'undefined' && (import.meta as any).env?.DEV) {
        return true;
    }
    try {
        return !!get(appSettings).developerMode;
    } catch {
        return false;
    }
}

function forward(level: 'info' | 'warn' | 'error' | 'debug', args: unknown[]) {
    if ((level === 'info' || level === 'debug') && !shouldForwardVerbose()) {
        return;
    }
    // fire and forget: never let logging itself block or throw into the caller
    invoke('log_from_frontend', { level, message: formatArgs(args) }).catch(() => {});
}

/**
 * patch console.log/info/warn/error/debug to also forward into the backend log file
 * safe to call multiple times, only patches once
 */
export function initConsoleCapture() {
    if (initialized || !isTauri()) return;
    initialized = true;

    console.log = (...args: unknown[]) => {
        original.log(...args);
        forward('info', args);
    };
    console.info = (...args: unknown[]) => {
        original.info(...args);
        forward('info', args);
    };
    console.warn = (...args: unknown[]) => {
        original.warn(...args);
        forward('warn', args);
    };
    console.error = (...args: unknown[]) => {
        original.error(...args);
        forward('error', args);
    };
    console.debug = (...args: unknown[]) => {
        original.debug(...args);
        forward('debug', args);
    };

    if (typeof window !== 'undefined') {
        window.addEventListener('error', (event) => {
            forward('error', [`Uncaught: ${event.message}`, event.error]);
        });
        window.addEventListener('unhandledrejection', (event) => {
            forward('error', [`Unhandled rejection:`, event.reason]);
        });
    }
}