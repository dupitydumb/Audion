<script lang="ts">
    import { createEventDispatcher } from 'svelte';
    import { tracks } from '$lib/stores/library';
    import { likedTrackIds } from '$lib/stores/liked';
    import {
        smartPlaylists,
        countSmartPlaylist,
        SMART_RULE_FIELDS,
        type SmartPlaylist,
        type SmartPlaylistRule,
        type SmartRuleField,
        type SmartRuleOperator,
        type SmartSortBy,
    } from '$lib/stores/smartPlaylists';
    import Icon from '$lib/components/Icon.svelte';
    import BaseModal from '$lib/components/ui/BaseModal.svelte';

    export let open = false;
    export let editing: SmartPlaylist | null = null;

    const dispatch = createEventDispatcher<{ close: void; saved: SmartPlaylist }>();

    let name = '';
    let description = '';
    let matchMode: 'all' | 'any' = 'all';
    let sortBy: SmartSortBy = 'title';
    let sortDir: 'asc' | 'desc' = 'asc';
    let limitStr = '';
    let rules: SmartPlaylistRule[] = [];
    let wasOpen = false;
    let lastEditingId: string | null = null;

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
        if (editing) {
            name = editing.name;
            description = editing.description || '';
            matchMode = editing.matchMode;
            sortBy = editing.sortBy;
            sortDir = editing.sortDir;
            limitStr = editing.limit ? String(editing.limit) : '';
            rules = editing.rules.map((r) => ({ ...r }));
        } else {
            name = '';
            description = '';
            matchMode = 'all';
            sortBy = 'artist';
            sortDir = 'asc';
            limitStr = '';
            rules = [
                { id: `r_${Date.now()}`, field: 'genre', operator: 'contains', value: '' },
            ];
        }
    } else if (!open && wasOpen) {
        wasOpen = false;
        lastEditingId = null;
    }

    function fieldKind(field: SmartRuleField): 'text' | 'number' | 'boolean' {
        return SMART_RULE_FIELDS.find((f) => f.id === field)?.kind ?? 'text';
    }

    function operatorsFor(field: SmartRuleField): { id: SmartRuleOperator; label: string }[] {
        const kind = fieldKind(field);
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
            ];
        }
        return [
            { id: 'contains', label: 'contains' },
            { id: 'not_contains', label: 'does not contain' },
            { id: 'equals', label: 'equals' },
            { id: 'not_equals', label: 'does not equal' },
        ];
    }

    function handleFieldChange(index: number, nextField: SmartRuleField) {
        const ops = operatorsFor(nextField);
        rules = rules.map((r, i) =>
            i === index
                ? {
                      ...r,
                      field: nextField,
                      operator: ops[0].id,
                      value: fieldKind(nextField) === 'boolean' ? '' : r.value,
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
        createdAt: 0,
        updatedAt: 0,
    } satisfies SmartPlaylist;

    $: previewCount = open ? countSmartPlaylist(previewDraft, $tracks, $likedTrackIds) : 0;

    function handleSave() {
        if (!name.trim()) return;
        const parsedLimit = limitStr.trim() ? parseInt(limitStr, 10) : null;
        const limit = parsedLimit && parsedLimit > 0 ? parsedLimit : null;
        if (editing && !editing.builtin) {
            smartPlaylists.update(editing.id, {
                name: name.trim(),
                description: description.trim(),
                matchMode,
                rules,
                sortBy,
                sortDir,
                limit,
            });
            const updated = smartPlaylists.getById(editing.id);
            if (updated) dispatch('saved', updated);
        } else {
            const created = smartPlaylists.create({
                name: name.trim(),
                description: description.trim(),
                icon: 'sparkles',
                matchMode,
                rules,
                sortBy,
                sortDir,
                limit,
            });
            dispatch('saved', created);
        }
        dispatch('close');
    }
</script>

<BaseModal
    {open}
    maxWidth="620px"
    ariaLabel="Smart Playlist Builder"
    on:close={() => dispatch('close')}
>
    <div slot="header" class="sp-title-row">
        <Icon name="sparkles" size={18} />
        <h2>{editing ? 'Edit Smart Playlist' : 'New Smart Playlist'}</h2>
    </div>

    <div class="sp-body">
                <div class="field-row">
                    <label for="sp-name">Playlist Name</label>
                    <input id="sp-name" type="text" placeholder="e.g. Late Night Jazz FLAC" bind:value={name} />
                </div>

                <div class="field-row">
                    <label for="sp-desc">Description (optional)</label>
                    <input id="sp-desc" type="text" placeholder="Short description of these rules" bind:value={description} />
                </div>

                <div class="match-row">
                    <span>Match</span>
                    <select bind:value={matchMode}>
                        <option value="all">ALL rules (AND)</option>
                        <option value="any">ANY rule (OR)</option>
                    </select>
                    <span class="live-badge">{previewCount} matching track{previewCount === 1 ? '' : 's'}</span>
                </div>

                <div class="rules-list">
                    {#each rules as rule, idx (rule.id)}
                        {@const kind = fieldKind(rule.field)}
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

                            {#if kind !== 'boolean'}
                                <input
                                    type={kind === 'number' ? 'number' : 'text'}
                                    list={rule.field === 'source_type' ? 'sp-source-types' : undefined}
                                    placeholder={rule.field === 'source_type'
                                        ? 'local, subsonic, tidal...'
                                        : kind === 'number'
                                          ? '0'
                                          : 'value...'}
                                    bind:value={rule.value}
                                />
                            {/if}

                            <button class="icon-btn danger" on:click={() => removeRule(idx)} aria-label="Remove rule">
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
                        <span>Add Rule</span>
                    </button>
                </div>

                <div class="sort-limit-row">
                    <div class="field-col">
                        <label for="sp-sort">Sort by</label>
                        <select id="sp-sort" bind:value={sortBy}>
                            <option value="title">Title</option>
                            <option value="artist">Artist</option>
                            <option value="album">Album</option>
                            <option value="year">Year</option>
                            <option value="duration">Duration</option>
                            <option value="bitrate">Bitrate</option>
                            <option value="source_type">Source</option>
                            <option value="date_added">Date Added</option>
                            <option value="random">Random (Shuffle)</option>
                        </select>
                    </div>
                    <div class="field-col">
                        <label for="sp-dir">Order</label>
                        <select id="sp-dir" bind:value={sortDir}>
                            <option value="asc">Ascending</option>
                            <option value="desc">Descending</option>
                        </select>
                    </div>
                    <div class="field-col">
                        <label for="sp-limit">Max Tracks</label>
                        <input id="sp-limit" type="number" min="1" placeholder="No limit" bind:value={limitStr} />
                    </div>
                </div>
            </div>

    <svelte:fragment slot="footer">
        <button class="btn-secondary" on:click={() => dispatch('close')}>Cancel</button>
        <button class="btn-primary" on:click={handleSave} disabled={!name.trim()}>
            <Icon name="check" size={15} />
            <span>{editing ? 'Save Changes' : 'Create Smart Playlist'}</span>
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
        grid-template-columns: 1fr 1fr 1fr;
        gap: var(--spacing-sm);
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

        .rule-row > input {
            grid-column: 1 / -1;
        }

        .sort-limit-row {
            grid-template-columns: 1fr;
        }
    }
</style>
