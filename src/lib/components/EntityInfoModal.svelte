<script lang="ts">
    import { modalLifecycle } from "$lib/actions/modalLifecycle";
    import { onMount, onDestroy } from "svelte";
    import { _ } from "svelte-i18n";
    import { isMobile, registerBackHandler } from "$lib/stores/mobile";
    import {
        modalBackdropTransition,
        responsiveModalInTransition,
        responsiveModalOutTransition,
    } from "$lib/motion";
    import { sheetDragDismiss } from "$lib/actions/sheetDrag";
    import { portal } from "$lib/actions/portal";
    import {
        getTracksByAlbum,
        getTracksByArtist,
        getAlbumsByArtist,
        getAlbumCoverSrc,
        updateTrackMetadata,
        formatDuration,
        type Track,
        type Album,
        type MultiProviderEnrichment,
    } from "$lib/api/tauri";
    import {
        tracks as libraryTracks,
        resolveAlbumArtist,
        getAlbumCoverFromTracks,
        patchTrackInStore,
    } from "$lib/stores/library";
    import { currentTrack } from "$lib/stores/player";
    import { appSettings } from "$lib/stores/settings";
    import { customArtworks, setCustomArtwork } from "$lib/stores/customArtwork";
    import {
        entityMetadataStore,
        albumMetadataKey,
        artistMetadataKey,
    } from "$lib/stores/entityMetadata";
    import {
        getCachedArtistPicture,
        resolveArtistPicture,
    } from "$lib/plugins/artist-picture";
    import {
        enrichAlbumWithProviders,
        enrichArtistWithProviders,
    } from "$lib/services/enricher";
    import {
        parseTrackMetadata,
        formatAudioSpecPill,
        formatMetadataKey,
    } from "$lib/utils/metadata";
    import type { EntityInfoTarget } from "$lib/stores/ui";
    import { addToast } from "$lib/stores/toast";
    import Icon from "$lib/components/Icon.svelte";
    import StarRating from "$lib/components/StarRating.svelte";

    export let target: EntityInfoTarget | null = null;
    export let onClose: () => void;

    let unregisterBackHandler: (() => void) | null = null;
    let lastTargetKey = "";

    // Loaded library context for the inspected album / artist
    let entityTracks: Track[] = [];
    let artistAlbums: Album[] = [];
    let artistPhotoUrl: string | null = null;
    let loadingTracks = false;

    // Edit state
    let editMode = false;
    let editFields: Record<string, string> = {};
    let editCustom: Array<{ key: string; value: string }> = [];
    let newCustomKey = "";
    let newCustomValue = "";
    let applyToAlbumTracks = false;
    let saving = false;

    // Enrich preview state
    let lookingUp = false;
    let enrichPreview: MultiProviderEnrichment | null = null;
    let enrichSelected: Record<string, boolean> = {};
    let useEnrichedArtwork = false;
    let applyEnrichToTracks = false;

    const ALBUM_STANDARD_FIELDS: Array<{ key: string; labelKey: string; fallback: string }> = [
        { key: "AlbumArtist", labelKey: "metadata.field.AlbumArtist", fallback: "Album Artist" },
        { key: "Year", labelKey: "metadata.field.Year", fallback: "Year" },
        { key: "ReleaseDate", labelKey: "metadata.field.ReleaseDate", fallback: "Release Date" },
        { key: "Genre", labelKey: "metadata.field.Genre", fallback: "Genre" },
        { key: "STYLE", labelKey: "metadata.field.STYLE", fallback: "Style" },
        { key: "Label", labelKey: "metadata.field.Label", fallback: "Label" },
        { key: "CatalogNumber", labelKey: "metadata.field.CatalogNumber", fallback: "Catalog #" },
        { key: "ReleaseCountry", labelKey: "metadata.field.ReleaseCountry", fallback: "Country" },
        { key: "MusicBrainzReleaseType", labelKey: "metadata.field.MusicBrainzReleaseType", fallback: "Release Type" },
        { key: "OriginalMediaType", labelKey: "metadata.field.OriginalMediaType", fallback: "Media Type" },
        { key: "Barcode", labelKey: "metadata.field.Barcode", fallback: "Barcode" },
        { key: "TrackTotal", labelKey: "metadata.field.TrackTotal", fallback: "Total Tracks" },
        { key: "CopyrightMessage", labelKey: "metadata.field.CopyrightMessage", fallback: "Copyright" },
        { key: "Notes", labelKey: "metadata.field.Notes", fallback: "Notes" },
    ];

    const ARTIST_STANDARD_FIELDS: Array<{ key: string; labelKey: string; fallback: string }> = [
        { key: "Genre", labelKey: "metadata.field.Genre", fallback: "Genre" },
        { key: "Disambiguation", labelKey: "metadata.field.Disambiguation", fallback: "Description" },
        { key: "ReleaseCountry", labelKey: "metadata.field.ReleaseCountry", fallback: "Country" },
        { key: "ActiveYears", labelKey: "metadata.field.ActiveYears", fallback: "Active Years" },
        { key: "RealName", labelKey: "metadata.field.RealName", fallback: "Real Name" },
        { key: "Members", labelKey: "metadata.field.Members", fallback: "Members" },
        { key: "WikipediaUrl", labelKey: "metadata.field.WikipediaUrl", fallback: "Wikipedia" },
        { key: "Website", labelKey: "metadata.field.Website", fallback: "Website" },
        { key: "Bio", labelKey: "metadata.field.Bio", fallback: "Biography" },
    ];

    // Standard keys safe to propagate from album info down to individual album tracks
    const PROPAGATABLE_ALBUM_KEYS = new Set([
        "AlbumArtist",
        "Year",
        "ReleaseDate",
        "Genre",
        "STYLE",
        "Label",
        "CatalogNumber",
        "ReleaseCountry",
        "OriginalMediaType",
        "Barcode",
        "TrackTotal",
        "CopyrightMessage",
        "ParentalAdvisory",
        "MusicBrainzReleaseId",
        "MusicBrainzReleaseType",
    ]);

    $: targetKey = target
        ? target.kind === "album"
            ? albumMetadataKey(target.album.id, target.album.name)
            : artistMetadataKey(target.artist.name)
        : "";

    $: if (target && targetKey !== lastTargetKey) {
        lastTargetKey = targetKey;
        editMode = false;
        enrichPreview = null;
        loadEntityContext(target);
    } else if (!target) {
        lastTargetKey = "";
    }

    async function loadEntityContext(t: EntityInfoTarget) {
        loadingTracks = true;
        entityTracks = [];
        artistAlbums = [];
        artistPhotoUrl = null;
        try {
            if (t.kind === "album") {
                if (t.album.id > 0) {
                    entityTracks = await getTracksByAlbum(t.album.id);
                } else {
                    entityTracks = $libraryTracks.filter(
                        (tr) => (tr.album || "").toLowerCase() === t.album.name.toLowerCase(),
                    );
                }
            } else {
                const [trks, albs] = await Promise.all([
                    getTracksByArtist(t.artist.name).catch(() => []),
                    getAlbumsByArtist(t.artist.name).catch(() => []),
                ]);
                entityTracks = trks;
                artistAlbums = albs;
                artistPhotoUrl = getCachedArtistPicture(t.artist.name);
                if (!artistPhotoUrl) {
                    resolveArtistPicture(t.artist.name)
                        .then((url) => {
                            if (url && lastTargetKey === artistMetadataKey(t.artist.name)) {
                                artistPhotoUrl = url;
                            }
                        })
                        .catch(() => {});
                }
            }
        } catch (err) {
            console.warn("[EntityInfoModal] Failed to load tracks:", err);
        } finally {
            loadingTracks = false;
        }
    }

    // Aggregate common embedded track tags for album view (most-frequent non-empty value)
    $: derivedAlbumFields = (() => {
        if (!target || target.kind !== "album" || entityTracks.length === 0) return {} as Record<string, string>;
        const counts = new Map<string, Map<string, number>>();
        const keysToAggregate = [
            "AlbumArtist",
            "Year",
            "RecordingDate",
            "ReleaseDate",
            "Genre",
            "STYLE",
            "Label",
            "CatalogNumber",
            "ReleaseCountry",
            "OriginalMediaType",
            "Barcode",
            "TrackTotal",
            "CopyrightMessage",
            "ReplayGainAlbumGain",
            "ReplayGainAlbumPeak",
            "MusicBrainzReleaseId",
        ];
        for (const tr of entityTracks) {
            const p = parseTrackMetadata(tr);
            for (const k of keysToAggregate) {
                const val = p.rawTags[k];
                if (!val) continue;
                let bucket = counts.get(k);
                if (!bucket) {
                    bucket = new Map();
                    counts.set(k, bucket);
                }
                bucket.set(val, (bucket.get(val) ?? 0) + 1);
            }
        }
        const out: Record<string, string> = {};
        for (const [k, bucket] of counts.entries()) {
            let bestVal = "";
            let bestCount = 0;
            for (const [val, cnt] of bucket.entries()) {
                if (cnt > bestCount) {
                    bestVal = val;
                    bestCount = cnt;
                }
            }
            if (bestVal) out[k] = bestVal;
        }
        if (!out.Year && out.RecordingDate) {
            const m = out.RecordingDate.match(/\d{4}/);
            if (m) out.Year = m[0];
        }
        return out;
    })();

    // Aggregate genres from artist tracks if not saved yet
    $: derivedArtistGenres = (() => {
        if (!target || target.kind !== "artist" || entityTracks.length === 0) return "";
        const genreSet = new Set<string>();
        for (const tr of entityTracks) {
            const g = parseTrackMetadata(tr).genre;
            if (!g) continue;
            for (const part of g.split(/;|,/)) {
                const clean = part.trim();
                if (clean && genreSet.size < 6) genreSet.add(clean);
            }
        }
        return Array.from(genreSet).join("; ");
    })();

    $: savedEntry = targetKey ? ($entityMetadataStore[targetKey] ?? null) : null;
    $: mergedFields = (() => {
        if (!target) return {} as Record<string, string>;
        if (target.kind === "album") {
            return { ...derivedAlbumFields, ...(savedEntry?.fields ?? {}) };
        }
        const base: Record<string, string> = {};
        if (derivedArtistGenres) base.Genre = derivedArtistGenres;
        return { ...base, ...(savedEntry?.fields ?? {}) };
    })();

    $: currentRating = savedEntry?.rating ?? null;
    $: resolvedAlbumArtistStr =
        target?.kind === "album"
            ? resolveAlbumArtist(target.album, entityTracks.length > 0 ? entityTracks : $libraryTracks, $_("common.unknownArtist"))
            : "";

    $: headerArtwork = (() => {
        if (!target) return null;
        if (target.kind === "album") {
            const custom = $customArtworks[`album:${target.album.id}`];
            if (custom) return custom;
            return getAlbumCoverSrc(target.album) || getAlbumCoverFromTracks(target.album.id);
        }
        const custom = $customArtworks[`artist:${target.artist.name}`];
        return custom || artistPhotoUrl;
    })();

    $: totalDuration = entityTracks.reduce((sum, tr) => sum + (tr.duration || 0), 0);
    $: formatSummary = (() => {
        const fmts = new Set<string>();
        let bestSpec = "";
        for (const tr of entityTracks) {
            if (tr.format) fmts.add(tr.format.toUpperCase());
            if (!bestSpec) {
                const spec = formatAudioSpecPill(parseTrackMetadata(tr).tech);
                if (spec) bestSpec = spec;
            }
        }
        return { formats: Array.from(fmts).slice(0, 3), bestSpec };
    })();

    $: enabledBuiltInEnrichers = (
        ["musicbrainz", "deezer", "itunes", "discogs"] as const
    ).filter((id) => $appSettings.metadataEnricherProviders?.[id] !== false);
    $: includePluginEnrichers = $appSettings.metadataEnricherProviders?.plugins !== false;
    $: hasAnyEnricherEnabled = enabledBuiltInEnrichers.length > 0 || includePluginEnrichers;

    $: standardSchema = target?.kind === "album" ? ALBUM_STANDARD_FIELDS : ARTIST_STANDARD_FIELDS;
    $: standardKeySet = new Set(standardSchema.map((s) => s.key));

    $: displayStandardRows = Object.entries(mergedFields)
        .filter(([k, v]) => Boolean(v) && k !== "Bio" && k !== "Notes" && (standardKeySet.has(k) || ["MusicBrainzReleaseId", "MusicBrainzArtistId", "ReplayGainAlbumGain", "ReplayGainAlbumPeak", "KnownReleases", "Fans", "ArtistUrl", "ParentalAdvisory"].includes(k)))
        .map(([key, value]) => ({
            key,
            label: $_(`metadata.field.${key}`, { default: formatMetadataKey(key) }),
            value,
            isLink: value.startsWith("http://") || value.startsWith("https://"),
        }));

    $: displayCustomRows = Object.entries(mergedFields)
        .filter(
            ([k, v]) =>
                Boolean(v) &&
                k !== "Bio" &&
                k !== "Notes" &&
                !standardKeySet.has(k) &&
                ![
                    "MusicBrainzReleaseId",
                    "MusicBrainzArtistId",
                    "ReplayGainAlbumGain",
                    "ReplayGainAlbumPeak",
                    "KnownReleases",
                    "Fans",
                    "ArtistUrl",
                    "ParentalAdvisory",
                    "RecordingDate",
                ].includes(k),
        )
        .map(([key, value]) => ({
            key,
            label: formatMetadataKey(key),
            value,
        }));

    onMount(() => {
        unregisterBackHandler = registerBackHandler(() => {
            if (!target) return false;
            onClose();
            return true;
        });
    });

    onDestroy(() => {
        if (unregisterBackHandler) {
            unregisterBackHandler();
            unregisterBackHandler = null;
        }
    });

    function handleRatingChange(next: number | null) {
        if (!targetKey) return;
        entityMetadataStore.setRating(targetKey, next);
    }

    function enterEditMode() {
        const std: Record<string, string> = {};
        for (const f of standardSchema) {
            std[f.key] = mergedFields[f.key] ?? "";
        }
        editFields = std;
        editCustom = displayCustomRows.map((r) => ({ key: r.key, value: r.value }));
        newCustomKey = "";
        newCustomValue = "";
        applyToAlbumTracks = false;
        editMode = true;
    }

    function addCustomTag() {
        const ck = newCustomKey.trim().replace(/^_+/, "");
        const cv = newCustomValue.trim();
        if (!ck || !cv) return;
        const idx = editCustom.findIndex((r) => r.key.toLowerCase() === ck.toLowerCase());
        if (idx >= 0) {
            editCustom[idx] = { key: ck, value: cv };
            editCustom = [...editCustom];
        } else {
            editCustom = [...editCustom, { key: ck, value: cv }];
        }
        newCustomKey = "";
        newCustomValue = "";
    }

    function removeCustomTag(idx: number) {
        editCustom = editCustom.filter((_, i) => i !== idx);
    }

    async function propagateFieldsToAlbumTracks(fieldsToApply: Record<string, string>) {
        if (!target || target.kind !== "album" || entityTracks.length === 0) return 0;
        const entries = Object.entries(fieldsToApply).filter(
            ([k, v]) => Boolean(v.trim()) && (PROPAGATABLE_ALBUM_KEYS.has(k) || !standardKeySet.has(k)),
        );
        if (entries.length === 0) return 0;

        let updatedCount = 0;
        const writeFile = $appSettings.writeMetadataToFile;
        for (const tr of entityTracks) {
            try {
                const parsed = parseTrackMetadata(tr);
                const nextMeta: Record<string, unknown> = { ...parsed.rawTags };
                if (parsed.tech) nextMeta._tech = parsed.tech;
                if (parsed.rating !== null) nextMeta.Rating = String(parsed.rating);
                if (parsed.lyrics) nextMeta.Lyrics = parsed.lyrics;
                for (const [k, v] of entries) {
                    if (k === "Bio" || k === "Notes" || k === "Rating") continue;
                    nextMeta[k] = v.trim();
                }
                const isLocal =
                    (!tr.source_type || tr.source_type === "local") &&
                    !tr.path.startsWith("http://") &&
                    !tr.path.startsWith("https://");
                const updated = await updateTrackMetadata(
                    tr.id,
                    { metadata_json: JSON.stringify(nextMeta) },
                    isLocal && writeFile,
                );
                patchTrackInStore(updated);
                if ($currentTrack && $currentTrack.id === updated.id) {
                    currentTrack.set({ ...$currentTrack, ...updated });
                }
                updatedCount++;
            } catch (err) {
                console.warn("[EntityInfoModal] Failed to propagate tag to track", tr.id, err);
            }
        }
        return updatedCount;
    }

    async function handleSaveEdits() {
        if (!target || !targetKey || saving) return;
        saving = true;
        try {
            if (newCustomKey.trim() && newCustomValue.trim()) {
                addCustomTag();
            }
            const next: Record<string, string> = {};
            for (const [k, v] of Object.entries(editFields)) {
                if (v.trim()) next[k] = v.trim();
            }
            for (const row of editCustom) {
                const ck = row.key.trim().replace(/^_+/, "");
                const cv = row.value.trim();
                if (ck && cv) next[ck] = cv;
            }
            // Keep read-only MBIDs if previously saved
            for (const idKey of ["MusicBrainzReleaseId", "MusicBrainzArtistId"]) {
                if (!next[idKey] && mergedFields[idKey]) {
                    next[idKey] = mergedFields[idKey];
                }
            }
            entityMetadataStore.saveEntry(targetKey, next, currentRating);

            if (target.kind === "album" && applyToAlbumTracks && entityTracks.length > 0) {
                const count = await propagateFieldsToAlbumTracks(next);
                addToast(
                    $_("metadata.albumSavedAndPropagated", {
                        values: { count },
                        default: `Saved album info and updated ${count} track(s)`,
                    }),
                    "success",
                    2500,
                );
            } else {
                addToast($_("metadata.saved", { default: "Metadata saved" }), "success", 2000);
            }
            editMode = false;
        } finally {
            saving = false;
        }
    }

    interface DiffRow {
        id: string;
        label: string;
        current: string;
        proposed: string;
        source: string;
    }

    $: enrichDiffRows = (() => {
        if (!enrichPreview || !enrichPreview.found) return [] as DiffRow[];
        const rows: DiffRow[] = [];
        for (const [id, hit] of Object.entries(enrichPreview.fields)) {
            if (!hit?.value?.trim()) continue;
            const current =
                id === "Rating" ? (currentRating ? String(currentRating) : "") : (mergedFields[id] ?? "");
            if (hit.value.trim() === current.trim()) continue;
            rows.push({
                id,
                label: $_(`metadata.field.${id}`, { default: formatMetadataKey(id) }),
                current,
                proposed: hit.value.trim(),
                source: hit.source,
            });
        }
        return rows;
    })();

    async function handleLookupEnrich() {
        if (!target || lookingUp) return;
        if (!$appSettings.metadataEnricherEnabled || !hasAnyEnricherEnabled) {
            addToast(
                $_("metadata.enrichNoProviders", {
                    default: "Enable at least one metadata provider in Settings",
                }),
                "info",
            );
            return;
        }
        lookingUp = true;
        enrichPreview = null;
        try {
            const opts = {
                builtInProviders: enabledBuiltInEnrichers,
                includePlugins: includePluginEnrichers,
            };
            const res =
                target.kind === "album"
                    ? await enrichAlbumWithProviders(target.album, resolvedAlbumArtistStr, opts)
                    : await enrichArtistWithProviders(target.artist.name, opts);

            if (!res.found) {
                addToast(
                    $_("metadata.enrichNoMatch", {
                        default: "No matching metadata found across providers",
                    }),
                    "info",
                );
                return;
            }
            enrichPreview = res;
            const nextSel: Record<string, boolean> = {};
            for (const [id, hit] of Object.entries(res.fields)) {
                const cur = id === "Rating" ? (currentRating ? String(currentRating) : "") : (mergedFields[id] ?? "");
                if (hit.value.trim() !== cur.trim()) {
                    nextSel[id] = cur.trim() === "" && id !== "Rating";
                }
            }
            if (!Object.values(nextSel).some(Boolean)) {
                for (const id of Object.keys(nextSel)) {
                    if (id !== "Rating") nextSel[id] = true;
                }
            }
            enrichSelected = nextSel;
            useEnrichedArtwork = Boolean(res.cover_url && !headerArtwork);
            applyEnrichToTracks = false;
        } catch (err) {
            console.error("[EntityInfoModal] Enrichment failed:", err);
            addToast($_("metadata.enrichFailed", { default: "Metadata lookup failed" }), "error");
        } finally {
            lookingUp = false;
        }
    }

    async function handleApplyEnrich() {
        if (!target || !targetKey || !enrichPreview || saving) return;
        saving = true;
        try {
            const selectedRows = enrichDiffRows.filter((r) => enrichSelected[r.id]);
            const nextFields: Record<string, string> = { ...mergedFields };
            let nextRating = currentRating;
            const appliedMap: Record<string, string> = {};

            for (const row of selectedRows) {
                if (row.id === "Rating") {
                    const n = parseInt(row.proposed, 10);
                    if (Number.isFinite(n) && n >= 1 && n <= 5) nextRating = n;
                } else {
                    nextFields[row.id] = row.proposed;
                    appliedMap[row.id] = row.proposed;
                }
            }

            if (selectedRows.length > 0) {
                entityMetadataStore.saveEntry(targetKey, nextFields, nextRating);
            }

            if (useEnrichedArtwork && enrichPreview.cover_url) {
                if (target.kind === "album") {
                    setCustomArtwork("album", target.album.id, enrichPreview.cover_url);
                } else {
                    setCustomArtwork("artist", target.artist.name, enrichPreview.cover_url);
                }
            }

            if (target.kind === "album" && applyEnrichToTracks && Object.keys(appliedMap).length > 0) {
                const count = await propagateFieldsToAlbumTracks(appliedMap);
                addToast(
                    $_("metadata.albumSavedAndPropagated", {
                        values: { count },
                        default: `Saved album info and updated ${count} track(s)`,
                    }),
                    "success",
                    2500,
                );
            } else {
                const totalApplied = selectedRows.length + (useEnrichedArtwork && enrichPreview.cover_url ? 1 : 0);
                addToast(
                    $_("metadata.enrichApplied", {
                        values: { count: totalApplied },
                        default: `Applied ${totalApplied} enriched field(s)`,
                    }),
                    "success",
                    2500,
                );
            }

            enrichPreview = null;
        } finally {
            saving = false;
        }
    }

    function handleBackdropClick(e: MouseEvent) {
        if ((e.target as HTMLElement).classList.contains("modal-backdrop")) {
            onClose();
        }
    }

    function handleKeydown(e: KeyboardEvent) {
        if (!target) return;
        if (e.key === "Escape") {
            if (editMode) editMode = false;
            else onClose();
        }
    }
