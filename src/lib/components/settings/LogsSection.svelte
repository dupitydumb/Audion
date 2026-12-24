<script lang="ts">
  import { onMount } from "svelte";
  import { _ } from "svelte-i18n";
  import Icon from "$lib/components/Icon.svelte";
  import { addToast } from "$lib/stores/toast";
  import {
    capturedLogs,
    clearCapturedLogs,
    type CapturedLogEntry,
    type CapturedLogLevel,
  } from "$lib/services/console-capture";
  import {
    readRecentLogs,
    clearLogFile,
    exportLogFile,
    isTauri,
  } from "$lib/api/tauri";

  export const open: boolean = true;

  type LogSource = "console" | "file";
  type LevelFilter = "all" | "error" | "warn" | "info";

  let source: LogSource = "console";
  let levelFilter: LevelFilter = "all";
  let searchQuery = "";

  let fileLines: string[] = [];
  let loadingFile = false;
  let fileError = "";
  let exporting = false;

  onMount(() => {
    if (isTauri()) {
      loadFileLogs();
    }
  });

  async function loadFileLogs() {
    if (!isTauri() || loadingFile) return;
    loadingFile = true;
    fileError = "";
    try {
      fileLines = await readRecentLogs(400);
    } catch (err) {
      fileError = err instanceof Error ? err.message : String(err);
    } finally {
      loadingFile = false;
    }
  }

  function detectLineLevel(line: string): CapturedLogLevel {
    if (/\bERROR\b/i.test(line)) return "error";
    if (/\bWARN\b/i.test(line)) return "warn";
    if (/\bDEBUG\b/i.test(line)) return "debug";
    return "info";
  }

  function matchesLevel(level: CapturedLogLevel, filter: LevelFilter): boolean {
    if (filter === "all") return true;
    if (filter === "error") return level === "error";
    if (filter === "warn") return level === "warn";
    return level === "info" || level === "debug";
  }

  function formatTime(iso: string): string {
    const idx = iso.indexOf("T");
    if (idx === -1) return iso;
    return iso.slice(idx + 1, idx + 13);
  }

  $: normalizedQuery = searchQuery.trim().toLowerCase();

  $: filteredConsoleLogs = $capturedLogs.filter((entry) => {
    if (!matchesLevel(entry.level, levelFilter)) return false;
    if (!normalizedQuery) return true;
    return (
      entry.message.toLowerCase().includes(normalizedQuery) ||
      entry.level.toLowerCase().includes(normalizedQuery)
    );
  });

  $: filteredFileLines = fileLines.filter((line) => {
    const level = detectLineLevel(line);
    if (!matchesLevel(level, levelFilter)) return false;
    if (!normalizedQuery) return true;
    return line.toLowerCase().includes(normalizedQuery);
  });

  function formatConsoleText(entries: CapturedLogEntry[]): string {
    return entries
      .map(
        (e) =>
          `[${e.timestamp}] [${e.level.toUpperCase()}] ${e.message}`,
      )
      .join("\n");
  }

  function getVisibleLogText(): string {
    if (source === "console") {
      return formatConsoleText(filteredConsoleLogs);
    }
    return filteredFileLines.join("\n");
  }

  async function handleCopy() {
    const text = getVisibleLogText();
    if (!text) {
      addToast(
        $_("settings.logsNothingToCopy", { default: "No logs to copy" }),
        "info",
      );
      return;
    }
    try {
      await navigator.clipboard.writeText(text);
      addToast(
        $_("settings.logsCopied", { default: "Logs copied to clipboard" }),
        "success",
      );
    } catch (err) {
      addToast(
        `Failed to copy logs: ${err instanceof Error ? err.message : String(err)}`,
        "error",
      );
    }
  }

  async function handleClear() {
    if (source === "console") {
      clearCapturedLogs();
      addToast(
        $_("settings.logsCleared", { default: "Console logs cleared" }),
        "info",
      );
      return;
    }
    try {
      await clearLogFile();
      fileLines = [];
      addToast(
        $_("settings.logFileCleared", { default: "App log file cleared" }),
        "info",
      );
    } catch (err) {
      addToast(
        `Failed to clear log file: ${err instanceof Error ? err.message : String(err)}`,
        "error",
      );
    }
  }

  async function handleExport() {
    if (exporting) return;
    exporting = true;
    try {
      const saved = await exportLogFile();
      if (saved) {
        addToast(
          $_("settings.exportLogsSuccess", {
            default: "Logs exported successfully",
          }),
          "success",
        );
      }
    } catch (err) {
      const text = getVisibleLogText();
      if (typeof navigator !== "undefined" && navigator.share && text) {
        try {
          await navigator.share({
            title: `audion-log-${new Date().toISOString().slice(0, 10)}.txt`,
            text,
          });
          return;
        } catch {
          // User cancelled or share unavailable; fall through to toast
        }
      }
      addToast(
        `Export unavailable on this platform — use Copy instead (${err instanceof Error ? err.message : String(err)})`,
        "warning",
      );
    } finally {
      exporting = false;
    }
  }
</script>

