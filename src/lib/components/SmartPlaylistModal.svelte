<script lang="ts">
    import { createEventDispatcher } from 'svelte';
    import { _ } from 'svelte-i18n';
    import { tracks, playlists } from '$lib/stores/library';
    import { likedTrackIds } from '$lib/stores/liked';
    import { formatDuration, isTauri, getSonicSimilarityScores } from '$lib/api/tauri';
    import { invoke } from '@tauri-apps/api/core';
    import {
        smartPlaylists,
        smartPlaylistSignals,
        evaluateSmartPlaylist,
        SMART_RULE_FIELDS,
        type SmartPlaylist,
        type SmartPlaylistRule,
        type SmartPlaylistSignal,
        type SmartRuleField,
        type SmartRuleOperator,
        type SmartSortBy,
        type SmartLimitUnit,
        type SmartShuffleMode,
    } from '$lib/stores/smartPlaylists';
    import Icon from '$lib/components/Icon.svelte';
    import BaseModal from '$lib/components/ui/BaseModal.svelte';

    type FieldKind = 'text' | 'number' | 'boolean' | 'date' | 'playlist';

    export let open = false;
    export let editing: SmartPlaylist | null = null;

    const dispatch = createEventDispatcher<{ close: void; saved: SmartPlaylist }>();

    let name = '';
    let description = '';
    let matchMode: 'all' | 'any' = 'all';
    let sortBy: SmartSortBy = 'title';
    let sortDir: 'asc' | 'desc' = 'asc';
    let limitStr = '';
    let limitUnit: SmartLimitUnit = 'tracks';
    let shuffleMode: SmartShuffleMode = 'uniform';
    let sonicSeedTrackId: number | null = null;
    let sonicSeedSearch = '';
    let previewSonicScores: Record<number, number> = {};
    let lastLoadedSeedId: number | null = null;
    let rules: SmartPlaylistRule[] = [];
    let wasOpen = false;
    let lastEditingId: string | null = null;

    $: localSeedTracks = $tracks.filter((t) => !t.source_type || t.source_type === 'local');
    $: filteredSeedTracks = (() => {
        const list = sonicSeedSearch.trim()
            ? localSeedTracks
                  .filter((t) => {
                      const q = sonicSeedSearch.trim().toLowerCase();
                      return (
                          (t.title || '').toLowerCase().includes(q) ||
                          (t.artist || '').toLowerCase().includes(q)
                      );
                  })
                  .slice(0, 60)
            : localSeedTracks.slice(0, 60);
        if (sonicSeedTrackId && !list.some((t) => t.id === sonicSeedTrackId)) {
            const selected = localSeedTracks.find((t) => t.id === sonicSeedTrackId);
            if (selected) return [selected, ...list];
        }
        return list;
    })();

    async function ensureSignalsLoaded() {
        if (!isTauri() || $tracks.length === 0) return;
        try {
            const rows = await invoke<SmartPlaylistSignal[]>('get_smart_playlist_signals', {
                trackIds: $tracks.map((t) => t.id),
            });
            if (Array.isArray(rows) && rows.length > 0) {
                smartPlaylistSignals.update((prev) => {
                    const next = { ...prev };
                    for (const row of rows) next[row.track_id] = row;
                    return next;
                });
            }
        } catch {
            // Non-fatal in preview
        }
    }

    $: if (open && sortBy === 'sonic_similarity' && sonicSeedTrackId && sonicSeedTrackId !== lastLoadedSeedId && isTauri()) {
        lastLoadedSeedId = sonicSeedTrackId;
        getSonicSimilarityScores([sonicSeedTrackId])
            .then((scores) => {
                previewSonicScores = scores;
            })
            .catch(() => {
                previewSonicScores = {};
            });
    }

    $: availableSourceTypes = (() => {
        const set = new Set<string>(['local', 'subsonic', 'server', 'youtube-music', 'tidal', 'soundcloud', 'spotify']);
        for (const t of $tracks) {
            if (t.source_type) set.add(t.source_type);
        }
        return Array.from(set).sort();
    })();

    $: if (open && (!wasOpen || (editing?.id ?? null) !== lastEditingId)) {
        wasOpen = true;
        lastEditingId = editing?.id ?? null;
        lastLoadedSeedId = null;
        previewSonicScores = {};
        void ensureSignalsLoaded();
        if (editing) {
            name = editing.name;
            description = editing.description || '';
            matchMode = editing.matchMode;
            sortBy = editing.sortBy;
            sortDir = editing.sortDir;
            limitStr = editing.limit ? String(editing.limit) : '';
            limitUnit = editing.limitUnit ?? 'tracks';
            shuffleMode = editing.shuffleMode ?? 'uniform';
            sonicSeedTrackId = editing.sonicSeedTrackId ?? null;
            rules = editing.rules.map((r) => ({ ...r }));
        } else {
            name = '';
            description = '';
            matchMode = 'all';
            sortBy = 'artist';
            sortDir = 'asc';
            limitStr = '';
            limitUnit = 'tracks';
            shuffleMode = 'uniform';
            sonicSeedTrackId = null;
            rules = [
                { id: `r_${Date.now()}`, field: 'genre', operator: 'contains', value: '' },
            ];
        }
    } else if (!open && wasOpen) {
        wasOpen = false;
        lastEditingId = null;
    }

    function fieldKind(field: SmartRuleField): FieldKind {
        return SMART_RULE_FIELDS.find((f) => f.id === field)?.kind ?? 'text';
    }

    function operatorsForKind(kind: FieldKind): { id: SmartRuleOperator; label: string }[] {
        if (kind === 'boolean') {
            return [
                { id: 'is_true', label: 'is true' },
                { id: 'is_false', label: 'is false' },
            ];
        }
        if (kind === 'number') {
            return [
                { id: 'gte', label: '>=' },
                { id: 'gt', label: '>' },
                { id: 'lte', label: '<=' },
                { id: 'lt', label: '<' },
                { id: 'equals', label: '=' },
                { id: 'not_equals', label: '!=' },
                { id: 'between', label: 'between' },
                { id: 'is_empty', label: 'is empty' },
                { id: 'is_not_empty', label: 'is not empty' },
            ];
        }
        if (kind === 'date') {
            return [
                { id: 'within_days', label: 'within last N days' },
                { id: 'older_than_days', label: 'older than N days' },
                { id: 'after', label: 'after' },
                { id: 'before', label: 'before' },
                { id: 'between', label: 'between' },
                { id: 'is_empty', label: 'is empty' },
                { id: 'is_not_empty', label: 'is not empty' },
            ];
        }
        if (kind === 'playlist') {
            return [{ id: 'equals', label: 'playlist' }];
        }
        return [
            { id: 'contains', label: 'contains' },
            { id: 'not_contains', label: 'does not contain' },
            { id: 'equals', label: 'equals' },
            { id: 'not_equals', label: 'does not equal' },
            { id: 'starts_with', label: 'starts with' },
            { id: 'ends_with', label: 'ends with' },
            { id: 'matches_regex', label: 'matches regex' },
            { id: 'is_empty', label: 'is empty' },
            { id: 'is_not_empty', label: 'is not empty' },
        ];
    }

    function operatorsFor(field: SmartRuleField): { id: SmartRuleOperator; label: string }[] {
        return operatorsForKind(fieldKind(field));
    }

    function hidesValueInput(kind: FieldKind, operator: SmartRuleOperator): boolean {
        return kind === 'boolean' || operator === 'is_empty' || operator === 'is_not_empty';
    }

    function handleFieldChange(index: number, nextField: SmartRuleField) {
        const nextKind = fieldKind(nextField);
        const ops = operatorsForKind(nextKind);
        rules = rules.map((r, i) =>
            i === index
                ? {
                      ...r,
                      field: nextField,
                      operator: ops[0].id,
                      value:
                          nextKind === 'boolean'
                              ? ''
                              : nextKind === 'playlist'
                                ? String($playlists[0]?.id ?? '')
                                : r.value,
                      value2: undefined,
                  }
                : r,
        );
    }

    function addRule() {
        rules = [
            ...rules,
            {
                id: `r_${Date.now()}_${rules.length}`,
                field: 'artist',
                operator: 'contains',
                value: '',
            },
        ];
    }

    function removeRule(index: number) {
        rules = rules.filter((_, i) => i !== index);
    }

    $: previewDraft = {
        id: editing?.id || 'preview',
        name: name.trim() || 'Smart Playlist',
        description: description.trim(),
        matchMode,
        rules,
        sortBy,
        sortDir,
        limit: limitStr.trim() ? Math.max(1, parseInt(limitStr, 10) || 0) : null,
        limitUnit,
        shuffleMode: sortBy === 'random' ? shuffleMode : undefined,
        shuffleSeed: editing?.shuffleSeed,
        sonicSeedTrackId: sortBy === 'sonic_similarity' ? sonicSeedTrackId : null,
        createdAt: 0,
        updatedAt: 0,
    } satisfies SmartPlaylist;

    $: previewTracks = open
        ? evaluateSmartPlaylist(previewDraft, $tracks, $likedTrackIds, {
              signals: $smartPlaylistSignals,
              sonicSimilarityScores: previewSonicScores,
          })
        : [];
    $: previewCount = previewTracks.length;
    $: previewSample = previewTracks.slice(0, 6);
    $: previewDuration = previewTracks.reduce((sum, t) => sum + (t.duration || 0), 0);

    function handleSave() {
        if (!name.trim()) return;
        const parsedLimit = limitStr.trim() ? parseInt(limitStr, 10) : null;
        const limit = parsedLimit && parsedLimit > 0 ? parsedLimit : null;
        const payload = {
            name: name.trim(),
            description: description.trim(),
            matchMode,
            rules,
            sortBy,
            sortDir,
            limit,
            limitUnit,
            shuffleMode: sortBy === 'random' ? shuffleMode : undefined,
            sonicSeedTrackId: sortBy === 'sonic_similarity' ? sonicSeedTrackId : null,
        };
        if (editing && !editing.builtin) {
            smartPlaylists.update(editing.id, payload);
            const updated = smartPlaylists.getById(editing.id);
            if (updated) dispatch('saved', updated);
        } else {
            const created = smartPlaylists.create({
                ...payload,
                icon: 'sparkles',
            });
            dispatch('saved', created);
        }
        dispatch('close');
    }