</script>

<svelte:window on:keydown={handleKeydown} />

{#if target}
    <!-- svelte-ignore a11y-click-events-have-key-events a11y-no-static-element-interactions -->
    <div
        class="modal-backdrop"
        class:mobile-menu-backdrop={$isMobile}
        use:portal
        transition:modalBackdropTransition
        on:click={handleBackdropClick}
    >
        <div
            class="modal"
            class:mobile-menu-sheet={$isMobile}
            use:sheetDragDismiss={{ enabled: $isMobile && !editMode, onClose }}
            in:responsiveModalInTransition
            out:responsiveModalOutTransition
            role="dialog" use:modalLifecycle={{ trapFocus: false, restoreFocus: true }}
            aria-modal="true"
            aria-label={target.kind === "album"
                ? $_("metadata.albumInfoTitle", { default: "Album Info" })
                : $_("metadata.artistInfoTitle", { default: "Artist Info" })}
        >
            {#if $isMobile}
                <div class="sheet-handle-zone" aria-hidden="true">
                    <div class="sheet-handle"></div>
                </div>
            {/if}

            <header class="modal-header">
                <div class="cover-thumb" class:is-artist={target.kind === "artist"}>
                    {#if headerArtwork}
                        <img
                            src={headerArtwork}
                            alt={target.kind === "album" ? target.album.name : target.artist.name}
                        />
                    {:else}
                        <Icon name={target.kind === "album" ? "disc" : "user"} size={24} />
                    {/if}
                </div>
                <div class="modal-title">
                    <span class="entity-kind-badge">
                        {target.kind === "album"
                            ? $_("album.type", { default: "Album" })
                            : $_("artist.type", { default: "Artist" })}
                    </span>
                    <h2>{target.kind === "album" ? target.album.name : target.artist.name}</h2>
                    {#if target.kind === "album"}
                        <p class="subtitle">{resolvedAlbumArtistStr}</p>
                    {:else if mergedFields.Disambiguation}
                        <p class="subtitle">{mergedFields.Disambiguation}</p>
                    {/if}
                    <div class="header-meta-row">
                        <div class="spec-pills">
                            {#if target.kind === "artist" && (artistAlbums.length > 0 || target.artist.album_count)}
                                <span class="spec-pill">
                                    {$_("artist.albums", { values: { count: artistAlbums.length || target.artist.album_count || 0 } })}
                                </span>
                            {/if}
                            {#if entityTracks.length > 0}
                                <span class="spec-pill">
                                    {$_("album.songs", { values: { count: entityTracks.length } })}
                                </span>
                            {/if}
                            {#if totalDuration > 0}
                                <span class="spec-pill">{formatDuration(totalDuration)}</span>
                            {/if}
                            {#each formatSummary.formats as fmt}
                                <span class="spec-pill accent">{fmt}</span>
                            {/each}
                            {#if formatSummary.bestSpec}
                                <span class="spec-pill">{formatSummary.bestSpec}</span>
                            {/if}
                        </div>
                        <StarRating
                            rating={currentRating}
                            size={16}
                            onChange={handleRatingChange}
                        />
                    </div>
                </div>
                <button class="close-btn" on:click={onClose} aria-label={$_("common.close", { default: "Close" })}>
                    <Icon name="x" size={18} />
                </button>
            </header>

            <div class="modal-body">
                <!-- Action Bar -->
                <div class="action-bar">
                    {#if !editMode}
                        <button type="button" class="action-btn primary" on:click={enterEditMode}>
                            <Icon name="edit" size={14} />
                            <span>{$_("metadata.editInfo", { default: "Edit Info" })}</span>
                        </button>
                        {#if $appSettings.metadataEnricherEnabled}
                            <button
                                type="button"
                                class="action-btn"
                                disabled={lookingUp || $appSettings.offlineMode || !hasAnyEnricherEnabled}
                                title={!hasAnyEnricherEnabled
                                    ? $_("metadata.enrichNoProviders", { default: "Enable at least one metadata provider in Settings" })
                                    : undefined}
                                on:click={handleLookupEnrich}
                            >
                                <Icon name={lookingUp ? "loader" : "sparkles"} size={14} />
                                <span>
                                    {lookingUp
                                        ? $_("metadata.lookingUpMb", { default: "Looking up…" })
                                        : $_("metadata.enrichAll", { default: "Enrich Metadata" })}
                                </span>
                            </button>
                        {/if}
                    {:else}
                        <span class="edit-banner">
                            <Icon name="edit" size={14} />
                            {target.kind === "album"
                                ? $_("metadata.editingAlbumInfo", { default: "Editing album info" })
                                : $_("metadata.editingArtistInfo", { default: "Editing artist info" })}
                        </span>
                    {/if}
                </div>

                <!-- Enrich Preview Card -->
                {#if enrichPreview && (enrichDiffRows.length > 0 || enrichPreview.cover_url) && !editMode}
                    <section class="mb-preview-card">
                        <div class="mb-preview-header">
                            <div>
                                <h4>{$_("metadata.enrichPreviewTitle", { default: "Enriched Metadata Found" })}</h4>
                                <div class="provider-pills">
                                    {#each enrichPreview.providers_matched as prov}
                                        <span class="provider-pill">{prov}</span>
                                    {/each}
                                </div>
                                <p>{$_("metadata.mbPreviewHint", { default: "Select the fields you want to apply:" })}</p>
                            </div>
                            <button type="button" class="icon-btn-sm" on:click={() => (enrichPreview = null)} aria-label="Dismiss">
                                <Icon name="x" size={14} />
                            </button>
                        </div>

                        <div class="mb-diff-list">
                            {#each enrichDiffRows as row}
                                <label class="mb-diff-row">
                                    <input type="checkbox" bind:checked={enrichSelected[row.id]} />
                                    <span class="mb-diff-key">{row.label}</span>
                                    <span class="mb-diff-vals">
                                        {#if row.current}
                                            <span class="mb-old">{row.current}</span>
                                            <span class="mb-arrow">→</span>
                                        {/if}
                                        <span class="mb-new">{row.proposed}</span>
                                        <span class="source-tag">{row.source}</span>
                                    </span>
                                </label>
                            {/each}
                            {#if enrichPreview.cover_url}
                                <label class="mb-diff-row">
                                    <input type="checkbox" bind:checked={useEnrichedArtwork} />
                                    <span class="mb-diff-key">
                                        {target.kind === "album"
                                            ? $_("metadata.useEnrichedCover", { default: "Cover Art" })
                                            : $_("metadata.useEnrichedPhoto", { default: "Artist Photo" })}
                                    </span>
                                    <span class="mb-diff-vals">
                                        <img class="preview-art-thumb" src={enrichPreview.cover_url} alt="" />
                                        <span class="mb-new">
                                            {$_("metadata.applyArtworkHint", { default: "Set as artwork" })}
                                        </span>
                                    </span>
                                </label>
                            {/if}
                        </div>

                        <div class="mb-preview-footer">
                            {#if target.kind === "album" && entityTracks.length > 0}
                                <label class="write-file-toggle">
                                    <input type="checkbox" bind:checked={applyEnrichToTracks} />
                                    <span>
                                        {$_("metadata.applyToAllAlbumTracks", {
                                            values: { count: entityTracks.length },
                                            default: `Also apply tags to all ${entityTracks.length} track(s)`,
                                        })}
                                    </span>
                                </label>
                            {:else}
                                <span></span>
                            {/if}
                            <div class="mb-preview-actions">
                                <button type="button" class="action-btn" on:click={() => (enrichPreview = null)}>
                                    {$_("common.cancel", { default: "Cancel" })}
                                </button>
                                <button
                                    type="button"
                                    class="action-btn primary"
                                    disabled={saving}
                                    on:click={handleApplyEnrich}
                                >
                                    <Icon name={saving ? "loader" : "check"} size={14} />
                                    <span>{$_("metadata.applySelected", { default: "Apply Selected" })}</span>
                                </button>
                            </div>
                        </div>
                    </section>
                {/if}

                {#if !editMode}
                    {#if mergedFields.Bio || mergedFields.Notes}
                        <section class="metadata-section">
                            <h3 class="section-label">
                                {mergedFields.Bio
                                    ? $_("metadata.field.Bio", { default: "Biography" })
                                    : $_("metadata.field.Notes", { default: "Notes" })}
                            </h3>
                            <p class="bio-block">{mergedFields.Bio || mergedFields.Notes}</p>
                        </section>
                    {/if}

                    {#if displayStandardRows.length > 0 || currentRating !== null}
                        <section class="metadata-section">
                            <h3 class="section-label">{$_("metadata.detailsSection", { default: "Details" })}</h3>
                            <div class="metadata-grid">
                                {#if currentRating !== null}
                                    <div class="metadata-row">
                                        <span class="meta-key">{$_("metadata.field.Rating", { default: "Rating" })}</span>
                                        <span class="meta-value rating-cell">
                                            <StarRating rating={currentRating} readonly size={14} />
                                            <span class="rating-num">{currentRating} / 5</span>
                                        </span>
                                    </div>
                                {/if}
                                {#each displayStandardRows as row}
                                    <div class="metadata-row">
                                        <span class="meta-key">{row.label}</span>
                                        {#if row.isLink}
                                            <a
                                                class="meta-value meta-link"
                                                href={row.value}
                                                target="_blank"
                                                rel="noopener noreferrer"
                                            >
                                                {row.value}
                                            </a>
                                        {:else}
                                            <span class="meta-value">{row.value}</span>
                                        {/if}
                                    </div>
                                {/each}
                            </div>
                        </section>
                    {/if}

                    {#if displayCustomRows.length > 0}
                        <section class="metadata-section">
                            <h3 class="section-label">
                                {$_("metadata.categoryCustom", { default: "Custom Tags" })}
                                <span class="section-badge">{displayCustomRows.length}</span>
                            </h3>
                            <div class="metadata-grid">
                                {#each displayCustomRows as row}
                                    <div class="metadata-row">
                                        <span class="meta-key" title={row.key}>{row.label}</span>
                                        <span class="meta-value">{row.value}</span>
                                    </div>
                                {/each}
                            </div>
                        </section>
                    {/if}

                    {#if displayStandardRows.length === 0 && displayCustomRows.length === 0 && !mergedFields.Bio && !mergedFields.Notes && currentRating === null && !loadingTracks}
                        <div class="no-metadata">
                            <p>{$_("metadata.noEntityMetadata", { default: "No extra metadata saved yet. Click Enrich Metadata to fetch info from online providers." })}</p>
                        </div>
                    {/if}
                {:else}
                    <!-- Edit Mode -->
                    <section class="metadata-section">
                        <h3 class="section-label">{$_("metadata.standardTags", { default: "Standard Tags" })}</h3>
                        <div class="edit-grid">
                            {#each standardSchema as field}
                                {#if field.key === "Bio" || field.key === "Notes"}
                                    <label class="edit-row edit-row-textarea">
                                        <span class="meta-key">{$_(field.labelKey, { default: field.fallback })}</span>
                                        <textarea class="meta-textarea" rows="4" bind:value={editFields[field.key]}></textarea>
                                    </label>
                                {:else}
                                    <label class="edit-row">
                                        <span class="meta-key">{$_(field.labelKey, { default: field.fallback })}</span>
                                        <input class="meta-input" type="text" bind:value={editFields[field.key]} />
                                    </label>
                                {/if}
                            {/each}
                        </div>
                    </section>

                    <section class="metadata-section">
                        <h3 class="section-label">{$_("metadata.categoryCustom", { default: "Custom Tags" })}</h3>
                        <div class="edit-grid">
                            {#each editCustom as row, idx}
                                <div class="edit-row custom-edit-row">
                                    <input class="meta-input custom-key-input" type="text" bind:value={row.key} placeholder="TAG_NAME" />
                                    <input class="meta-input" type="text" bind:value={row.value} placeholder={$_("metadata.customValuePlaceholder", { default: "Value" })} />
                                    <button type="button" class="delete-tag-btn" on:click={() => removeCustomTag(idx)} aria-label={$_("metadata.removeTag", { default: "Remove tag" })}>
                                        <Icon name="trash" size={14} />
                                    </button>
                                </div>
                            {/each}
                            <div class="edit-row custom-add-row">
                                <input
                                    class="meta-input custom-key-input"
                                    type="text"
                                    bind:value={newCustomKey}
                                    placeholder={$_("metadata.customKeyPlaceholder", { default: "e.g. EVENT, OCCASION" })}
                                    on:keydown={(e) => e.key === "Enter" && addCustomTag()}
                                />
                                <input
                                    class="meta-input"
                                    type="text"
                                    bind:value={newCustomValue}
                                    placeholder={$_("metadata.customValuePlaceholder", { default: "Value" })}
                                    on:keydown={(e) => e.key === "Enter" && addCustomTag()}
                                />
                                <button
                                    type="button"
                                    class="add-tag-btn"
                                    on:click={addCustomTag}
                                    disabled={!newCustomKey.trim() || !newCustomValue.trim()}
                                    aria-label={$_("metadata.addCustomTag", { default: "Add custom tag" })}
                                >
                                    <Icon name="plus" size={15} />
                                </button>
                            </div>
                        </div>
                    </section>
                {/if}
            </div>

            {#if editMode}
                <footer class="edit-footer">
                    {#if target.kind === "album" && entityTracks.length > 0}
                        <label class="write-file-toggle">
                            <input type="checkbox" bind:checked={applyToAlbumTracks} />
                            <span>
                                {$_("metadata.applyToAllAlbumTracks", {
                                    values: { count: entityTracks.length },
                                    default: `Also apply tags to all ${entityTracks.length} track(s)`,
                                })}
                            </span>
                        </label>
                    {:else}
                        <span></span>
                    {/if}
                    <div class="edit-footer-actions">
                        <button type="button" class="action-btn" on:click={() => (editMode = false)} disabled={saving}>
                            {$_("common.cancel", { default: "Cancel" })}
                        </button>
                        <button type="button" class="action-btn primary" on:click={handleSaveEdits} disabled={saving}>
                            <Icon name={saving ? "loader" : "check"} size={14} />
                            <span>{saving ? $_("common.saving", { default: "Saving…" }) : $_("common.save", { default: "Save" })}</span>
                        </button>
                    </div>
                </footer>
            {/if}
        </div>
    </div>
{/if}

<style>
    .modal-backdrop {
        position: fixed;
        inset: 0;
        background: var(--backdrop-modal);
        backdrop-filter: var(--modal-backdrop-blur, blur(6px));
        display: flex;
        align-items: center;
        justify-content: center;
        z-index: var(--z-modal, 4000);
        padding: calc(16px + var(--safe-area-top, 0px)) 16px calc(16px + var(--safe-area-bottom, 0px));
    }

    .modal {
        background: var(--bg-elevated);
        border: 1px solid var(--border-color);
        border-radius: var(--radius-lg);
        width: min(700px, 100%);
        max-height: 90dvh;
        display: flex;
        flex-direction: column;
        overflow: hidden;
        box-shadow: var(--shadow-lg);
    }

    .modal-header {
        display: flex;
        align-items: center;
        gap: 0.9rem;
        padding: 1.1rem 1.25rem 0.95rem;
        border-bottom: 1px solid var(--border-color);
        flex-shrink: 0;
    }

    .cover-thumb {
        width: 64px;
        height: 64px;
        border-radius: var(--radius-md);
        background: var(--bg-surface);
        border: 1px solid var(--border-color);
        overflow: hidden;
        display: flex;
        align-items: center;
        justify-content: center;
        color: var(--text-subdued);
        flex-shrink: 0;
    }

    .cover-thumb.is-artist {
        border-radius: 50%;
    }

    .cover-thumb img {
        width: 100%;
        height: 100%;
        object-fit: cover;
        display: block;
    }

    .modal-title {
        flex: 1;
        min-width: 0;
    }

    .entity-kind-badge {
        display: inline-block;
        font-size: 0.64rem;
        font-weight: var(--font-weight-semibold);
        text-transform: uppercase;
        letter-spacing: 0.08em;
        color: var(--accent-primary);
        margin-bottom: 0.1rem;
    }

    .modal-title h2 {
        margin: 0;
        font-size: 1.08rem;
        font-weight: var(--font-weight-bold);
        color: var(--text-primary);
        white-space: nowrap;
        overflow: hidden;
        text-overflow: ellipsis;
    }

    .subtitle {
        margin: 0.15rem 0 0;
        font-size: 0.82rem;
        color: var(--text-secondary);
        white-space: nowrap;
        overflow: hidden;
        text-overflow: ellipsis;
    }

    .header-meta-row {
        display: flex;
        align-items: center;
        flex-wrap: wrap;
        gap: 0.45rem 0.75rem;
        margin-top: 0.45rem;
    }

    .spec-pills {
        display: flex;
        flex-wrap: wrap;
        gap: 0.35rem;
    }

    .spec-pill {
        font-size: 0.69rem;
        font-weight: var(--font-weight-semibold);
        color: var(--text-secondary);
        background: var(--bg-surface);
        border: 1px solid var(--border-color);
        border-radius: var(--radius-sm);
        padding: 0.12rem 0.45rem;
    }

    .spec-pill.accent {
        color: var(--accent-primary);
        border-color: color-mix(in srgb, var(--accent-primary) 35%, var(--border-color));
    }

    .close-btn {
        background: var(--bg-surface);
        border: 1px solid var(--border-color);
        color: var(--text-secondary);
        cursor: pointer;
        border-radius: 50%;
        width: 32px;
        height: 32px;
        display: flex;
        align-items: center;
        justify-content: center;
        align-self: flex-start;
        flex-shrink: 0;
    }

    .close-btn:hover {
        background: var(--bg-highlight);
        color: var(--text-primary);
    }

    .modal-body {
        padding: 0.95rem 1.25rem 1.25rem;
        overflow-y: auto;
        overscroll-behavior: contain;
        display: flex;
        flex-direction: column;
        gap: 1.1rem;
        flex: 1;
        min-height: 0;
    }

    .action-bar {
        display: flex;
        flex-wrap: wrap;
        align-items: center;
        gap: 0.45rem;
    }

    .action-btn {
        display: inline-flex;
        align-items: center;
        gap: 0.4rem;
        padding: 0.42rem 0.78rem;
        font-size: 0.78rem;
        font-weight: var(--font-weight-semibold);
        color: var(--text-primary);
        background: var(--bg-surface);
        border: 1px solid var(--border-color);
        border-radius: var(--radius-md);
        cursor: pointer;
    }

    .action-btn:hover:not(:disabled) {
        background: var(--bg-highlight);
    }

    .action-btn:disabled {
        opacity: 0.5;
        cursor: not-allowed;
    }

    .action-btn.primary {
        background: var(--accent-primary);
        border-color: var(--accent-primary);
        color: var(--bg-base, #000);
    }

    .edit-banner {
        display: inline-flex;
        align-items: center;
        gap: 0.4rem;
        font-size: 0.8rem;
        font-weight: var(--font-weight-semibold);
        color: var(--accent-primary);
    }

    .bio-block {
        margin: 0;
        padding: 0.85rem 0.95rem;
        font-size: 0.84rem;
        line-height: 1.6;
        color: var(--text-secondary);
        background: var(--bg-surface);
        border: 1px solid var(--border-color);
        border-radius: var(--radius-md);
        white-space: pre-line;
        user-select: text;
    }

    .section-label {
        display: flex;
        align-items: center;
        gap: 0.45rem;
        font-size: 0.68rem;
        font-weight: var(--font-weight-semibold);
        text-transform: uppercase;
        letter-spacing: 0.1em;
        color: var(--text-subdued);
        margin: 0 0 0.45rem;
    }

    .section-badge {
        font-size: 0.65rem;
        padding: 0.04rem 0.36rem;
        border-radius: 999px;
        background: color-mix(in srgb, var(--accent-primary) 18%, transparent);
        color: var(--accent-primary);
    }

    .metadata-grid,
    .edit-grid {
        display: flex;
        flex-direction: column;
        border: 1px solid var(--border-color);
        border-radius: var(--radius-md);
        overflow: hidden;
    }

    .metadata-row,
    .edit-row {
        display: grid;
        grid-template-columns: minmax(115px, 32%) 1fr;
        align-items: baseline;
        gap: 0.7rem;
        padding: 0.5rem 0.85rem;
        border-bottom: 1px solid var(--border-color);
    }

    .edit-row {
        align-items: center;
        padding: 0.4rem 0.75rem;
    }

    .edit-row-textarea {
        align-items: start;
    }

    .metadata-row:last-child,
    .edit-row:last-child {
        border-bottom: none;
    }

    .custom-edit-row,
    .custom-add-row {
        grid-template-columns: minmax(110px, 32%) 1fr auto;
    }

    .meta-key {
        font-size: 0.78rem;
        color: var(--text-secondary);
    }

    .meta-value {
        font-size: 0.83rem;
        color: var(--text-primary);
        word-break: break-word;
        min-width: 0;
        user-select: text;
    }

    .meta-link {
        color: var(--accent-primary);
        text-decoration: none;
    }

    .meta-link:hover {
        text-decoration: underline;
    }

    .rating-cell {
        display: inline-flex;
        align-items: center;
        gap: 0.45rem;
    }

    .rating-num {
        font-size: 0.76rem;
        color: var(--text-secondary);
    }

    .meta-input,
    .meta-textarea {
        width: 100%;
        min-width: 0;
        background: var(--bg-surface);
        border: 1px solid var(--border-color);
        border-radius: var(--radius-sm);
        color: var(--text-primary);
        font-size: 0.82rem;
        font-family: inherit;
        padding: 0.36rem 0.55rem;
        box-sizing: border-box;
    }

    .meta-input:focus,
    .meta-textarea:focus {
        outline: none;
        border-color: var(--accent-primary);
    }

    .custom-key-input {
        font-family: var(--font-mono);
        font-size: 0.76rem;
    }

    .delete-tag-btn,
    .add-tag-btn {
        background: var(--bg-surface);
        border: 1px solid var(--border-color);
        color: var(--text-secondary);
        border-radius: var(--radius-sm);
        width: 30px;
        height: 30px;
        display: inline-flex;
        align-items: center;
        justify-content: center;
        cursor: pointer;
    }

    .delete-tag-btn:hover {
        color: var(--error-color, #ef4444);
        border-color: var(--error-color, #ef4444);
    }

    .add-tag-btn:hover:not(:disabled) {
        color: var(--accent-primary);
        border-color: var(--accent-primary);
    }

    .mb-preview-card {
        border: 1px solid color-mix(in srgb, var(--accent-primary) 40%, var(--border-color));
        background: var(--bg-surface);
        border-radius: var(--radius-md);
        padding: 0.85rem;
        display: flex;
        flex-direction: column;
        gap: 0.65rem;
    }

    .mb-preview-header {
        display: flex;
        justify-content: space-between;
        align-items: flex-start;
        gap: 0.5rem;
    }

    .mb-preview-header h4 {
        margin: 0;
        font-size: 0.86rem;
        color: var(--text-primary);
    }

    .mb-preview-header p {
        margin: 0.25rem 0 0;
        font-size: 0.76rem;
        color: var(--text-secondary);
    }

    .provider-pills {
        display: flex;
        flex-wrap: wrap;
        gap: 0.3rem;
        margin-top: 0.3rem;
    }

    .provider-pill {
        font-size: 0.66rem;
        font-weight: var(--font-weight-semibold);
        padding: 0.1rem 0.42rem;
        border-radius: 999px;
        background: color-mix(in srgb, var(--accent-primary) 16%, transparent);
        color: var(--accent-primary);
    }

    .icon-btn-sm {
        background: transparent;
        border: none;
        color: var(--text-subdued);
        cursor: pointer;
        padding: 4px;
    }

    .mb-diff-list {
        display: flex;
        flex-direction: column;
        gap: 0.35rem;
        max-height: 220px;
        overflow-y: auto;
    }

    .mb-diff-row {
        display: grid;
        grid-template-columns: auto minmax(95px, 26%) 1fr;
        align-items: center;
        gap: 0.5rem;
        font-size: 0.78rem;
        padding: 0.3rem 0.4rem;
        border-radius: var(--radius-sm);
        cursor: pointer;
    }

    .mb-diff-row:hover {
        background: var(--bg-highlight);
    }

    .mb-diff-key {
        color: var(--text-secondary);
        font-weight: var(--font-weight-medium);
    }

    .mb-diff-vals {
        display: flex;
        flex-wrap: wrap;
        align-items: center;
        gap: 0.35rem;
        min-width: 0;
        word-break: break-word;
    }

    .mb-old {
        color: var(--text-subdued);
        text-decoration: line-through;
    }

    .mb-arrow {
        color: var(--text-subdued);
    }

    .mb-new {
        color: var(--text-primary);
        font-weight: var(--font-weight-medium);
    }

    .source-tag {
        font-size: 0.64rem;
        font-weight: var(--font-weight-semibold);
        padding: 0.06rem 0.36rem;
        border-radius: var(--radius-sm);
        background: var(--bg-elevated);
        border: 1px solid var(--border-color);
        color: var(--text-subdued);
        margin-left: auto;
        flex-shrink: 0;
    }

    .preview-art-thumb {
        width: 34px;
        height: 34px;
        border-radius: var(--radius-sm);
        object-fit: cover;
        border: 1px solid var(--border-color);
    }

    .mb-preview-footer,
    .edit-footer {
        display: flex;
        flex-wrap: wrap;
        align-items: center;
        justify-content: space-between;
        gap: 0.65rem;
    }

    .edit-footer {
        padding: 0.75rem 1.25rem;
        border-top: 1px solid var(--border-color);
        background: var(--bg-elevated);
        flex-shrink: 0;
    }

    .mb-preview-actions,
    .edit-footer-actions {
        display: flex;
        align-items: center;
        gap: 0.45rem;
    }

    .write-file-toggle {
        display: inline-flex;
        align-items: center;
        gap: 0.45rem;
        font-size: 0.78rem;
        color: var(--text-secondary);
        cursor: pointer;
    }

    .no-metadata {
        padding: 1.5rem;
        text-align: center;
        color: var(--text-subdued);
        font-size: 0.85rem;
        background: var(--bg-surface);
        border-radius: var(--radius-md);
    }

    .no-metadata p {
        margin: 0;
    }

    :global(html.layout-mobile) .modal-header {
        padding: 0.25rem 1rem 0.75rem;
    }

    :global(html.layout-mobile) .modal-body {
        padding: 0.75rem 1rem 1rem;
    }

    :global(html.layout-mobile) .close-btn {
        width: 44px;
        height: 44px;
    }

    :global(html.layout-mobile) .metadata-row,
    :global(html.layout-mobile) .edit-row {
        grid-template-columns: minmax(90px, 35%) 1fr;
        padding: 0.55rem 0.75rem;
        gap: 0.5rem;
    }

    :global(html.layout-mobile) .custom-edit-row,
    :global(html.layout-mobile) .custom-add-row {
        grid-template-columns: 1fr 1fr auto;
    }
</style>