<section class="settings-section" aria-labelledby="logs-heading">
  <div class="section-body">
    <div class="settings-card logs-card">
      <div class="logs-header">
        <div>
          <span id="logs-heading" class="setting-title">
            {$_("settings.developerLogs", { default: "Developer Logs" })}
          </span>
          <span class="setting-description">
            {$_("settings.developerLogsDesc", {
              default:
                "Inspect console errors, playback diagnostics, and backend logs directly on-device.",
            })}
          </span>
        </div>
      </div>

      <div class="logs-toolbar">
        <div class="source-tabs" role="tablist" aria-label="Log source">
          <button
            type="button"
            role="tab"
            class="source-tab"
            class:active={source === "console"}
            aria-selected={source === "console"}
            on:click={() => (source = "console")}
          >
            Console & Errors ({$capturedLogs.length})
          </button>
          {#if isTauri()}
            <button
              type="button"
              role="tab"
              class="source-tab"
              class:active={source === "file"}
              aria-selected={source === "file"}
              on:click={() => {
                source = "file";
                loadFileLogs();
              }}
            >
              App Log File ({fileLines.length})
            </button>
          {/if}
        </div>

        <div class="logs-actions">
          {#if source === "file" && isTauri()}
            <button
              type="button"
              class="action-btn"
              on:click={loadFileLogs}
              disabled={loadingFile}
              title="Refresh log file"
            >
              <Icon name="refresh-cw" size={14} />
              <span>{loadingFile ? "Loading…" : "Refresh"}</span>
            </button>
          {/if}
          <button
            type="button"
            class="action-btn"
            on:click={handleCopy}
            title="Copy visible logs"
          >
            <Icon name="copy" size={14} />
            <span>Copy</span>
          </button>
          <button
            type="button"
            class="action-btn"
            on:click={handleClear}
            title="Clear logs"
          >
            <Icon name="trash" size={14} />
            <span>Clear</span>
          </button>
          {#if isTauri()}
            <button
              type="button"
              class="action-btn"
              on:click={handleExport}
              disabled={exporting}
              title="Export log file"
            >
              <Icon name="download" size={14} />
              <span>{exporting ? "Exporting…" : "Export"}</span>
            </button>
          {/if}
        </div>
      </div>

      <div class="logs-filters">
        <div class="level-chips" role="group" aria-label="Log level filter">
          <button
            type="button"
            class="level-chip"
            class:active={levelFilter === "all"}
            on:click={() => (levelFilter = "all")}
          >
            All
          </button>
          <button
            type="button"
            class="level-chip error"
            class:active={levelFilter === "error"}
            on:click={() => (levelFilter = "error")}
          >
            Errors
          </button>
          <button
            type="button"
            class="level-chip warn"
            class:active={levelFilter === "warn"}
            on:click={() => (levelFilter = "warn")}
          >
            Warnings
          </button>
          <button
            type="button"
            class="level-chip info"
            class:active={levelFilter === "info"}
            on:click={() => (levelFilter = "info")}
          >
            Info / Debug
          </button>
        </div>

        <input
          type="search"
          class="logs-search-input"
          bind:value={searchQuery}
          placeholder="Filter logs (e.g. Player, aac, timeout)…"
          aria-label="Filter logs"
        />
      </div>

      <div class="logs-viewport" role="log" aria-live="polite">
        {#if source === "console"}
          {#if filteredConsoleLogs.length === 0}
            <div class="logs-empty">
              No captured console logs matching the current filter.
            </div>
          {:else}
            {#each filteredConsoleLogs as entry (entry.id)}
              <div class="log-row {entry.level}">
                <span class="log-time">{formatTime(entry.timestamp)}</span>
                <span class="log-badge {entry.level}">
                  {entry.level.toUpperCase()}
                </span>
                <span class="log-text">{entry.message}</span>
              </div>
            {/each}
          {/if}
        {:else if fileError}
          <div class="logs-empty error-text">
            Failed to read log file: {fileError}
          </div>
        {:else if loadingFile && fileLines.length === 0}
          <div class="logs-empty">Loading backend log file…</div>
        {:else if filteredFileLines.length === 0}
          <div class="logs-empty">
            No backend log lines matching the current filter.
          </div>
        {:else}
          {#each filteredFileLines as line, i (`${i}-${line.slice(0, 24)}`)}
            {@const lineLevel = detectLineLevel(line)}
            <div class="log-row {lineLevel}">
              <span class="log-text">{line}</span>
            </div>
          {/each}
        {/if}
      </div>
    </div>
  </div>
</section>

<style>
  .logs-card {
    display: flex;
    flex-direction: column;
    gap: var(--spacing-md);
  }

  .logs-header {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }

  .logs-toolbar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: var(--spacing-sm);
  }

  .source-tabs {
    display: inline-flex;
    flex-wrap: wrap;
    gap: 6px;
    background: var(--bg-base, rgba(0, 0, 0, 0.2));
    padding: 4px;
    border-radius: var(--radius-md);
    border: 1px solid var(--border-color);
  }

  .source-tab {
    border: none;
    background: transparent;
    color: var(--text-secondary);
    font-size: var(--font-size-xs);
    font-weight: var(--font-weight-medium);
    padding: 6px 10px;
    border-radius: var(--radius-sm);
    cursor: pointer;
    transition: background-color var(--transition-fast), border-color var(--transition-fast), color var(--transition-fast), opacity var(--transition-fast), transform var(--transition-fast);
  }

  .source-tab.active {
    background: var(--accent-primary);
    color: var(--text-on-accent, #ffffff);
    font-weight: var(--font-weight-bold, 700);
  }

  .logs-actions {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }

  .action-btn {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    padding: 6px 10px;
    border-radius: var(--radius-sm);
    border: 1px solid var(--border-color);
    background: var(--bg-elevated, var(--bg-surface));
    color: var(--text-primary);
    font-size: var(--font-size-xs);
    font-weight: var(--font-weight-medium);
    cursor: pointer;
    transition: background-color var(--transition-fast), border-color var(--transition-fast), color var(--transition-fast), opacity var(--transition-fast), transform var(--transition-fast);
  }

  .action-btn:hover:not(:disabled) {
    background: var(--bg-highlight);
    border-color: var(--text-subdued);
  }

  .action-btn:disabled {
    opacity: 0.5;
    cursor: not-allowed;
  }

  .logs-filters {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: var(--spacing-sm);
  }

  .level-chips {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }

  .level-chip {
    padding: 4px 10px;
    border-radius: var(--radius-full);
    border: 1px solid var(--border-color);
    background: transparent;
    color: var(--text-secondary);
    font-size: 0.75rem;
    font-weight: var(--font-weight-medium);
    cursor: pointer;
    transition: background-color var(--transition-fast), border-color var(--transition-fast), color var(--transition-fast), opacity var(--transition-fast), transform var(--transition-fast);
  }

  .level-chip.active {
    background: var(--bg-highlight);
    color: var(--text-primary);
    border-color: var(--text-primary);
  }

  .level-chip.error.active {
    background: color-mix(in srgb, var(--accent-error, #ef4444) 22%, transparent);
    border-color: var(--accent-error, #ef4444);
    color: var(--accent-error);
  }

  .level-chip.warn.active {
    background: color-mix(in srgb, var(--accent-warning, #f59e0b) 22%, transparent);
    border-color: var(--accent-warning, #f59e0b);
    color: var(--accent-warning);
  }

  .logs-search-input {
    flex: 1 1 180px;
    min-width: 0;
    padding: 7px 10px;
    border-radius: var(--radius-sm);
    border: 1px solid var(--border-color);
    background: var(--bg-base, rgba(0, 0, 0, 0.25));
    color: var(--text-primary);
    font-size: var(--font-size-xs);
  }

  .logs-viewport {
    max-height: 52vh;
    min-height: 200px;
    overflow-y: auto;
    overflow-x: hidden;
    padding: var(--spacing-sm);
    border-radius: var(--radius-md);
    border: 1px solid var(--border-color);
    background: rgba(0, 0, 0, 0.35);
    font-family: var(--font-mono);
    font-size: 0.74rem;
    line-height: 1.45;
    display: flex;
    flex-direction: column;
    gap: 4px;
    -webkit-overflow-scrolling: touch;
  }

  .log-row {
    display: flex;
    align-items: baseline;
    gap: 8px;
    padding: 4px 6px;
    border-radius: 4px;
    overflow-wrap: anywhere;
    word-break: break-word;
  }

  .log-row.error {
    background: rgba(239, 68, 68, 0.12);
    color: var(--accent-error);
  }

  .log-row.warn {
    background: rgba(245, 158, 11, 0.1);
    color: var(--accent-warning);
  }

  .log-row.debug {
    color: var(--text-subdued);
  }

  .log-time {
    flex-shrink: 0;
    color: var(--text-subdued);
    font-size: 0.68rem;
  }

  .log-badge {
    flex-shrink: 0;
    padding: 1px 5px;
    border-radius: 3px;
    font-size: 0.64rem;
    font-weight: 700;
    background: rgba(255, 255, 255, 0.1);
    color: var(--text-secondary);
  }

  .log-badge.error {
    background: rgba(239, 68, 68, 0.3);
    color: var(--accent-error);
  }

  .log-badge.warn {
    background: rgba(245, 158, 11, 0.25);
    color: var(--accent-warning);
  }

  .log-text {
    flex: 1;
    min-width: 0;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }

  .logs-empty {
    padding: var(--spacing-lg);
    text-align: center;
    color: var(--text-subdued);
    font-family: inherit;
  }

  .logs-empty.error-text {
    color: var(--accent-error);
  }

  :global(html.layout-mobile) .source-tab,
  :global(html.layout-mobile) .action-btn {
    min-height: 44px;
    padding: 0 12px;
  }

  :global(html.layout-mobile) .level-chip {
    min-height: 36px;
    padding: 6px 12px;
  }

  :global(html.layout-mobile) .logs-search-input {
    min-height: 44px;
    font-size: 1rem;
  }
</style>