</script>

<BaseModal
    {open}
    maxWidth="620px"
    ariaLabel={$_('smartPlaylists.builderLabel', { default: 'Smart Playlist Builder' })}
    on:close={() => dispatch('close')}
>
    <div slot="header" class="sp-title-row">
        <Icon name="sparkles" size={18} />
        <h2>{editing ? $_('smartPlaylists.editTitle', { default: 'Edit Smart Playlist' }) : $_('smartPlaylists.new', { default: 'New Smart Playlist' })}</h2>
    </div>

    <div class="sp-body">
                <div class="field-row">
                    <label for="sp-name">{$_('smartPlaylists.nameLabel', { default: 'Playlist Name' })}</label>
                    <input id="sp-name" type="text" placeholder={$_('smartPlaylists.namePlaceholder', { default: 'e.g. Late Night Jazz FLAC' })} bind:value={name} />
                </div>

                <div class="field-row">
                    <label for="sp-desc">{$_('smartPlaylists.descLabel', { default: 'Description (optional)' })}</label>
                    <input id="sp-desc" type="text" placeholder={$_('smartPlaylists.descPlaceholder', { default: 'Short description of these rules' })} bind:value={description} />
                </div>

                <div class="match-row">
                    <span>{$_('smartPlaylists.matchLabel', { default: 'Match' })}</span>
                    <select bind:value={matchMode}>
                        <option value="all">{$_('smartPlaylists.matchAllRules', { default: 'ALL rules (AND)' })}</option>
                        <option value="any">{$_('smartPlaylists.matchAnyRule', { default: 'ANY rule (OR)' })}</option>
                    </select>
                    <span class="live-badge">{$_('smartPlaylists.matchingTracks', { values: { count: previewCount }, default: `${previewCount} matching track${previewCount === 1 ? '' : 's'}` })}</span>
                </div>

                {#if previewSample.length > 0}
                    <div class="live-preview" aria-label={$_('smartPlaylists.previewAriaLabel', { default: 'Live preview of matching tracks' })}>
                        <div class="live-preview-header">
                            <span>{$_('smartPlaylists.previewTitle', { values: { shown: previewSample.length, total: previewCount }, default: `Preview (${previewSample.length} of ${previewCount})` })}</span>
                            {#if previewDuration > 0}
                                <span>{$_('smartPlaylists.previewDuration', { values: { duration: formatDuration(previewDuration) }, default: `${formatDuration(previewDuration)} total` })}</span>
                            {/if}
                        </div>
                        <ul class="live-preview-list">
                            {#each previewSample as track (track.id)}
                                <li>
                                    <span class="preview-title">{track.title || 'Unknown Title'}</span>
                                    <span class="preview-sep">•</span>
                                    <span class="preview-artist">{track.artist || 'Unknown Artist'}</span>
                                </li>
                            {/each}
                        </ul>
                    </div>
                {/if}

                <div class="rules-list">
                    {#each rules as rule, idx (rule.id)}
                        {@const kind = fieldKind(rule.field)}
                        {@const hideVal = hidesValueInput(kind, rule.operator)}
                        <div class="rule-row">
                            <select
                                value={rule.field}
                                on:change={(e) => handleFieldChange(idx, e.currentTarget.value as SmartRuleField)}
                            >
                                {#each SMART_RULE_FIELDS as f}
                                    <option value={f.id}>{f.label}</option>
                                {/each}
                            </select>

                            <select bind:value={rule.operator}>
                                {#each operatorsFor(rule.field) as op}
                                    <option value={op.id}>{op.label}</option>
                                {/each}
                            </select>

                            {#if !hideVal}
                                {#if rule.operator === 'between'}
                                    <div class="between-inputs">
                                        <input
                                            type={kind === 'date' ? 'date' : kind === 'number' ? 'number' : 'text'}
                                            placeholder={$_('smartPlaylists.minPlaceholder', { default: 'min' })}
                                            aria-label={$_('smartPlaylists.minPlaceholder', { default: 'Minimum value' })}
                                            bind:value={rule.value}
                                        />
                                        <span class="between-sep">–</span>
                                        <input
                                            type={kind === 'date' ? 'date' : kind === 'number' ? 'number' : 'text'}
                                            placeholder={$_('smartPlaylists.maxPlaceholder', { default: 'max' })}
                                            aria-label={$_('smartPlaylists.maxPlaceholder', { default: 'Maximum value' })}
                                            bind:value={rule.value2}
                                        />
                                    </div>
                                {:else if rule.operator === 'within_days' || rule.operator === 'older_than_days'}
                                    <input
                                        type="number"
                                        min="0"
                                        placeholder={$_('smartPlaylists.daysPlaceholder', { default: 'days' })}
                                        bind:value={rule.value}
                                    />
                                {:else if rule.operator === 'before' || rule.operator === 'after'}
                                    <input type="date" bind:value={rule.value} />
                                {:else if kind === 'playlist'}
                                    <select bind:value={rule.value}>
                                        {#if $playlists.length === 0}
                                            <option value="">{$_('smartPlaylists.noPlaylists', { default: 'No playlists' })}</option>
                                        {:else}
                                            {#each $playlists as pl (pl.id)}
                                                <option value={String(pl.id)}>{pl.name}</option>
                                            {/each}
                                        {/if}
                                    </select>
                                {:else}
                                    <input
                                        type={kind === 'number' ? 'number' : 'text'}
                                        list={rule.field === 'source_type' ? 'sp-source-types' : undefined}
                                        placeholder={rule.field === 'source_type'
                                            ? 'local, subsonic, tidal...'
                                            : rule.operator === 'matches_regex'
                                              ? $_('smartPlaylists.regexPlaceholder', { default: 'regex pattern...' })
                                              : kind === 'number'
                                                ? '0'
                                                : $_('smartPlaylists.valuePlaceholder', { default: 'value...' })}
                                        bind:value={rule.value}
                                    />
                                {/if}
                            {/if}

                            <button class="icon-btn danger" on:click={() => removeRule(idx)} aria-label={$_('smartPlaylists.removeRule', { default: 'Remove rule' })}>
                                <Icon name="trash" size={14} />
                            </button>
                        </div>
                    {/each}

                    <datalist id="sp-source-types">
                        {#each availableSourceTypes as src}
                            <option value={src}></option>
                        {/each}
                    </datalist>

                    <button class="add-rule-btn" on:click={addRule}>
                        <Icon name="plus" size={14} />
                        <span>{$_('smartPlaylists.addRule', { default: 'Add Rule' })}</span>
                    </button>
                </div>

                <div class="sort-limit-row">
                    <div class="field-col">
                        <label for="sp-sort">{$_('smartPlaylists.sortBy', { default: 'Sort by' })}</label>
                        <select id="sp-sort" bind:value={sortBy}>
                            <option value="title">{$_('smartPlaylists.sortTitle', { default: 'Title' })}</option>
                            <option value="artist">{$_('smartPlaylists.sortArtist', { default: 'Artist' })}</option>
                            <option value="album">{$_('smartPlaylists.sortAlbum', { default: 'Album' })}</option>
                            <option value="year">{$_('smartPlaylists.sortYear', { default: 'Year' })}</option>
                            <option value="duration">{$_('smartPlaylists.sortDuration', { default: 'Duration' })}</option>
                            <option value="bitrate">{$_('smartPlaylists.sortBitrate', { default: 'Bitrate' })}</option>
                            <option value="source_type">{$_('smartPlaylists.sortSource', { default: 'Source' })}</option>
                            <option value="date_added">{$_('smartPlaylists.sortDateAdded', { default: 'Date Added' })}</option>
                            <option value="play_count">{$_('smartPlaylists.sortPlayCount', { default: 'Play Count' })}</option>
                            <option value="last_played_secs_ago">{$_('smartPlaylists.sortLastPlayed', { default: 'Last Played' })}</option>
                            <option value="analyzed_bpm">{$_('smartPlaylists.sortAnalyzedBpm', { default: 'Analyzed BPM' })}</option>
                            <option value="acoustic_energy">{$_('smartPlaylists.sortAcousticEnergy', { default: 'Acoustic Energy' })}</option>
                            <option value="sonic_similarity">{$_('smartPlaylists.sortSonicSimilarity', { default: 'Sonic Similarity to Seed' })}</option>
                            <option value="random">{$_('smartPlaylists.sortRandom', { default: 'Random (Shuffle)' })}</option>
                        </select>
                    </div>
                    <div class="field-col">
                        <label for="sp-dir">{$_('smartPlaylists.sortOrder', { default: 'Order' })}</label>
                        <select id="sp-dir" bind:value={sortDir}>
                            <option value="asc">{$_('smartPlaylists.sortAsc', { default: 'Ascending' })}</option>
                            <option value="desc">{$_('smartPlaylists.sortDesc', { default: 'Descending' })}</option>
                        </select>
                    </div>
                    <div class="field-col">
                        <label for="sp-limit">{$_('smartPlaylists.limitLabel', { default: 'Limit' })}</label>
                        <div class="limit-control">
                            <input id="sp-limit" type="number" min="1" placeholder={$_('smartPlaylists.noLimit', { default: 'No limit' })} bind:value={limitStr} />
                            <select aria-label={$_('smartPlaylists.limitLabel', { default: 'Limit unit' })} bind:value={limitUnit}>
                                <option value="tracks">{$_('smartPlaylists.limitUnitTracks', { default: 'tracks' })}</option>
                                <option value="minutes">{$_('smartPlaylists.limitUnitMinutes', { default: 'minutes' })}</option>
                                <option value="mb">{$_('smartPlaylists.limitUnitMb', { default: 'MB' })}</option>
                            </select>
                        </div>
                    </div>
                </div>

                {#if sortBy === 'random'}
                    <div class="field-col shuffle-row">
                        <label for="sp-shuffle-mode">{$_('smartPlaylists.shuffleMode', { default: 'Shuffle Mode' })}</label>
                        <select id="sp-shuffle-mode" bind:value={shuffleMode}>
                            <option value="uniform">{$_('smartPlaylists.shuffleUniform', { default: 'Uniform random' })}</option>
                            <option value="favor_unplayed">{$_('smartPlaylists.shuffleFavorUnplayed', { default: 'Favor unplayed' })}</option>
                            <option value="favor_liked">{$_('smartPlaylists.shuffleFavorLiked', { default: 'Favor liked' })}</option>
                            <option value="favor_recent">{$_('smartPlaylists.shuffleFavorRecent', { default: 'Favor recent' })}</option>
                        </select>
                    </div>
                {/if}

                {#if sortBy === 'sonic_similarity'}
                    <div class="field-col shuffle-row">
                        <label for="sp-sonic-seed">{$_('smartPlaylists.sonicSeedTrack', { default: 'Seed Track (Sonic Similarity)' })}</label>
                        <input
                            type="text"
                            placeholder={$_('smartPlaylists.sonicSeedFilterPlaceholder', { default: 'Filter local tracks...' })}
                            bind:value={sonicSeedSearch}
                        />
                        <select
                            id="sp-sonic-seed"
                            value={sonicSeedTrackId ? String(sonicSeedTrackId) : ''}
                            on:change={(e) => {
                                const raw = e.currentTarget.value;
                                sonicSeedTrackId = raw ? Number(raw) : null;
                            }}
                        >
                            <option value="">{$_('smartPlaylists.selectSeedTrack', { default: 'Select a seed track...' })}</option>
                            {#each filteredSeedTracks as tr (tr.id)}
                                <option value={String(tr.id)}>
                                    {tr.title || 'Unknown'} - {tr.artist || 'Unknown'}
                                </option>
                            {/each}
                        </select>
                    </div>
                {/if}
            </div>

    <svelte:fragment slot="footer">
        <button class="btn-secondary" on:click={() => dispatch('close')}>{$_('smartPlaylists.cancel', { default: 'Cancel' })}</button>
        <button class="btn-primary" on:click={handleSave} disabled={!name.trim()}>
            <Icon name="check" size={15} />
            <span>{editing ? $_('smartPlaylists.saveChanges', { default: 'Save Changes' }) : $_('smartPlaylists.create', { default: 'Create Smart Playlist' })}</span>
        </button>
    </svelte:fragment>
</BaseModal>

<style>
    .sp-title-row {
        display: flex;
        align-items: center;
        gap: var(--spacing-sm);
        color: var(--accent-primary);
    }

    .sp-title-row h2 {
        margin: 0;
        font-size: var(--font-size-lg);
        color: var(--text-primary);
    }

    .sp-body {
        display: flex;
        flex-direction: column;
        gap: var(--spacing-md);
    }

    .field-row,
    .field-col {
        display: flex;
        flex-direction: column;
        gap: var(--spacing-xs);
    }

    label {
        font-size: var(--font-size-xs);
        font-weight: var(--font-weight-semibold);
        color: var(--text-secondary);
    }

    input,
    select {
        padding: var(--spacing-sm);
        border-radius: var(--radius-md);
        border: 1px solid var(--border-color);
        background: var(--bg-surface);
        color: var(--text-primary);
        font-size: var(--font-size-base);
        transition: border-color var(--transition-fast), background-color var(--transition-fast);
    }

    input:hover,
    select:hover {
        background: var(--bg-elevated);
    }

    input:focus-visible,
    select:focus-visible {
        outline: none;
        border-color: var(--accent-primary);
        background: var(--bg-elevated);
    }

    .match-row {
        display: flex;
        align-items: center;
        gap: var(--spacing-sm);
        flex-wrap: wrap;
        font-size: var(--font-size-base);
    }

    .live-badge {
        margin-left: auto;
        padding: var(--spacing-xs) var(--spacing-sm);
        border-radius: var(--radius-full);
        background: var(--accent-subtle);
        color: var(--accent-primary);
        font-size: var(--font-size-xs);
        font-weight: var(--font-weight-bold);
    }

    .rules-list {
        display: flex;
        flex-direction: column;
        gap: var(--spacing-sm);
    }

    .rule-row {
        display: grid;
        grid-template-columns: 1.2fr 1fr 1.2fr auto;
        gap: var(--spacing-sm);
        align-items: center;
    }

    .add-rule-btn {
        align-self: flex-start;
        display: inline-flex;
        align-items: center;
        gap: var(--spacing-xs);
        padding: var(--spacing-xs) var(--spacing-md);
        border-radius: var(--radius-md);
        border: 1px dashed var(--border-color);
        background: transparent;
        color: var(--text-primary);
        font-size: var(--font-size-sm);
        font-weight: var(--font-weight-medium);
        cursor: pointer;
        transition: background-color var(--transition-fast), border-color var(--transition-fast), color var(--transition-fast);
    }

    .add-rule-btn:hover {
        background: var(--bg-highlight);
        border-color: var(--accent-primary);
        color: var(--text-primary);
    }

    .add-rule-btn:focus-visible {
        outline: 2px solid var(--accent-primary);
        outline-offset: 2px;
        border-color: var(--accent-primary);
    }

    .sort-limit-row {
        display: grid;
        grid-template-columns: 1fr 1fr 1.25fr;
        gap: var(--spacing-sm);
    }

    .limit-control {
        display: grid;
        grid-template-columns: 1fr auto;
        gap: var(--spacing-xs);
    }

    .between-inputs {
        display: grid;
        grid-template-columns: 1fr auto 1fr;
        align-items: center;
        gap: var(--spacing-xs);
        min-width: 0;
    }

    .between-inputs input {
        min-width: 0;
        width: 100%;
    }

    .between-sep {
        color: var(--text-subdued);
        font-size: var(--font-size-xs);
    }

    .live-preview {
        display: flex;
        flex-direction: column;
        gap: var(--spacing-xs);
        padding: var(--spacing-sm);
        border-radius: var(--radius-md);
        border: 1px solid var(--border-color);
        background: var(--bg-surface);
    }

    .live-preview-header {
        display: flex;
        align-items: center;
        justify-content: space-between;
        gap: var(--spacing-sm);
        font-size: var(--font-size-xs);
        font-weight: var(--font-weight-semibold);
        color: var(--text-secondary);
    }

    .live-preview-list {
        list-style: none;
        margin: 0;
        padding: 0;
        display: flex;
        flex-direction: column;
        gap: var(--spacing-xs);
    }

    .live-preview-list li {
        display: flex;
        align-items: center;
        gap: var(--spacing-xs);
        font-size: var(--font-size-xs);
        min-width: 0;
        white-space: nowrap;
        overflow: hidden;
        text-overflow: ellipsis;
    }

    .preview-title {
        color: var(--text-primary);
        font-weight: var(--font-weight-medium);
        overflow: hidden;
        text-overflow: ellipsis;
    }

    .preview-sep {
        color: var(--text-subdued);
        flex-shrink: 0;
    }

    .preview-artist {
        color: var(--text-secondary);
        overflow: hidden;
        text-overflow: ellipsis;
    }

    .shuffle-row {
        max-width: 240px;
    }

    .icon-btn {
        background: transparent;
        border: none;
        color: var(--text-secondary);
        cursor: pointer;
        padding: var(--spacing-xs);
        border-radius: var(--radius-sm);
        display: inline-flex;
        align-items: center;
        justify-content: center;
        transition: color var(--transition-fast), background-color var(--transition-fast);
    }

    .icon-btn:hover {
        color: var(--text-primary);
        background: var(--bg-highlight);
    }

    .icon-btn:focus-visible {
        outline: 2px solid var(--accent-primary);
        outline-offset: 2px;
    }

    .icon-btn.danger:hover {
        color: var(--error-color, #f15e6c);
        background: var(--bg-highlight);
    }

    .icon-btn.danger:focus-visible {
        outline-color: var(--error-color, #f15e6c);
        color: var(--error-color, #f15e6c);
    }

    .btn-primary:disabled {
        opacity: 0.45;
        cursor: not-allowed;
    }

    @media (max-width: 640px) {
        .rule-row {
            grid-template-columns: 1fr 1fr auto;
            gap: var(--spacing-sm);
        }

        .rule-row > input,
        .rule-row > .between-inputs,
        .rule-row > select:nth-child(3) {
            grid-column: 1 / -1;
        }

        .sort-limit-row {
            grid-template-columns: 1fr;
        }

        .shuffle-row {
            max-width: none;
        }
    }
</style>
