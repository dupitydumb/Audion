<script lang="ts">
    import { createEventDispatcher } from 'svelte';
    import { tracks } from '$lib/stores/library';
    import { likedTrackIds } from '$lib/stores/liked';
    import {
        smartPlaylists,
        evaluateSmartPlaylist,
        SMART_RULE_FIELDS,
        type SmartPlaylist,
        type SmartPlaylistRule,
        type SmartRuleField,
        type SmartRuleOperator,
        type SmartSortBy,
    } from '$lib/stores/smartPlaylists';
    import Icon from '$lib/components/Icon.svelte';
    import { portal } from '$lib/actions/portal';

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

    $: if (open) {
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

    $: previewCount = open ? evaluateSmartPlaylist(previewDraft, $tracks, $likedTrackIds).length : 0;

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

{#if open}
    <div
        class="sp-backdrop"
        use:portal
        role="presentation"
        on:click|self={() => dispatch('close')}
    >
        <div class="sp-modal" role="dialog" aria-modal="true" aria-label="Smart Playlist Builder">
            <div class="sp-header">
                <div class="sp-title-row">
                    <Icon name="sparkles" size={18} />
                    <h2>{editing ? 'Edit Smart Playlist' : 'New Smart Playlist'}</h2>
                </div>
                <button class="icon-btn" on:click={() => dispatch('close')} aria-label="Close">
                    <Icon name="x" size={18} />
                </button>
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
                                    placeholder={kind === 'number' ? '0' : 'value...'}
                                    bind:value={rule.value}
                                />
                            {/if}

                            <button class="icon-btn danger" on:click={() => removeRule(idx)} aria-label="Remove rule">
                                <Icon name="trash" size={14} />
                            </button>
                        </div>
                    {/each}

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
                            <option value="date_added">Date Added</option>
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

            <div class="sp-footer">
                <button class="btn-secondary" on:click={() => dispatch('close')}>Cancel</button>
                <button class="btn-primary" on:click={handleSave} disabled={!name.trim()}>
                    <Icon name="check" size={15} />
                    <span>{editing ? 'Save Changes' : 'Create Smart Playlist'}</span>
                </button>
            </div>
        </div>
    </div>
{/if}

<style>
    .sp-backdrop {
        position: fixed;
        inset: 0;
        background: rgba(0, 0, 0, 0.65);
        backdrop-filter: blur(6px);
        display: flex;
        align-items: center;
        justify-content: center;
        z-index: 9500;
        padding: 16px;
    }

    .sp-modal {
        width: min(620px, 100%);
        max-height: 88vh;
        display: flex;
        flex-direction: column;
        background: var(--bg-elevated, #18181c);
        border: 1px solid var(--border-color, rgba(255, 255, 255, 0.12));
        border-radius: 14px;
        overflow: hidden;
        color: var(--text-primary);
    }

    .sp-header {
        display: flex;
        align-items: center;
        justify-content: space-between;
        padding: 16px 20px;
        border-bottom: 1px solid var(--border-color, rgba(255, 255, 255, 0.08));
    }

    .sp-title-row {
        display: flex;
        align-items: center;
        gap: 8px;
        color: var(--accent-primary, #1db954);
    }

    .sp-title-row h2 {
        margin: 0;
        font-size: 1.08rem;
        color: var(--text-primary);
    }

    .sp-body {
        padding: 18px 20px;
        overflow-y: auto;
        display: flex;
        flex-direction: column;
        gap: 14px;
    }

    .field-row,
    .field-col {
        display: flex;
        flex-direction: column;
        gap: 5px;
    }

    label {
        font-size: 0.78rem;
        font-weight: 600;
        color: var(--text-secondary);
    }

    input,
    select {
        padding: 8px 10px;
        border-radius: 8px;
        border: 1px solid var(--border-color, rgba(255, 255, 255, 0.12));
        background: var(--bg-surface, rgba(255, 255, 255, 0.05));
        color: var(--text-primary);
        font-size: 0.86rem;
    }

    .match-row {
        display: flex;
        align-items: center;
        gap: 10px;
        flex-wrap: wrap;
        font-size: 0.85rem;
    }

    .live-badge {
        margin-left: auto;
        padding: 4px 10px;
        border-radius: 999px;
        background: rgba(29, 185, 84, 0.16);
        color: var(--accent-primary, #1db954);
        font-size: 0.78rem;
        font-weight: 700;
    }

    .rules-list {
        display: flex;
        flex-direction: column;
        gap: 8px;
    }

    .rule-row {
        display: grid;
        grid-template-columns: 1.2fr 1fr 1.2fr auto;
        gap: 8px;
        align-items: center;
    }

    .add-rule-btn {
        align-self: flex-start;
        display: inline-flex;
        align-items: center;
        gap: 6px;
        padding: 6px 12px;
        border-radius: 8px;
        border: 1px dashed var(--border-color, rgba(255, 255, 255, 0.2));
        background: transparent;
        color: var(--text-primary);
        font-size: 0.82rem;
        cursor: pointer;
    }

    .sort-limit-row {
        display: grid;
        grid-template-columns: 1fr 1fr 1fr;
        gap: 10px;
    }

    .sp-footer {
        display: flex;
        justify-content: flex-end;
        gap: 10px;
        padding: 14px 20px;
        border-top: 1px solid var(--border-color, rgba(255, 255, 255, 0.08));
    }

    .icon-btn {
        background: transparent;
        border: none;
        color: var(--text-secondary);
        cursor: pointer;
        padding: 6px;
        border-radius: 6px;
        display: inline-flex;
    }

    .icon-btn.danger:hover {
        color: #f87171;
    }

    .btn-secondary,
    .btn-primary {
        display: inline-flex;
        align-items: center;
        gap: 6px;
        padding: 8px 16px;
        border-radius: 999px;
        font-size: 0.85rem;
        font-weight: 600;
        cursor: pointer;
        border: none;
    }

    .btn-secondary {
        background: var(--bg-surface, rgba(255, 255, 255, 0.08));
        color: var(--text-primary);
    }

    .btn-primary {
        background: var(--accent-primary, #1db954);
        color: #000;
    }

    .btn-primary:disabled {
        opacity: 0.45;
        cursor: not-allowed;
    }

    @media (max-width: 640px) {
        .rule-row {
            grid-template-columns: 1fr 1fr;
        }
        .sort-limit-row {
            grid-template-columns: 1fr;
        }
    }
</style>
